//! .simsave = 定长小端头 + 规范 JSON（§9.1）。校验和覆盖除自身外的全部字节。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sim_protocol::{
    ActivePolicy, AiMode, MonthRecord, ProposalHistoryEntry, ReplayEntry, SimSpeed, TileSnapshot,
};

use super::{
    check_size, json_bytes, validate_save_header, validation::validate_state, SaveEnvelopeHeader,
    SaveError, SaveMetadata, ENGINE_RULES_VERSION, SAVE_CITY_ID_BYTES, SAVE_HEADER_LEN, SAVE_MAGIC,
    SAVE_SCHEMA_VERSION,
};
use crate::{
    game_data::{GameData, RuleOverrides},
    pollution,
    rng::RngState,
    state::{self, is_zero_cents, PublishedNetwork},
    BuildingOrder, SimEngine, SimState,
};

/// 全部校验成功后才返回独立引擎。当前会话可通过 SimEngine::replace_city 切换。
#[derive(Debug)]
pub struct DecodedSave {
    pub header: SaveEnvelopeHeader,
    pub metadata: SaveMetadata,
    pub engine: SimEngine,
}

// 持久化字段白名单。必填字段的零值也必须写入，新增的城市名与地图 ID 在默认值时省略以兼容旧档。
// remote 派生在编译期核对 SimState 的字段，保存时直接借用，不复制回放。
#[derive(Serialize, Deserialize)]
#[serde(remote = "SimState", deny_unknown_fields)]
struct SavedState {
    city_id: String,
    #[serde(
        default = "state::default_city_name",
        skip_serializing_if = "state::is_default_city_name"
    )]
    city_name: String,
    #[serde(
        default = "state::default_map_id",
        skip_serializing_if = "state::is_default_map_id"
    )]
    map_id: String,
    tick: u64,
    year: u32,
    month: u8,
    day: u8,
    speed: SimSpeed,
    rng: RngState,
    treasury_cents: i64,
    last_month_net_cents: i64,
    deficit_warning_held: bool,
    emergency_aid_months: u8,
    emergency_aid_claimed: bool,
    acc_tax_r: i64,
    acc_tax_c: i64,
    acc_tax_i: i64,
    #[serde(default, skip_serializing_if = "is_zero_cents")]
    acc_tax_ai: i64,
    acc_upkeep: i64,
    #[serde(serialize_with = "serialize_monthly_records")]
    monthly_records: Vec<MonthRecord>,
    tax_r: u8,
    tax_c: u8,
    tax_i: u8,
    budget_power: u8,
    budget_water: u8,
    command_seq: u64,
    built_seq: u64,
    building_order: BuildingOrder,
    next_entity_id: u64,
    proposal_seq: u64,
    last_proposal_tick: u64,
    // 缺省值不写入，重新编码时保留 0.0.11.0 的 schema 2 规范字节。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    active_policies: Vec<ActivePolicy>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ai_proposal_history: Vec<ProposalHistoryEntry>,
    #[serde(default, skip_serializing_if = "is_zero_cents")]
    month_one_time_cents: i64,
    milestone_mask: u8,
    #[serde(skip)]
    pending_proposals: u8,
    ai_mode: AiMode,
    tiles: Vec<TileSnapshot>,
    zone_timers: BTreeMap<u16, crate::growth::ZoneTimer>,
    population: i32,
    resident_by_building: BTreeMap<u64, u32>,
    power_topology_dirty: bool,
    power_capacity_dirty: bool,
    water_topology_dirty: bool,
    water_capacity_dirty: bool,
    good_days_by_building: BTreeMap<u64, u16>,
    bad_days_by_building: BTreeMap<u64, u16>,
    recover_days_by_building: BTreeMap<u64, u16>,
    pollution_sources: Option<Vec<pollution::Source>>,
    #[serde(skip)]
    replay_log: Vec<ReplayEntry>,
}

// 规范存档省略零值 AI 税和仅供本轮会话展示的提案一次性收支。
#[derive(Serialize)]
#[serde(remote = "MonthRecord")]
struct SavedMonthRecord {
    year: u32,
    month: u8,
    residential_tax_cents: i64,
    commercial_tax_cents: i64,
    industrial_tax_cents: i64,
    #[serde(skip_serializing_if = "is_zero_cents")]
    ai_tax_cents: i64,
    road_upkeep_cents: i64,
    #[serde(skip)]
    one_time_cents: Option<i64>,
    net_cents: i64,
}

