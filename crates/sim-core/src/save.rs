//! 存档边界（V6、D-T-36）。内核负责版本校验和规范化 JSON，磁盘封装由壳层负责。

pub use sim_protocol::save::{SaveEnvelopeHeader, SaveError, MIGRATIONS, SAVE_MAGIC};

use crate::SimState;

// 当前内核的版本用于存档头校验和确定性哈希。协议层同步后可恢复重导出。
/// D-T-49：规则 5 启用区划升级、荒废、复苏及地价优先开工。
pub const ENGINE_RULES_VERSION: u32 = 5;
/// §9.4：新增必填的逐栋计数器，旧结构无法还原连续天数。
pub const SAVE_SCHEMA_VERSION: u32 = 2;

fn check_schema_version(found: u32) -> Result<(), SaveError> {
    let current = SAVE_SCHEMA_VERSION;
    match found.cmp(&current) {
        std::cmp::Ordering::Less => Err(SaveError::LegacyBetaSave { found, current }),
        std::cmp::Ordering::Greater => Err(SaveError::UnsupportedFutureVersion { found, current }),
        std::cmp::Ordering::Equal => Ok(()),
    }
}

/// V6：解码载荷前核对存档头与实际加载的游戏数据。0.1.0.0 前三项版本必须全等。
pub fn validate_save_header(
    header: &SaveEnvelopeHeader,
    game_data_hash: &str,
) -> Result<(), SaveError> {
    if header.magic != SAVE_MAGIC {
        return Err(SaveError::InvalidMagic);
    }
    check_schema_version(header.schema_version)?;
    if header.engine_rules_version != ENGINE_RULES_VERSION
        || header.game_data_hash != game_data_hash
    {
        return Err(SaveError::IncompatibleRulesOrData);
    }
    Ok(())
}

/// 测试版不迁移旧档，保留原有 JSON 迁移入口。
pub fn migrate_payload(
    from_version: u32,
    payload: serde_json::Value,
) -> Result<serde_json::Value, SaveError> {
    check_schema_version(from_version)?;
    Ok(payload)
}

/// 按固定字段顺序和 BTreeMap 键序编码核心状态。
pub fn encode_state_payload(state: &SimState) -> Result<Vec<u8>, SaveError> {
    serde_json::to_vec(state).map_err(|e| SaveError::Serialization(e.to_string()))
}

/// 从规范化 JSON payload 解码核心状态。
pub fn decode_state_payload(payload: &[u8]) -> Result<SimState, SaveError> {
    serde_json::from_slice(payload).map_err(|e| SaveError::Serialization(e.to_string()))
}

/// 带头载荷先按 D-T-36 拒绝不兼容版本。长度、校验和由磁盘封装层负责。
pub fn decode_state_payload_with_header(
    header: &SaveEnvelopeHeader,
    game_data_hash: &str,
    payload: &[u8],
) -> Result<SimState, SaveError> {
    validate_save_header(header, game_data_hash)?;
    decode_state_payload(payload)
}

/// 无 Envelope 的内存载荷入口，先校验结构版本再解析。
pub fn decode_state_payload_at_version(
    schema_version: u32,
    payload: &[u8],
) -> Result<SimState, SaveError> {
    check_schema_version(schema_version)?;
    decode_state_payload(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_protocol::types::{BendDirection, SimCommand, TileCoord};

    fn seed() -> [u8; 32] {
        [3u8; 32]
    }

    #[test]
    fn state_payload_roundtrip_keeps_hash() {
        let mut engine = crate::SimEngine::new_with_seed(seed(), "city-save").unwrap();
        let _ = engine.apply_command(SimCommand::PlaceRoadPath {
            start: TileCoord { x: 7, y: 7 },
            end: TileCoord { x: 7, y: 7 },
            bend: BendDirection::HorizontalFirst,
        });
        let hash = engine.compute_state_hash();
        let payload = encode_state_payload(engine.state()).unwrap();
        let decoded = decode_state_payload(&payload).unwrap();
        let restored = crate::SimEngine::from_state(decoded).unwrap();
        assert_eq!(restored.compute_state_hash(), hash);
    }

    #[test]
    fn payload_has_no_secret_or_render_seq_fields() {
        let engine = crate::SimEngine::new_with_seed(seed(), "city-scan").unwrap();
        let payload = String::from_utf8(encode_state_payload(engine.state()).unwrap()).unwrap();
        for forbidden in [
            "api_key",
            "apiKey",
            "ai_secrets",
            "sk-",
            "quota",
            "city_epoch",
            "state_seq",
        ] {
            assert!(!payload.contains(forbidden), "状态载荷不得出现 {forbidden}");
        }
    }

    #[test]
    fn decode_at_current_and_future_versions() {
        let engine = crate::SimEngine::new_with_seed(seed(), "city-ver").unwrap();
        let payload = encode_state_payload(engine.state()).unwrap();
        // 当前版本：直接解码
        assert!(decode_state_payload_at_version(SAVE_SCHEMA_VERSION, &payload).is_ok());
        // 高版本：结构化拒绝，不 panic
        assert_eq!(
            decode_state_payload_at_version(SAVE_SCHEMA_VERSION + 1, &payload).unwrap_err(),
            SaveError::UnsupportedFutureVersion {
                found: SAVE_SCHEMA_VERSION + 1,
                current: SAVE_SCHEMA_VERSION,
            }
        );
        // 低版本无迁移步：按旧测试版拒读
        assert_eq!(
            decode_state_payload_at_version(0, &payload).unwrap_err(),
            SaveError::LegacyBetaSave {
                found: 0,
                current: SAVE_SCHEMA_VERSION,
            }
        );
    }

    #[test]
    fn beta_header_requires_current_schema_rules_and_data() {
        let city = crate::SimEngine::new_from_seed(seed()).unwrap();
        let hash = &city.game_data().game_data_hash;
        let mut header = SaveEnvelopeHeader {
            magic: SAVE_MAGIC,
            schema_version: SAVE_SCHEMA_VERSION,
            engine_rules_version: ENGINE_RULES_VERSION,
            game_data_hash: hash.clone(),
            city_id: city.state().city_id.clone(),
            revision: 1,
            payload_len: 0,
            checksum: String::new(),
        };
        assert_eq!(validate_save_header(&header, hash), Ok(()));
        assert_eq!(
            validate_save_header(&header, "other"),
            Err(SaveError::IncompatibleRulesOrData)
        );
        header.engine_rules_version = 4;
        assert_eq!(
            decode_state_payload_with_header(&header, hash, b"").unwrap_err(),
            SaveError::IncompatibleRulesOrData
        );
        header.engine_rules_version = ENGINE_RULES_VERSION;
        header.schema_version = 1;
        assert_eq!(
            validate_save_header(&header, hash),
            Err(SaveError::LegacyBetaSave {
                found: 1,
                current: SAVE_SCHEMA_VERSION
            })
        );
    }

    #[test]
    fn decode_garbage_is_structured_error_not_panic() {
        let err = decode_state_payload(b"not-json").unwrap_err();
        assert!(matches!(err, SaveError::Serialization(_)));
        let truncated = decode_state_payload(b"{\"city_id\":\"x\"").unwrap_err();
        assert!(matches!(truncated, SaveError::Serialization(_)));
    }
}
