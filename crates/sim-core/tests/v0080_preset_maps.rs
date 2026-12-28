//! 0.0.8.0 切片 1：预设地形、建拆边界、城市身份与存档兼容。
mod common;

use sha2::{Digest, Sha256};
use sim_core::{
    hash, map,
    preset_maps::{generate, COASTAL_PLAIN, PLAIN, PRESETS, RIVER_VALLEY},
    save::{
        decode_envelope, decode_state_payload, encode_envelope, encode_state_payload, SaveError,
        SaveMetadata, SAVE_HEADER_LEN,
    },
    SimEngine, DEFAULT_CITY_NAME,
};
use sim_protocol::{
    BendDirection::HorizontalFirst,
    CommandResult, RejectedTile, ReplayEntry, SimCommand,
    TerrainKind::{self, Mountain, Plain, Water},
    TileCoord, TileOccupancy,
    TileRejectReason::{self, InvalidTerrain, NothingToBulldoze},
    TileSnapshot,
    ZoneKind::{Commercial, Industrial, Residential},
};

const SEED: [u8; 32] = [8; 32];
const CITY_ID: &str = "preset";
const MAPS: [&str; 2] = [COASTAL_PLAIN, RIVER_VALLEY];

fn city(map_id: &str) -> SimEngine {
    SimEngine::new_with_preset(SEED, CITY_ID, "云川市", map_id).unwrap()
}

fn save_bytes(city: &SimEngine) -> Vec<u8> {
    // 展示信息仍使用旧默认值，城市身份必须从模拟状态恢复。
    let metadata = SaveMetadata {
        city_name: DEFAULT_CITY_NAME.into(),
        map_preset: PLAIN.into(),
        updated_at: 0,
        display_version: "0.0.1.0".into(),
    };
    encode_envelope(city, 1, &metadata).unwrap()
}

fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: HorizontalFirst,
    }
}

fn footprint(tiles: &[TileSnapshot], terrain: TerrainKind) -> Vec<u16> {
    tiles
        .iter()
        .filter(|t| t.terrain == terrain)
        .map(|t| t.index)
        .collect()
}

#[test]
fn presets_have_distinct_stable_terrain() {
    assert_eq!((map::WIDTH, map::HEIGHT), (64, 64));
    let [coast, valley] = MAPS.map(|id| generate(id).unwrap());
    for (id, name, tiles, water, mountains) in [
        (COASTAL_PLAIN, "滨海平原", &coast, 716, 164),
        (RIVER_VALLEY, "河谷盆地", &valley, 192, 360),
    ] {
        assert!(PRESETS.iter().any(|p| p.id == id && p.name == name));
        assert_eq!(tiles.len(), 4096);
        assert_eq!(footprint(tiles, Water).len(), water);
        assert_eq!(footprint(tiles, Mountain).len(), mountains);
        assert!(footprint(tiles, Plain).len() >= 3072);
        for (i, tile) in tiles.iter().enumerate() {
            assert_eq!(usize::from(tile.index), i);
            assert_eq!(tile.occupancy, TileOccupancy::Empty);
        }
    }
    for terrain in [Water, Mountain] {
        assert_ne!(footprint(&coast, terrain), footprint(&valley, terrain));
    }
}

#[test]
fn generation_is_repeatable_and_independent_of_city_seed() {
    for id in MAPS {
        let tiles = generate(id).unwrap();
        assert!(generate(id).unwrap() == tiles, "{id}");
        let first = city(id);
        let other = SimEngine::new_with_preset([9; 32], CITY_ID, "云川市", id).unwrap();
        assert!(
            first.state().tiles == tiles && other.state().tiles == tiles,
            "{id}"
        );
        assert_eq!(first.compute_state_hash(), city(id).compute_state_hash());
    }
}

#[test]
fn unknown_map_is_rejected_at_both_entry_points() {
    assert!(generate("unknown").is_err());
    assert!(SimEngine::new_with_preset(SEED, CITY_ID, "云川市", "unknown").is_err());
}

#[test]
fn default_cities_keep_plain_terrain_and_legacy_payloads() {
    for city in [
        SimEngine::new_with_seed(SEED, CITY_ID).unwrap(),
        SimEngine::new_from_seed(SEED).unwrap(),
    ] {
        let state = city.state();
        assert_eq!(state.map_id, "plain");
        assert_eq!(state.city_name, "格城");
        assert!(state.tiles == map::empty_map());

        let raw = encode_state_payload(state).unwrap();
        let bytes = save_bytes(&city);
        let payload: serde_json::Value = serde_json::from_slice(&bytes[SAVE_HEADER_LEN..]).unwrap();
        let raw_state: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        // metadata.city_name 是既有展示字段，只检查两种格式的模拟状态。
        for json in [&raw_state, &payload["state"]] {
            assert!(json.get("city_id").is_some());
            assert!(json.get("city_name").is_none());
            assert!(json.get("map_id").is_none());
        }
        assert!(decode_state_payload(&raw).unwrap() == *state);
        let restored = decode_envelope(&bytes).unwrap().engine;
        assert!(restored.state() == state);
        assert_eq!(save_bytes(&restored), bytes);
    }
}