fn serialize_monthly_records<S: serde::Serializer>(
    records: &[MonthRecord],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Row<'a>(#[serde(with = "SavedMonthRecord")] &'a MonthRecord);
    serializer.collect_seq(records.iter().map(Row))
}

#[derive(Serialize)]
struct PayloadRef<'a> {
    metadata: &'a SaveMetadata,
    #[serde(with = "SavedState")]
    state: &'a SimState,
    published_network: Option<&'a PublishedNetwork>,
}

#[derive(Deserialize)]
struct Payload {
    metadata: SaveMetadata,
    #[serde(with = "SavedState")]
    state: SimState,
    published_network: Option<PublishedNetwork>,
}

fn canonical_payload(engine: &SimEngine, metadata: &SaveMetadata) -> Result<Vec<u8>, SaveError> {
    if metadata.city_name.trim().is_empty()
        || metadata.map_preset.trim().is_empty()
        || metadata.display_version.split('.').count() != 4
        || !metadata
            .display_version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(SaveError::InvalidStructure("存档展示信息不合法".into()));
    }
    json_bytes(&PayloadRef {
        metadata,
        state: engine.state(),
        published_network: engine
            .state()
            .network_dirty()
            .then_some(&engine.published_network),
    })
}

const CHECKSUM_START: usize = SAVE_HEADER_LEN - 32;

fn checksum(prefix: &[u8], payload: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(prefix)
        .chain_update(payload)
        .finalize()
        .into()
}

/// revision 和保存时间由调用方指定，本函数不推进提交序号或模拟时间。
pub fn encode_envelope(
    engine: &SimEngine,
    revision: u64,
    metadata: &SaveMetadata,
) -> Result<Vec<u8>, SaveError> {
    let state = engine.state();
    validate_state(state, engine.game_data()).map_err(SaveError::InvalidStructure)?;
    let city = state.city_id.as_bytes();
    if city.is_empty() || city.len() > SAVE_CITY_ID_BYTES || city.contains(&0) {
        return Err(SaveError::InvalidStructure("城市 ID 不合法".into()));
    }
    let payload = canonical_payload(engine, metadata)?;
    let mut bytes = Vec::with_capacity(SAVE_HEADER_LEN + payload.len());
    bytes.extend_from_slice(&SAVE_MAGIC);
    bytes.extend_from_slice(&SAVE_SCHEMA_VERSION.to_le_bytes());
    bytes.extend_from_slice(&ENGINE_RULES_VERSION.to_le_bytes());
    bytes.extend_from_slice(engine.game_data().game_data_hash.as_bytes());
    bytes.extend_from_slice(city);
    bytes.resize(CHECKSUM_START - 16, 0);
    bytes.extend_from_slice(&revision.to_le_bytes());
    bytes.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&checksum(&bytes, &payload));
    bytes.extend_from_slice(&payload);
    Ok(bytes)
}

// 只从已核对过固定长度的头部读取，任何外部长度都不参与切片或分配。
fn read_header(bytes: &[u8]) -> Result<(SaveEnvelopeHeader, &[u8]), SaveError> {
    let (header, payload) =
        bytes
            .split_at_checked(SAVE_HEADER_LEN)
            .ok_or(SaveError::TruncatedHeader {
                expected: SAVE_HEADER_LEN,
                actual: bytes.len(),
            })?;
    check_size(payload.len())?;
    let declared = u64::from_le_bytes(
        header[CHECKSUM_START - 8..CHECKSUM_START]
            .try_into()
            .unwrap(),
    );
    check_size(usize::try_from(declared).unwrap_or(usize::MAX))?;
    if header[..8] != SAVE_MAGIC {
        return Err(SaveError::InvalidMagic);
    }
    if declared != payload.len() as u64 {
        return Err(SaveError::PayloadLengthMismatch {
            declared,
            actual: payload.len(),
        });
    }
    let digest = checksum(&header[..CHECKSUM_START], payload);
    if header[CHECKSUM_START..] != digest {
        return Err(SaveError::ChecksumMismatch);
    }
    let text = |range: std::ops::Range<usize>| {
        std::str::from_utf8(&header[range])
            .map_err(|_| SaveError::InvalidStructure("存档头文本不合法".into()))
    };
    let city = text(80..CHECKSUM_START - 16)?.trim_end_matches('\0');
    if city.is_empty() || city.contains('\0') {
        return Err(SaveError::InvalidStructure("城市 ID 不合法".into()));
    }
    let parsed = SaveEnvelopeHeader {
        magic: SAVE_MAGIC,
        schema_version: u32::from_le_bytes(header[8..12].try_into().unwrap()),
        engine_rules_version: u32::from_le_bytes(header[12..16].try_into().unwrap()),
        game_data_hash: text(16..80)?.into(),
        city_id: city.into(),
        revision: u64::from_le_bytes(
            header[CHECKSUM_START - 16..CHECKSUM_START - 8]
                .try_into()
                .unwrap(),
        ),
        payload_len: declared,
        checksum: format!("{:x}", sha2::digest::Output::<Sha256>::from(digest)),
    };
    Ok((parsed, payload))
}

