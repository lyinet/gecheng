//! 格城 v0.0.0.1 验收用例（测试工程师）。
//!
//! 对应产品验收单 0.0.0.1 第 2、5、6 条中可由 cargo test 机械检查的部分：
//! - 第 2 条：单格铺路由内核扣款（5,000,000 分 → 4,990,000 分）、重复点击不扣款；
//! - 第 5 条：状态哈希与内存往返（骨架单测 `memory_serialization_roundtrip...` 已覆盖往返，这里补验收边界）；
//! - 第 6 条：同种子同指令回放状态哈希一致（D-T-27）。
//!
//! 骨架单测已覆盖「内存往返 + 回放一次」的基本路径（D-T-29），本文件不重复，
//! 只补验收要求的强版本：两个独立引擎逐指令比对、资金边界、拒绝路径、道路掩码与回放流完整性。

use sim_core::{coord_to_index, SimEngine, INITIAL_TREASURY_CENTS, ROAD_BASIC_DEF_ID};
use sim_protocol::types::{
    BendDirection, CommandErrorCode, SimCommand, SimSpeed, TerrainKind, TileCoord, TileOccupancy,
    TileRejectReason, MAP_HEIGHT, MAP_WIDTH, ROAD_MASK_E, ROAD_MASK_N, ROAD_MASK_S, ROAD_MASK_W,
    TILE_COUNT,
};

const CITY_ID: &str = "city-v0001-acceptance";

fn test_seed() -> [u8; 32] {
    [0x5A; 32]
}

fn road_cmd(x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x, y },
        end: TileCoord { x, y },
        bend: BendDirection::HorizontalFirst,
    }
}

fn tile_mask(engine: &SimEngine, x: i32, y: i32) -> u8 {
    let index = coord_to_index(TileCoord { x, y }).expect("坐标应在地图内");
    engine.state().tiles[index as usize].road_mask
}

/// 验收第 2 条的前置：开局状态与产品验收单的冻结值一致。
#[test]
fn initial_state_matches_frozen_acceptance_values() {
    let engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");

    assert_eq!(engine.state().treasury_cents, INITIAL_TREASURY_CENTS);
    assert_eq!(engine.state().treasury_cents, 5_000_000);
    assert_eq!(engine.state().tick, 0);
    assert_eq!(
        (
            engine.state().year,
            engine.state().month,
            engine.state().day
        ),
        (1, 1, 1)
    );
    assert_eq!(engine.state().speed, SimSpeed::Paused);
    assert_eq!(engine.state().tiles.len(), TILE_COUNT);
    assert_eq!(TILE_COUNT, 64 * 64);

    for tile in &engine.state().tiles {
        assert_eq!(tile.terrain, TerrainKind::Plain);
        assert_eq!(tile.occupancy, TileOccupancy::Empty);
        assert_eq!(tile.road_mask, 0);
    }

    let hud = engine.hud_snapshot();
    assert_eq!(hud.treasury_cents, 5_000_000);
    assert_eq!((hud.tick, hud.year, hud.month, hud.day), (0, 1, 1, 1));
    assert_eq!(hud.speed, SimSpeed::Paused);

    let snapshot = engine.full_snapshot("0.0.0.1");
    assert_eq!(
        (snapshot.map_width, snapshot.map_height),
        (MAP_WIDTH, MAP_HEIGHT)
    );
    assert_eq!(snapshot.display_version, "0.0.0.1");
}

/// 验收第 2 条：单格铺路扣 10,000 分（¥100），道路定义来自 buildings.json（T3）。
#[test]
fn single_road_costs_exactly_100_yuan_and_updates_hud() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");

    let cost_cents = engine
        .game_data()
        .find_building(ROAD_BASIC_DEF_ID)
        .expect("buildings.json 必须有 road_basic")
        .cost_cents;
    assert_eq!(
        cost_cents, 10_000,
        "road_basic 造价应为 ¥100（sim-rules §4）"
    );

    let (result, dirty) = engine.apply_command(road_cmd(10, 10));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles, vec![10 * 64 + 10]);
    assert!(result.rejected_tiles.is_empty());
    assert_eq!(result.total_cost_cents, cost_cents);
    assert_eq!(engine.state().treasury_cents, 4_990_000);
    assert_eq!(engine.hud_snapshot().treasury_cents, 4_990_000);

    let index = coord_to_index(TileCoord { x: 10, y: 10 }).expect("坐标应在地图内");
    let tile = &engine.state().tiles[index as usize];
    assert_eq!(tile.occupancy, TileOccupancy::Road);
    assert_eq!(tile.def_id.as_deref(), Some(ROAD_BASIC_DEF_ID));
    assert_eq!(tile.level, 1);
    assert!(tile.is_anchor);
    assert_eq!(dirty.len(), 1);
    assert_eq!(dirty[0].index, index);
}