#[test]
fn city_names_are_trimmed_and_limited_by_unicode_scalar_count() {
    let new = |name: &str| SimEngine::new_with_preset(SEED, CITY_ID, name, COASTAL_PLAIN);
    for name in ["", " \t　\n"] {
        assert_eq!(new(name).unwrap().state().city_name, "格城");
    }
    assert_eq!(new("  云川市　").unwrap().state().city_name, "云川市");
    let full = "城".repeat(16);
    assert_eq!(new(&format!("　{full} ")).unwrap().state().city_name, full);
    assert!(new(&"城".repeat(17)).is_err());
}

#[test]
fn new_city_rejects_names_forbidden_by_the_save_format() {
    assert!(SimEngine::new_with_preset(SEED, CITY_ID, "state_seq", PLAIN).is_err());
}

#[test]
fn hash_includes_each_identity_field_even_with_identical_tiles() {
    let coast = city(COASTAL_PLAIN);
    let renamed = SimEngine::new_with_preset(SEED, CITY_ID, "松江", COASTAL_PLAIN).unwrap();
    assert_ne!(coast.compute_state_hash(), renamed.compute_state_hash());
    assert_ne!(
        coast.compute_state_hash(),
        city(RIVER_VALLEY).compute_state_hash()
    );

    // 只替换 ID，排除水体和山地自身对哈希的影响。该副本只用于哈希，不作为合法存档。
    let mut changed = coast.state().clone();
    changed.map_id = RIVER_VALLEY.into();
    assert_ne!(
        coast.compute_state_hash(),
        hash::compute_state_hash(&changed, &coast.game_data().game_data_hash)
    );
    let plain = SimEngine::new_with_seed(SEED, CITY_ID).unwrap();
    assert_ne!(plain.compute_state_hash(), city(PLAIN).compute_state_hash());
}

#[test]
fn preset_city_roundtrips_with_pending_network_update() {
    for map_id in MAPS {
        let mut city = city(map_id);
        let center = TileCoord { x: 32, y: 32 };
        let (result, _) = city.apply_command(road(center, center));
        assert_eq!(result.accepted_tiles.len(), 1);
        assert!(city.state().power_topology_dirty);
        let bytes = save_bytes(&city);
        let restored = decode_envelope(&bytes).unwrap().engine;
        assert_eq!(restored.state().city_name, "云川市");
        assert_eq!(restored.state().map_id, map_id);
        assert!(restored.state().tiles == city.state().tiles);
        assert_eq!(restored.compute_state_hash(), city.compute_state_hash());
    }
}

/// 只改一处规范 JSON 文本，保持字段顺序不变。按 .simsave 头布局回填载荷长度和摘要。
fn replace_in_save(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let (header, payload) = bytes.split_at(SAVE_HEADER_LEN);
    let original = std::str::from_utf8(payload).unwrap();
    let edited = original.replacen(from, to, 1);
    assert!(edited != original, "未替换 {from}");
    let mut out = header.to_vec();
    let checksum_start = SAVE_HEADER_LEN - 32;
    out[checksum_start - 8..checksum_start].copy_from_slice(&(edited.len() as u64).to_le_bytes());
    let digest = Sha256::new()
        .chain_update(&out[..checksum_start])
        .chain_update(edited.as_bytes())
        .finalize();
    out[checksum_start..].copy_from_slice(&digest);
    out.extend_from_slice(edited.as_bytes());
    out
}