pub fn decode_envelope(bytes: &[u8]) -> Result<DecodedSave, SaveError> {
    decode_envelope_with_rules(bytes, RuleOverrides::default())
}

/// §9.5 先限长、验头、验摘要，再检查版本、数据表和结构。
pub fn decode_envelope_with_rules(
    bytes: &[u8],
    rules: RuleOverrides,
) -> Result<DecodedSave, SaveError> {
    let (header, payload) = read_header(bytes)?;
    let data = GameData::load_with_rules(rules).map_err(SaveError::InvalidStructure)?;
    validate_save_header(&header, &data.game_data_hash)?;
    let Payload {
        metadata,
        state,
        published_network,
    } = serde_json::from_slice(payload).map_err(|e| SaveError::Serialization(e.to_string()))?;
    if state.city_id != header.city_id {
        return Err(SaveError::InvalidStructure("存档头与城市 ID 不一致".into()));
    }
    validate_state(&state, &data).map_err(SaveError::InvalidStructure)?;
    let mut engine =
        SimEngine::from_state_with_data(state, data).map_err(SaveError::InvalidStructure)?;
    engine
        .restore_publication(published_network)
        .map_err(SaveError::InvalidStructure)?;
    // 同时拒绝重复映射键、非规范 JSON 和原始状态入口会自动修复的矛盾记录。
    if canonical_payload(&engine, &metadata)? != payload {
        return Err(SaveError::InvalidStructure(
            "存档内容不规范或与恢复状态不一致".into(),
        ));
    }
    Ok(DecodedSave {
        header,
        metadata,
        engine,
    })
}

#[cfg(test)]
mod save_corrupt {
    use super::*;
    use sim_protocol::{BendDirection, ProposalResult, SimCommand, SimSpeed, TileCoord};

    fn metadata() -> SaveMetadata {
        SaveMetadata {
            city_name: "格城".into(),
            updated_at: 1_800_000_000_000,
            display_version: "0.0.6.0".into(),
            map_preset: "plain".into(),
        }
    }

    fn city() -> SimEngine {
        SimEngine::new_with_seed([9; 32], "12345678-abcd-4321-9876-123456789abc").unwrap()
    }

    fn city_with_proposal() -> SimEngine {
        let mut engine = city();
        engine.step_ticks(10);
        let template = engine
            .game_data()
            .proposal_templates
            .iter()
            .find(|item| item.template_id == "jobs_quota")
            .unwrap();
        let command = SimCommand::ResolveProposal {
            proposal_id: 1,
            result: ProposalResult::B,
            arrived_tick: 7,
            template_id: template.template_id.clone(),
            template_version: 1,
            effects: template.option_b.effects.clone(),
        };
        assert!(engine.apply_command(command).0.ok);
        engine
    }