/// 验收第 2 条补充：国库恰好 ¥100 时可铺，差 1 分整条拒绝且不扣款。
#[test]
fn treasury_boundary_exact_cost_succeeds_and_one_cent_short_is_rejected() {
    let engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");
    let mut state = engine.state().clone();
    state.treasury_cents = 10_000;
    let mut exact = SimEngine::from_state(state).expect("应能从状态恢复引擎");
    let (ok_result, _) = exact.apply_command(road_cmd(1, 1));
    assert!(ok_result.ok);
    assert_eq!(exact.state().treasury_cents, 0);

    let mut state = engine.state().clone();
    state.treasury_cents = 9_999;
    let mut short = SimEngine::from_state(state).expect("应能从状态恢复引擎");
    let (result, dirty) = short.apply_command(road_cmd(1, 1));
    assert!(!result.ok);
    assert_eq!(
        result.error,
        Some(CommandErrorCode::InsufficientFunds {
            needed_cents: 10_000,
            available_cents: 9_999,
        })
    );
    assert_eq!(result.total_cost_cents, 0);
    assert!(dirty.is_empty());
    assert_eq!(short.state().treasury_cents, 9_999);
    assert_eq!(
        short.state().tiles[coord_to_index(TileCoord { x: 1, y: 1 }).unwrap() as usize].occupancy,
        TileOccupancy::Empty
    );
}

/// 验收第 2 条补充：同格再点、越界点击都跳过/拒绝且不扣款。
#[test]
fn occupied_and_out_of_bounds_are_rejected_without_deduction() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");
    let _ = engine.apply_command(road_cmd(5, 5));

    let (dup, dirty) = engine.apply_command(road_cmd(5, 5));
    assert!(dup.ok);
    assert!(dup.accepted_tiles.is_empty());
    assert_eq!(dup.total_cost_cents, 0);
    assert_eq!(dup.rejected_tiles.len(), 1);
    assert_eq!(dup.rejected_tiles[0].reason, TileRejectReason::Occupied);
    assert!(dirty.is_empty());
    assert_eq!(engine.state().treasury_cents, 4_990_000);

    for (x, y) in [(-1, 0), (64, 0), (0, 64), (64, 64)] {
        let (out, dirty) = engine.apply_command(road_cmd(x, y));
        assert!(out.ok, "越界属于单格跳过，不是整条失败");
        assert!(out.accepted_tiles.is_empty());
        assert_eq!(out.total_cost_cents, 0);
        assert_eq!(out.rejected_tiles[0].reason, TileRejectReason::OutOfBounds);
        assert_eq!(out.rejected_tiles[0].index, None);
        assert!(dirty.is_empty());
    }
    assert_eq!(
        engine.state().treasury_cents,
        4_990_000,
        "跳过与越界都不得扣款"
    );
}

/// 接口定论：0.0.0.1 只收单格（start == end），拖拽批量返回 UnsupportedInVersion。
#[test]
fn drag_road_path_is_unsupported_in_v0_0_0_1() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");
    let (result, dirty) = engine.apply_command(SimCommand::PlaceRoadPath {
        start: TileCoord { x: 1, y: 1 },
        end: TileCoord { x: 4, y: 1 },
        bend: BendDirection::HorizontalFirst,
    });
    assert!(!result.ok);
    assert!(dirty.is_empty());
    assert_eq!(
        result.error,
        Some(CommandErrorCode::UnsupportedInVersion {
            feature: "drag_road_path".to_string(),
        })
    );
    assert_eq!(engine.state().treasury_cents, 5_000_000);
}

/// tech §8.3：4-bit 掩码 N=1 / E=2 / S=4 / W=8，由内核计算并随脏地块下发。
#[test]
fn road_mask_bits_follow_cardinal_neighbors() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");
    let _ = engine.apply_command(road_cmd(10, 10));
    assert_eq!(tile_mask(&engine, 10, 10), 0);

    let (_, dirty_n) = engine.apply_command(road_cmd(10, 9));
    assert_eq!(tile_mask(&engine, 10, 10), ROAD_MASK_N);
    assert_eq!(tile_mask(&engine, 10, 9), ROAD_MASK_S);
    assert_eq!(dirty_n.len(), 2, "新格与北邻都应进脏地块列表");

    let _ = engine.apply_command(road_cmd(11, 10));
    assert_eq!(tile_mask(&engine, 10, 10), ROAD_MASK_N | ROAD_MASK_E);
    assert_eq!(tile_mask(&engine, 11, 10), ROAD_MASK_W);

    let _ = engine.apply_command(road_cmd(10, 11));
    assert_eq!(
        tile_mask(&engine, 10, 10),
        ROAD_MASK_N | ROAD_MASK_E | ROAD_MASK_S
    );
    assert_eq!(tile_mask(&engine, 10, 11), ROAD_MASK_N);

    let _ = engine.apply_command(road_cmd(9, 10));
    assert_eq!(
        tile_mask(&engine, 10, 10),
        ROAD_MASK_N | ROAD_MASK_E | ROAD_MASK_S | ROAD_MASK_W
    );
    assert_eq!(tile_mask(&engine, 9, 10), ROAD_MASK_E);
}

