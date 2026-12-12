//! 单格铺路的对外契约集成测试（0.0.0.1 P0-03）。
//!
//! 直接调用 `sim_core::SimEngine` 公共 API，与壳层/E2E 无关，覆盖 `docs/ipc-v0.0.0.1.md` §3.1
//! 与 `roadmap.md` 0.0.0.1 验收第 2 条的全部拒绝与扣款语义。

use sim_core::{SimEngine, SimState, INITIAL_TREASURY_CENTS, ROAD_BASIC_DEF_ID};
use sim_protocol::types::{
    BendDirection, CommandErrorCode, SimCommand, TileCoord, TileOccupancy, TileRejectReason,
};

const ROAD_COST_CENTS: i64 = 10_000;

fn fresh() -> SimEngine {
    SimEngine::new_with_seed([9u8; 32], "city-contract").expect("初始化引擎失败")
}

fn road_at(x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x, y },
        end: TileCoord { x, y },
        bend: BendDirection::HorizontalFirst,
    }
}

#[test]
fn road_cost_comes_from_embedded_catalog_not_code_constant() {
    let engine = fresh();
    let def = engine
        .game_data()
        .find_building(ROAD_BASIC_DEF_ID)
        .expect("必须有 road_basic");
    assert_eq!(def.cost_cents, ROAD_COST_CENTS);
    assert_eq!(def.monthly_upkeep_cents, 200, "维护 2 元/格 = 200 分");
    assert!(def.conducts_power && def.conducts_water, "道路导电导水");
}

#[test]
fn place_road_deducts_treasury_and_fills_tile() {
    let mut engine = fresh();
    let (result, dirty) = engine.apply_command(road_at(10, 10));

    assert!(result.ok);
    assert_eq!(result.accepted_tiles, vec![10 * 64 + 10]);
    assert!(result.rejected_tiles.is_empty());
    assert_eq!(result.total_cost_cents, ROAD_COST_CENTS);
    assert_eq!(
        engine.state().treasury_cents,
        INITIAL_TREASURY_CENTS - ROAD_COST_CENTS
    );

    let tile = &engine.state().tiles[10 * 64 + 10];
    assert_eq!(tile.occupancy, TileOccupancy::Road);
    assert_eq!(tile.def_id.as_deref(), Some(ROAD_BASIC_DEF_ID));
    assert_eq!(tile.level, 1);
    assert!(tile.is_anchor);
    assert_eq!(tile.road_mask, 0, "孤立一格无邻接");

    assert_eq!(dirty.len(), 1);
    assert_eq!(dirty[0].index, 10 * 64 + 10);
}

#[test]
fn second_placement_links_4bit_masks() {
    let mut engine = fresh();
    let _ = engine.apply_command(road_at(10, 10));
    let (result, dirty) = engine.apply_command(road_at(11, 10)); // 东侧
    assert!(result.ok);

    let west = &engine.state().tiles[10 * 64 + 10];
    let east = &engine.state().tiles[10 * 64 + 11];
    assert_eq!(west.road_mask, sim_protocol::types::ROAD_MASK_E);
    assert_eq!(east.road_mask, sim_protocol::types::ROAD_MASK_W);
    assert_eq!(dirty.len(), 2, "两格的掩码都脏");
    assert_eq!(
        engine.state().treasury_cents,
        INITIAL_TREASURY_CENTS - 2 * ROAD_COST_CENTS
    );
}

#[test]
fn out_of_bounds_is_tile_rejection_not_error() {
    for (x, y) in [(-1, 0), (0, -1), (64, 0), (0, 64)] {
        let mut engine = fresh();
        let (result, dirty) = engine.apply_command(road_at(x, y));
        assert!(result.ok, "越界属于单格跳过，指令级 ok");
        assert!(result.accepted_tiles.is_empty());
        assert!(dirty.is_empty());
        assert_eq!(result.total_cost_cents, 0);
        assert_eq!(result.rejected_tiles.len(), 1);
        assert_eq!(
            result.rejected_tiles[0].reason,
            TileRejectReason::OutOfBounds
        );
        assert_eq!(result.rejected_tiles[0].index, None, "越界无下标");
        assert_eq!(engine.state().treasury_cents, INITIAL_TREASURY_CENTS);
    }
}