    #[test]
    fn jobs_quota_round_trip_preserves_policy_history_and_month_balance() {
        let mut original = city_with_proposal();
        original.state_mut().pending_proposals = 1;
        let bytes = encode_envelope(&original, 1, &metadata()).unwrap();
        let payload = std::str::from_utf8(&bytes[SAVE_HEADER_LEN..]).unwrap();
        assert!(payload.contains(r#""template_id":"jobs_quota""#));
        assert!(!payload.contains("pending_proposals"));

        let loaded = decode_envelope(&bytes).unwrap().engine;
        let before = original.state();
        let state = loaded.state();
        assert_eq!(state.pending_proposals, 0);
        assert_eq!(state.proposal_seq, 1);
        assert_eq!(state.last_proposal_tick, 7);
        assert_eq!(state.month_one_time_cents, 150_000);
        assert_eq!(state.active_policies().count(), 1);
        assert_eq!(state.active_policies, before.active_policies);
        assert_eq!(state.ai_proposal_history.len(), 1);
        assert_eq!(state.ai_proposal_history, before.ai_proposal_history);
        assert_eq!(loaded.compute_state_hash(), original.compute_state_hash());
    }

    #[test]
    fn proposal_replay_restores_the_same_state_hash() {
        let original = city_with_proposal();
        let replayed = SimEngine::replay_from_seed(
            [9; 32],
            original.state().city_id.clone(),
            original.export_replay(),
        )
        .unwrap();
        assert_eq!(replayed.compute_state_hash(), original.compute_state_hash());
    }

    #[test]
    fn fullbuild_before_proposals_loads_with_empty_defaults() {
        let bytes = include_bytes!("../../../../tests/fixtures/fullbuild.simsave");
        let loaded = decode_envelope(bytes).unwrap().engine;
        let state = loaded.state();
        assert!(state.active_policies.is_empty());
        assert!(state.ai_proposal_history.is_empty());
        assert_eq!(state.month_one_time_cents, 0);
        let json = serde_json::to_string(state).unwrap();
        assert!(!json.contains("active_policies"));
        assert!(!json.contains("ai_proposal_history"));
        assert!(!json.contains("month_one_time_cents"));
    }

    #[test]
    fn each_nondefault_proposal_field_changes_the_hash_independently() {
        let mut engine = city_with_proposal();
        let state = engine.state_mut();
        let policy = state.active_policies.pop().unwrap();
        let entry = state.ai_proposal_history.pop().unwrap();
        state.month_one_time_cents = 0;
        let baseline = engine.compute_state_hash();

        engine.state_mut().month_one_time_cents = 1;
        assert_ne!(engine.compute_state_hash(), baseline);
        engine.state_mut().month_one_time_cents = 0;
        engine.state_mut().active_policies.push(policy);
        assert_ne!(engine.compute_state_hash(), baseline);
        engine.state_mut().active_policies.clear();
        engine.state_mut().ai_proposal_history.push(entry);
        assert_ne!(engine.compute_state_hash(), baseline);
    }

    #[test]
    fn quota_is_rejected_outside_the_exact_template_pair() {
        let mut original = city_with_proposal();
        let mut details = metadata();
        details.city_name = "jobs_quota".into();
        assert!(matches!(
            encode_envelope(&original, 1, &details),
            Err(SaveError::InvalidStructure(_))
        ));
        for id in ["jobs_quota_extra", "other_quota"] {
            original.state_mut().ai_proposal_history[0].template_id = id.into();
            assert!(matches!(
                encode_envelope(&original, 1, &metadata()),
                Err(SaveError::InvalidStructure(_))
            ));
        }
    }

    fn place(engine: &mut SimEngine, def_id: &str, x: i32) {
        assert!(
            engine
                .apply_command(SimCommand::PlaceBuilding {
                    def_id: def_id.into(),
                    anchor: TileCoord { x, y: 0 },
                    rotation: 2,
                })
                .0
                .ok
        );
    }

    fn reseal(bytes: &mut [u8]) {
        let (header, payload) = bytes.split_at_mut(SAVE_HEADER_LEN);
        header[CHECKSUM_START - 8..CHECKSUM_START]
            .copy_from_slice(&(payload.len() as u64).to_le_bytes());
        let digest = checksum(&header[..CHECKSUM_START], payload);
        header[CHECKSUM_START..].copy_from_slice(&digest);
    }

    #[test]
    fn manual_save_keeps_published_grids_and_resumes_command_numbers() {
        let mut original = city();
        original.state_mut().rng.stream = u64::MAX;
        original.state_mut().rng.word_pos = (1 << 67) + 3;
        original.set_speed(SimSpeed::X2);
        place(&mut original, "power_coal_s", 0);
        place(&mut original, "water_tower_s", 3);
        let coord = TileCoord { x: 2, y: 0 };
        original.apply_command(SimCommand::PlaceRoadPath {
            start: coord,
            end: coord,
            bend: BendDirection::HorizontalFirst,
        });
        original.step_ticks(10);
        assert_eq!(original.hud_snapshot().power_supply, 1000);
        assert_eq!(original.hud_snapshot().water_supply, 600);
        original.apply_command(SimCommand::SetBudget {
            power: Some(0),
            water: Some(0),
        });
        place(&mut original, "park_small", 5);
        // 即使被拒绝的指令携带任意字符串，回放也不能进入存档。
        assert!(
            !original
                .apply_command(SimCommand::PlaceBuilding {
                    def_id: "sk-test".into(),
                    anchor: coord,
                    rotation: 0,
                })
                .0
                .ok
        );
        let bytes = encode_envelope(&original, 42, &metadata()).unwrap();
        let payload = std::str::from_utf8(&bytes[SAVE_HEADER_LEN..]).unwrap();
        for forbidden in [
            "api_key",
            "apiKey",
            "ai_secrets",
            "sk-",
            "quota",
            "city_epoch",
            "state_seq",
            "overlay_rev",
            "pending_proposals",
            "replay_log",
        ] {
            assert!(!payload.contains(forbidden));
        }
        let DecodedSave {
            header,
            metadata: saved,
            engine: mut loaded,
        } = decode_envelope(&bytes).unwrap();
        assert_eq!(header.magic, SAVE_MAGIC);
        assert_eq!(header.revision, 42);
        assert_eq!(header.payload_len as usize, payload.len());
        assert_eq!(header.city_id, original.state().city_id);
        assert_eq!(header.game_data_hash, original.game_data().game_data_hash);
        assert_eq!(header.checksum.len(), 64);
        assert_eq!(saved, metadata());
        assert_eq!(encode_envelope(&loaded, 42, &saved).unwrap(), bytes);
        assert!(loaded.export_replay().is_empty());
        assert_eq!(loaded.state_seq(), 0);
        assert_eq!(loaded.overlay_rev(), 0);
        assert_eq!(loaded.compute_state_hash(), original.compute_state_hash());
        assert_eq!(loaded.state().rng, original.state().rng);
        assert_eq!(loaded.hud_snapshot(), original.hud_snapshot());
        assert!(loaded.full_snapshot("test").tiles == original.full_snapshot("test").tiles);
        assert!(loaded.power_overlay() == original.power_overlay());
        assert!(loaded.water_overlay() == original.water_overlay());
        assert!(loaded.land_value_overlay() == original.land_value_overlay());
        assert!(loaded.pollution_overlay() == original.pollution_overlay());
        let seq = original.state().command_seq;
        for engine in [&mut original, &mut loaded] {
            let (result, _) = engine.apply_command(SimCommand::SetTaxRates {
                r: Some(10),
                c: None,
                i: None,
            });
            assert_eq!(result.command_id, seq + 1);
            engine.step_ticks(1);
            assert_eq!(engine.hud_snapshot().power_supply, 0);
            assert_eq!(engine.hud_snapshot().water_supply, 0);
        }
        assert_eq!(loaded.compute_state_hash(), original.compute_state_hash());
        assert_eq!(loaded.hud_snapshot(), original.hud_snapshot());
    }

    #[test]
    fn bad_framing_precedes_checksum_and_length_never_drives_allocation() {
        let bytes = encode_envelope(&city(), 1, &metadata()).unwrap();
        for end in [0, 7, SAVE_HEADER_LEN - 1] {
            assert!(matches!(
                decode_envelope(&bytes[..end]),
                Err(SaveError::TruncatedHeader { .. })
            ));
        }
        for end in [SAVE_HEADER_LEN, bytes.len() - 1] {
            assert!(matches!(
                decode_envelope(&bytes[..end]),
                Err(SaveError::PayloadLengthMismatch { .. })
            ));
        }
        let mut bad = bytes.clone();
        bad[0] ^= 1;
        assert_eq!(decode_envelope(&bad).unwrap_err(), SaveError::InvalidMagic);
        bad[CHECKSUM_START - 8..CHECKSUM_START].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(matches!(
            decode_envelope(&bad),
            Err(SaveError::PayloadTooLarge { .. })
        ));
        let mut oversized = vec![0; SAVE_HEADER_LEN + super::super::MAX_SAVE_PAYLOAD_BYTES + 1];
        oversized[..8].copy_from_slice(&SAVE_MAGIC);
        assert!(matches!(
            decode_envelope(&oversized),
            Err(SaveError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn checksum_covers_header_and_payload_before_compatibility_checks() {
        let mut bytes = encode_envelope(&city(), 1, &metadata()).unwrap();
        let mut hash = Sha256::new();
        hash.update(&bytes[..CHECKSUM_START]);
        hash.update(&bytes[SAVE_HEADER_LEN..]);
        assert_eq!(
            &bytes[CHECKSUM_START..SAVE_HEADER_LEN],
            &hash.finalize()[..]
        );
        for at in [
            8,
            12,
            16,
            80,
            CHECKSUM_START - 16,
            CHECKSUM_START,
            SAVE_HEADER_LEN,
            bytes.len() - 1,
        ] {
            bytes[at] ^= 1;
            assert_eq!(
                decode_envelope(&bytes).unwrap_err(),
                SaveError::ChecksumMismatch
            );
            bytes[at] ^= 1;
        }
    }

    #[test]
    fn valid_checksums_cannot_bypass_beta_compatibility_or_city_identity() {
        let bytes = encode_envelope(&city(), 1, &metadata()).unwrap();
        let current = SAVE_SCHEMA_VERSION;
        for (at, value, expected) in [
            (
                8,
                current - 1,
                SaveError::LegacyBetaSave {
                    found: current - 1,
                    current,
                },
            ),
            (
                8,
                current + 1,
                SaveError::UnsupportedFutureVersion {
                    found: current + 1,
                    current,
                },
            ),
            (
                12,
                ENGINE_RULES_VERSION + 1,
                SaveError::IncompatibleRulesOrData,
            ),
        ] {
            let mut bad = bytes.clone();
            bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
            reseal(&mut bad);
            assert_eq!(decode_envelope(&bad).unwrap_err(), expected);
        }
        let mut bad = bytes.clone();
        bad[16..80].fill(b'0');
        reseal(&mut bad);
        assert_eq!(
            decode_envelope(&bad).unwrap_err(),
            SaveError::IncompatibleRulesOrData
        );
        let mut bad = bytes;
        bad[80] = b'0';
        reseal(&mut bad);
        assert!(matches!(
            decode_envelope(&bad),
            Err(SaveError::InvalidStructure(_))
        ));
    }

    #[test]
    fn invalid_state_is_rejected_even_with_a_valid_checksum() {
        let mut original = city();
        place(&mut original, "power_coal_s", 0);
        original.step_ticks(1);
        let bytes = encode_envelope(&original, 1, &metadata()).unwrap();
        let reject = |edit: fn(&mut SimState)| {
            let mut broken = original.clone();
            edit(broken.state_mut());
            let mut bad = bytes[..SAVE_HEADER_LEN].to_vec();
            bad.extend(canonical_payload(&broken, &metadata()).unwrap());
            reseal(&mut bad);
            assert!(matches!(
                decode_envelope(&bad),
                Err(SaveError::InvalidStructure(_))
            ));
        };
        reject(|s| {
            s.tiles.pop();
        });
        reject(|s| s.tiles[0].index = u16::MAX);
        reject(|s| s.tiles[1].building_id = None);
        reject(|s| s.tiles[1].is_anchor = true);
        reject(|s| s.tiles[64].rotation = 1);
        reject(|s| s.next_entity_id = s.tiles[0].building_id.unwrap());
        reject(|s| s.building_order.by_id.clear());
        reject(|s| s.rng.word_pos = 1 << 68);
        reject(|s| s.tax_i = 21);
        reject(|s| s.emergency_aid_months = 1);
        reject(|s| s.deficit_warning_held = true);
        reject(|s| s.month = 2);
        reject(|s| {
            s.bad_days_by_building.insert(4097, 1);
        });
    }

    #[test]
    fn manual_payload_requires_fields_and_rejects_forbidden_text() {
        let engine = city();
        let mut bytes = encode_envelope(&engine, 1, &metadata()).unwrap();
        let mut json: serde_json::Value =
            serde_json::from_slice(&bytes[SAVE_HEADER_LEN..]).unwrap();
        assert_eq!(json["state"]["emergency_aid_claimed"], false);
        json["state"]
            .as_object_mut()
            .unwrap()
            .remove("water_topology_dirty")
            .unwrap();
        bytes.truncate(SAVE_HEADER_LEN);
        bytes.extend(serde_json::to_vec(&json).unwrap());
        reseal(&mut bytes);
        assert!(matches!(
            decode_envelope(&bytes),
            Err(SaveError::Serialization(_))
        ));
        let mut meta = metadata();
        meta.city_name = "sk-example".into();
        assert!(matches!(
            encode_envelope(&engine, 1, &meta),
            Err(SaveError::InvalidStructure(_))
        ));
    }
}