#[test]
fn invalid_identity_and_terrain_fail_structure_checks_with_valid_checksum() {
    let bytes = save_bytes(&city(COASTAL_PLAIN));
    // 合法改名应能读回，证明替换后长度、校验和与 JSON 编码仍有效。
    let renamed = replace_in_save(&bytes, "云川市", "滨城");
    assert_eq!(
        decode_envelope(&renamed).unwrap().engine.state().city_name,
        "滨城"
    );

    let too_long = "城".repeat(17);
    for (from, to, reason) in [
        ("coastal_plain", "unknown", "地图"),
        ("云川市", " 云川市　", "城市名"),
        ("云川市", too_long.as_str(), "城市名"),
        (r#""terrain":"water""#, r#""terrain":"plain""#, "地形"),
    ] {
        let bad = replace_in_save(&bytes, from, to);
        let error = decode_envelope(&bad).unwrap_err();
        assert!(
            matches!(&error, SaveError::InvalidStructure(message) if message.contains(reason)),
            "{error:?}"
        );
    }
}

fn rejected(index: u16, reason: TileRejectReason) -> RejectedTile {
    RejectedTile {
        index: Some(index),
        coord: map::index_to_coord(index),
        reason,
    }
}

/// 所有拒绝和全跳过都照常写入指令流水与回放。除这两项外，逐字段比较完整状态。
fn unchanged(city: &mut SimEngine, command: SimCommand) -> CommandResult {
    let mut expected = city.state().clone();
    expected.command_seq += 1;
    expected.replay_log.push(ReplayEntry {
        tick: expected.tick,
        command_seq: expected.command_seq,
        command: command.clone(),
    });
    let seq = city.state_seq();
    let (result, dirty) = city.apply_command(command);
    assert!(city.state() == &expected, "拒绝后状态不符 {result:?}");
    assert_eq!(city.state_seq(), seq);
    assert_eq!(result.state_seq, seq);
    assert_eq!(result.total_cost_cents, 0);
    assert!(result.accepted_tiles.is_empty() && dirty.is_empty());
    result
}

#[test]
fn single_tile_construction_and_bulldozing_leave_water_and_mountains_untouched() {
    for id in MAPS {
        let mut city = city(id);
        for terrain in [Water, Mountain] {
            let index = city
                .state()
                .tiles
                .iter()
                .find(|t| t.terrain == terrain)
                .unwrap()
                .index;
            let p = map::index_to_coord(index);
            let zone = |zone| SimCommand::PlaceZoneRect {
                zone,
                start: p,
                end: p,
            };
            for command in [
                road(p, p),
                SimCommand::PlacePowerLinePath {
                    start: p,
                    end: p,
                    bend: HorizontalFirst,
                },
                zone(Residential),
                zone(Commercial),
                zone(Industrial),
                common::water_tower(p.x, p.y),
                SimCommand::PlaceBuilding {
                    def_id: "park_small".into(),
                    anchor: p,
                    rotation: 0,
                },
            ] {
                let building = matches!(command, SimCommand::PlaceBuilding { .. });
                let result = unchanged(&mut city, command);
                assert_eq!(result.ok, !building);
                assert_eq!(result.error.is_some(), building);
                assert_eq!(result.rejected_tiles, [rejected(index, InvalidTerrain)]);
            }
            let result = unchanged(&mut city, SimCommand::BulldozeRect { start: p, end: p });
            assert!(result.ok);
            assert_eq!(result.rejected_tiles, [rejected(index, NothingToBulldoze)]);
        }
    }
}

#[test]
fn one_invalid_non_anchor_tile_rejects_the_entire_power_plant() {
    // 四个边界点均只有右下角不可建，避免仅检查锚点的错误实现通过。
    for (id, x, y, terrain) in [
        (COASTAL_PLAIN, 54, 0, Water),
        (COASTAL_PLAIN, 9, 6, Mountain),
        (RIVER_VALLEY, 10, 8, Water),
        (RIVER_VALLEY, 61, 18, Mountain),
    ] {
        let mut city = city(id);
        let i = map::coord_to_index(TileCoord { x, y }).unwrap();
        let footprint = [i, i + 1, i + map::WIDTH, i + map::WIDTH + 1];
        assert_eq!(
            footprint.map(|n| city.state().tiles[usize::from(n)].terrain),
            [Plain, Plain, Plain, terrain]
        );
        let result = unchanged(&mut city, common::coal_plant(x, y));
        assert!(!result.ok && result.error.is_some());
        assert_eq!(
            result.rejected_tiles,
            [rejected(footprint[3], InvalidTerrain)]
        );
    }
}

#[test]
fn mixed_road_drag_and_demolition_only_change_plain_tiles() {
    // 第 12 行在两张图上都跨越山地、平地和水体。
    let start = TileCoord { x: 0, y: 12 };
    let end = TileCoord { x: 63, y: 12 };
    for id in MAPS {
        let mut city = city(id);
        let original = city.state().tiles.clone();
        let first = usize::from(map::coord_to_index(start).unwrap());
        let row = &original[first..first + usize::from(map::WIDTH)];
        let plain = footprint(row, Plain);
        assert!(!plain.is_empty());
        for kind in [Water, Mountain] {
            assert!(footprint(row, kind).len() >= 2);
        }
        let blocked = |reason| {
            row.iter()
                .filter(|t| t.terrain != Plain)
                .map(|t| rejected(t.index, reason))
                .collect::<Vec<_>>()
        };
        let (built, _) = city.apply_command(road(start, end));
        assert!(built.ok);
        assert_eq!(built.accepted_tiles, plain);
        assert_eq!(built.rejected_tiles, blocked(InvalidTerrain));
        let unit_cost = city
            .game_data()
            .find_building(sim_core::ROAD_BASIC_DEF_ID)
            .unwrap()
            .cost_cents;
        assert_eq!(built.total_cost_cents, unit_cost * plain.len() as i64);
        for tile in row {
            let current = &city.state().tiles[usize::from(tile.index)];
            if tile.terrain == Plain {
                assert_eq!(current.occupancy, TileOccupancy::Road);
            } else {
                assert_eq!(current, tile);
            }
        }
        let (removed, _) = city.apply_command(SimCommand::BulldozeRect { start, end });
        assert!(removed.ok);
        assert_eq!(removed.accepted_tiles, plain);
        assert_eq!(removed.rejected_tiles, blocked(NothingToBulldoze));
        assert_eq!(
            removed.total_cost_cents,
            -(unit_cost * 30 / 100) * plain.len() as i64
        );
        assert!(city.state().tiles == original, "{id} 拆除后未恢复原地块");
    }
}