#[test]
fn occupied_tile_is_skipped_without_charge() {
    let mut engine = fresh();
    let _ = engine.apply_command(road_at(5, 5));
    let treasury_after = engine.state().treasury_cents;

    let (result, dirty) = engine.apply_command(road_at(5, 5));
    assert!(result.ok);
    assert!(result.accepted_tiles.is_empty());
    assert!(dirty.is_empty());
    assert_eq!(result.rejected_tiles[0].reason, TileRejectReason::Occupied);
    assert_eq!(result.rejected_tiles[0].index, Some(5 * 64 + 5));
    assert_eq!(engine.state().treasury_cents, treasury_after);
}

#[test]
fn non_plain_terrain_is_invalid_terrain() {
    let mut engine = fresh();
    // 直接修改地块地形模拟水体/山地，验证内核读取 State 而不是自行判定
    let mut state = engine.state().clone();
    state.tiles[(3 * 64 + 3) as usize].terrain = sim_protocol::types::TerrainKind::Water;
    state.tiles[(4 * 64 + 4) as usize].terrain = sim_protocol::types::TerrainKind::Mountain;
    engine = SimEngine::from_state(state).expect("恢复状态失败");

    for t in [
        sim_protocol::types::TerrainKind::Water,
        sim_protocol::types::TerrainKind::Mountain,
    ] {
        let _ = t;
    }
    let (water, _) = engine.apply_command(road_at(3, 3));
    assert_eq!(
        water.rejected_tiles[0].reason,
        TileRejectReason::InvalidTerrain
    );
    let (mountain, _) = engine.apply_command(road_at(4, 4));
    assert_eq!(
        mountain.rejected_tiles[0].reason,
        TileRejectReason::InvalidTerrain
    );
    // 邻近空地照常可建
    assert!(engine.apply_command(road_at(3, 4)).0.ok);
}

#[test]
fn insufficient_funds_rejects_whole_command_with_zero_change() {
    let mut engine = fresh();
    let mut state = engine.state().clone();
    state.treasury_cents = ROAD_COST_CENTS - 1; // 差 1 分
    engine = SimEngine::from_state(state).unwrap();
    let hash_before_treasury = engine.state().treasury_cents;
    let _ = hash_before_treasury;
    let hash_before_cmd = engine.state().command_seq + 1;
    let _ = hash_before_cmd;

    let (result, dirty) = engine.apply_command(road_at(1, 1));
    assert!(!result.ok);
    assert_eq!(
        result.error,
        Some(CommandErrorCode::InsufficientFunds {
            needed_cents: ROAD_COST_CENTS,
            available_cents: ROAD_COST_CENTS - 1,
        })
    );
    assert!(result.accepted_tiles.is_empty());
    assert!(dirty.is_empty());
    assert_eq!(result.total_cost_cents, 0);
    assert_eq!(engine.state().treasury_cents, ROAD_COST_CENTS - 1);
    assert_eq!(engine.state().tiles[64 + 1].occupancy, TileOccupancy::Empty);
    assert_eq!(
        engine.state().treasury_cents,
        hash_before_treasury,
        "指令级拒绝不改国库"
    );
    assert_eq!(
        engine.state().command_seq,
        hash_before_cmd,
        "指令流水仍 +1（用于回放对齐），但地块与国库零改动"
    );
}

#[test]
fn bankrupt_treasury_rejects_paid_construction() {
    let mut engine = fresh();
    let mut state = engine.state().clone();
    state.treasury_cents = 0;
    engine = SimEngine::from_state(state).unwrap();

    let (zero, _) = engine.apply_command(road_at(2, 2));
    assert!(!zero.ok);
    assert_eq!(zero.error, Some(CommandErrorCode::Bankrupt));
    assert!(engine.apply_command(road_at(2, 2)).1.is_empty());

    let mut negative = engine.state().clone();
    negative.treasury_cents = -500;
    let mut engine2 = SimEngine::from_state(negative).unwrap();
    let (neg, dirty) = engine2.apply_command(road_at(2, 2));
    assert!(!neg.ok);
    assert_eq!(neg.error, Some(CommandErrorCode::Bankrupt));
    assert!(dirty.is_empty());
    assert_eq!(engine2.state().treasury_cents, -500);
}