/// tech §8.3：地图边缘不环绕，越界邻格按非道路处理。
#[test]
fn road_mask_at_map_edges_does_not_wrap() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");
    for (x, y) in [(0, 0), (63, 0), (0, 63), (63, 63)] {
        let (result, _) = engine.apply_command(road_cmd(x, y));
        assert!(result.ok);
        assert_eq!(tile_mask(&engine, x, y), 0, "四角互不相邻，不得环绕");
    }
    let _ = engine.apply_command(road_cmd(1, 0));
    assert_eq!(tile_mask(&engine, 0, 0), ROAD_MASK_E);
    assert_eq!(tile_mask(&engine, 1, 0), ROAD_MASK_W);
    assert_eq!(coord_to_index(TileCoord { x: 63, y: 63 }), Some(4095));
}

/// 验收第 6 条：同种子同指令，两个独立引擎在每条指令后状态哈希都一致（D-T-27）。
#[test]
fn same_seed_same_commands_hash_identical_after_every_command() {
    let mut a = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("引擎 A");
    let mut b = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("引擎 B");
    assert_eq!(a.compute_state_hash(), b.compute_state_hash());

    // 含重复点击与越界点击，验证拒绝路径也不会引入不确定性。
    let commands = [
        road_cmd(10, 10),
        road_cmd(10, 10),
        road_cmd(64, 10),
        road_cmd(0, 0),
        road_cmd(63, 63),
        road_cmd(63, 62),
    ];
    for (step, cmd) in commands.iter().enumerate() {
        let (ra, da) = a.apply_command(cmd.clone());
        let (rb, db) = b.apply_command(cmd.clone());
        assert_eq!(ra, rb, "第 {step} 条指令的 CommandResult 应一致");
        assert_eq!(da, db, "第 {step} 条指令的脏地块应一致");
        assert_eq!(
            a.compute_state_hash(),
            b.compute_state_hash(),
            "第 {step} 条指令后状态哈希应一致"
        );
    }
    assert_eq!(a.state().treasury_cents, 5_000_000 - 4 * 10_000);
}

/// 验收第 6 条补充：回放流必须记录全部 SimCommand（tech §6.2），
/// 这样含被拒绝指令的真实操作序列才能原样回放并得到相同哈希。
#[test]
fn replay_stream_records_rejected_commands_too() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");
    let _ = engine.apply_command(road_cmd(3, 3));
    let _ = engine.apply_command(road_cmd(3, 3)); // 已占用，被跳过
    let _ = engine.apply_command(road_cmd(-1, 0)); // 越界，被跳过

    assert_eq!(
        engine.export_replay().len(),
        3,
        "tech §6.2：回放流按 Tick 记录全部 SimCommand，被拒绝的指令也要记录"
    );

    let replayed =
        SimEngine::replay_from_seed(test_seed(), CITY_ID, engine.export_replay()).expect("回放");
    assert_eq!(replayed.compute_state_hash(), engine.compute_state_hash());
}

/// 验收第 6 条：同一回放流重复回放两次，结果哈希一致。
#[test]
fn replaying_same_stream_twice_is_deterministic() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");
    for (x, y) in [(1, 1), (2, 1), (2, 2), (2, 3)] {
        let _ = engine.apply_command(road_cmd(x, y));
    }
    let stream = engine.export_replay().to_vec();

    let first = SimEngine::replay_from_seed(test_seed(), CITY_ID, &stream).expect("第一次回放");
    let second = SimEngine::replay_from_seed(test_seed(), CITY_ID, &stream).expect("第二次回放");
    assert_eq!(first.compute_state_hash(), engine.compute_state_hash());
    assert_eq!(first.compute_state_hash(), second.compute_state_hash());
}

/// 接口定论：展示版本号只由壳层注入，不进入 SimState 与状态哈希。
#[test]
fn display_version_is_not_part_of_sim_state_or_hash() {
    let engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("应能创建新城");
    let hash = engine.compute_state_hash();
    let _ = engine.full_snapshot("0.0.0.1");
    let _ = engine.full_snapshot("9.9.9.9");
    assert_eq!(engine.compute_state_hash(), hash);

    let encoded = serde_json::to_string(engine.state()).expect("序列化状态");
    assert!(!encoded.contains("display_version"));
    assert!(!encoded.contains("0.0.0.1"));
}