#[test]
fn exact_treasury_boundary_succeeds() {
    let mut engine = fresh();
    let mut state = engine.state().clone();
    state.treasury_cents = ROAD_COST_CENTS; // 恰好够
    engine = SimEngine::from_state(state).unwrap();
    let (result, _) = engine.apply_command(road_at(2, 2));
    assert!(result.ok);
    assert_eq!(engine.state().treasury_cents, 0);
}

#[test]
fn drag_road_path_is_rejected_by_version_gate() {
    let mut engine = fresh();
    let (result, dirty) = engine.apply_command(SimCommand::PlaceRoadPath {
        start: TileCoord { x: 1, y: 1 },
        end: TileCoord { x: 3, y: 1 },
        bend: BendDirection::HorizontalFirst,
    });
    assert!(!result.ok);
    assert_eq!(
        result.error,
        Some(CommandErrorCode::UnsupportedInVersion {
            feature: "drag_road_path".to_string()
        })
    );
    assert!(dirty.is_empty());
    assert_eq!(engine.state().treasury_cents, INITIAL_TREASURY_CENTS);
}

#[test]
fn unopened_commands_are_unsupported_in_version() {
    let mut engine = fresh();
    let cases = vec![
        (
            SimCommand::PlacePowerLinePath {
                start: TileCoord { x: 0, y: 0 },
                end: TileCoord { x: 0, y: 0 },
                bend: BendDirection::HorizontalFirst,
            },
            "place_power_line_path",
        ),
        (
            SimCommand::PlaceZoneRect {
                zone: sim_protocol::types::ZoneKind::Residential,
                start: TileCoord { x: 0, y: 0 },
                end: TileCoord { x: 0, y: 0 },
            },
            "place_zone_rect",
        ),
        (
            SimCommand::BulldozeRect {
                start: TileCoord { x: 0, y: 0 },
                end: TileCoord { x: 0, y: 0 },
            },
            "bulldoze_rect",
        ),
        (
            SimCommand::PlaceBuilding {
                def_id: "road_basic".to_string(),
                anchor: TileCoord { x: 0, y: 0 },
                rotation: 0,
            },
            "place_building",
        ),
        (
            SimCommand::SetTaxRates {
                r: Some(10),
                c: None,
                i: None,
            },
            "set_tax_rates",
        ),
        (
            SimCommand::SetBudget {
                power: Some(80),
                water: None,
            },
            "set_budget",
        ),
        (SimCommand::AcceptEmergencyAid, "accept_emergency_aid"),
    ];
    for (cmd, feature) in cases {
        let (result, dirty) = engine.apply_command(cmd);
        assert!(!result.ok, "{feature} 应拒绝");
        assert_eq!(
            result.error,
            Some(CommandErrorCode::UnsupportedInVersion {
                feature: feature.to_string()
            }),
            "{feature}"
        );
        assert!(dirty.is_empty());
    }
    assert_eq!(engine.state().treasury_cents, INITIAL_TREASURY_CENTS);
}

#[test]
fn command_seq_and_state_seq_advance_only_on_success() {
    let mut engine = fresh();
    let seq0 = engine.state_seq();
    let cmd0 = engine.state().command_seq;
    let _ = engine.apply_command(road_at(1, 1));
    assert!(engine.state_seq() > seq0, "成功铺路推 state_seq");
    assert_eq!(engine.state().command_seq, cmd0 + 1);
    assert_eq!(engine.export_replay().len(), 1);

    // 越界单格跳过：ok=true，但不改状态、不推 state_seq
    let seq1 = engine.state_seq();
    let _ = engine.apply_command(road_at(-5, -5));
    assert_eq!(engine.state_seq(), seq1, "单格跳过不推 state_seq");
    assert_eq!(engine.state().command_seq, cmd0 + 2, "指令流水照常 +1");
}

#[test]
fn restored_state_self_consistent() {
    let mut engine = fresh();
    let _ = engine.apply_command(road_at(30, 30));
    let mut saved: SimState = engine.state().clone();
    // 手写不合法地块数能被 from_state 拒绝
    saved.tiles.truncate(100);
    assert!(SimEngine::from_state(saved).is_err());
}
