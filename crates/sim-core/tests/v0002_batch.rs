//! v0.0.0.2 批量铺路与推土机拆除（P0-04 / P0-05 / P0-12 内核部分）。
//!
//! 对应 `.worktrees/pm-0002/docs/iterations/v0.0.0.2.md` §2.3 第 1–5 条与
//! `docs/ipc-v0.0.0.2.md` §1/§2。测试工程师的 `v0002_acceptance.rs` 另有独立用例，
//! 本文件是后端自持的回归用例，不依赖测试分支。

use sim_core::{coord_to_index, SimEngine, INITIAL_TREASURY_CENTS};
use sim_protocol::types::{
    BendDirection, CommandErrorCode, SimCommand, TileCoord, TileOccupancy, TileRejectReason,
    ROAD_MASK_E, ROAD_MASK_N, ROAD_MASK_S, ROAD_MASK_W,
};

const CITY_ID: &str = "city-v0002-backend";
const ROAD_COST_CENTS: i64 = 10_000;

fn new_city() -> SimEngine {
    SimEngine::new_with_seed([0x62; 32], CITY_ID).expect("新城")
}

fn road(x0: i32, y0: i32, x1: i32, y1: i32, bend: BendDirection) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
        bend,
    }
}

fn single(x: i32, y: i32) -> SimCommand {
    road(x, y, x, y, BendDirection::HorizontalFirst)
}

fn bulldoze(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::BulldozeRect {
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
    }
}

fn mask(engine: &SimEngine, x: i32, y: i32) -> u8 {
    let index = coord_to_index(TileCoord { x, y }).expect("坐标在地图内");
    engine.state().tiles[index as usize].road_mask
}

fn occupancy(engine: &SimEngine, x: i32, y: i32) -> TileOccupancy {
    let index = coord_to_index(TileCoord { x, y }).expect("坐标在地图内");
    engine.state().tiles[index as usize].occupancy
}

fn with_treasury(mut engine: SimEngine, cents: i64) -> SimEngine {
    let mut state = engine.state().clone();
    state.treasury_cents = cents;
    engine = SimEngine::from_state(state).expect("从状态恢复");
    engine
}

#[test]
fn drag_l_path_charges_once_masks_and_replay_has_one_entry() {
    let mut engine = new_city();
    let (result, dirty) =
        engine.apply_command(road(10, 10, 20, 19, BendDirection::HorizontalFirst));

    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 20);
    assert!(result.rejected_tiles.is_empty());
    assert_eq!(result.total_cost_cents, 20 * ROAD_COST_CENTS);
    assert_eq!(engine.state().treasury_cents, 4_800_000);

    let mut canonical = result.accepted_tiles.clone();
    canonical.sort_unstable();
    assert_eq!(result.accepted_tiles, canonical, "accepted_tiles 行主序");

    assert_eq!(mask(&engine, 10, 10), ROAD_MASK_E);
    for x in 11..=19 {
        assert_eq!(mask(&engine, x, 10), ROAD_MASK_W | ROAD_MASK_E);
    }
    assert_eq!(mask(&engine, 20, 10), ROAD_MASK_W | ROAD_MASK_S, "拐角 12");
    for y in 11..=18 {
        assert_eq!(mask(&engine, 20, y), ROAD_MASK_N | ROAD_MASK_S);
    }
    assert_eq!(mask(&engine, 20, 19), ROAD_MASK_N);

    assert_eq!(engine.export_replay().len(), 1, "一次拖拽只记 1 条");
    assert!(!dirty.is_empty());
}

#[test]
fn drag_direction_and_bend_are_canonical_and_hash_identical() {
    let mut forward = new_city();
    let (a, _) = forward.apply_command(road(10, 10, 20, 19, BendDirection::HorizontalFirst));

    let mut backward = new_city();
    let (b, _) = backward.apply_command(road(20, 19, 10, 10, BendDirection::VerticalFirst));

    assert!(a.ok && b.ok);
    assert_eq!(a.accepted_tiles, b.accepted_tiles);
    assert_eq!(a.total_cost_cents, b.total_cost_cents);
    assert_eq!(forward.compute_state_hash(), backward.compute_state_hash());
    for y in 0..64 {
        for x in 0..64 {
            assert_eq!(mask(&forward, x, y), mask(&backward, x, y));
        }
    }
}

#[test]
fn drag_skips_occupied_tile_and_builds_crossroad_in_dirty() {
    let mut engine = new_city();
    for y in 5..=15 {
        assert!(engine.apply_command(single(15, y)).0.ok);
    }
    let (result, dirty) =
        engine.apply_command(road(10, 10, 20, 10, BendDirection::HorizontalFirst));

    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 10);
    assert_eq!(result.total_cost_cents, 10 * ROAD_COST_CENTS);
    let conflict = coord_to_index(TileCoord { x: 15, y: 10 }).unwrap();
    assert_eq!(result.rejected_tiles.len(), 1);
    assert_eq!(result.rejected_tiles[0].index, Some(conflict));
    assert_eq!(result.rejected_tiles[0].reason, TileRejectReason::Occupied);
    assert_eq!(mask(&engine, 15, 10), 15, "十字路口");
    assert!(
        dirty.iter().any(|t| t.index == conflict),
        "十字路口进脏地块"
    );
}

#[test]
fn bulldoze_rect_over_4096_cells_is_rejected_atomically() {
    let mut engine = new_city();
    let (result, dirty) = engine.apply_command(bulldoze(-1, -1, 64, 64));
    assert!(!result.ok);
    match result.error {
        Some(CommandErrorCode::TooManyTiles { count, max }) => {
            assert!(count > 4096, "count={count}");
            assert_eq!(max, 4096);
        }
        other => panic!("应返回 TooManyTiles，实际 {other:?}"),
    }
    assert_eq!(result.total_cost_cents, 0);
    assert!(dirty.is_empty());
    assert_eq!(engine.state().treasury_cents, INITIAL_TREASURY_CENTS);
}

#[test]
fn insufficient_funds_and_bankrupt_leave_state_untouched() {
    let mut short = with_treasury(new_city(), 150_000);
    let (result, dirty) = short.apply_command(road(10, 10, 20, 19, BendDirection::HorizontalFirst));
    assert!(!result.ok);
    assert_eq!(
        result.error,
        Some(CommandErrorCode::InsufficientFunds {
            needed_cents: 200_000,
            available_cents: 150_000,
        })
    );
    assert!(dirty.is_empty());
    assert_eq!(short.state().treasury_cents, 150_000);
    assert_eq!(occupancy(&short, 10, 10), TileOccupancy::Empty);
    assert_eq!(short.export_replay().len(), 1, "拒绝指令也入回放流");

    let mut broke = with_treasury(new_city(), 0);
    let (zero, dirty) = broke.apply_command(single(10, 10));
    assert!(!zero.ok);
    assert_eq!(zero.error, Some(CommandErrorCode::Bankrupt));
    assert!(dirty.is_empty());
    assert_eq!(broke.state().treasury_cents, 0);
    assert_eq!(occupancy(&broke, 10, 10), TileOccupancy::Empty);
}

#[test]
fn bulldoze_refunds_thirty_percent_and_negative_cost() {
    let mut engine = new_city();
    for x in 10..=19 {
        assert!(engine.apply_command(single(x, 10)).0.ok);
    }
    let (result, dirty) = engine.apply_command(bulldoze(10, 10, 19, 10));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 10);
    assert_eq!(result.total_cost_cents, -30_000);
    assert_eq!(engine.state().treasury_cents, 4_930_000);
    assert!(dirty.iter().all(|t| t.occupancy == TileOccupancy::Empty));
    for x in 10..=19 {
        assert_eq!(occupancy(&engine, x, 10), TileOccupancy::Empty);
    }
}

#[test]
fn bulldoze_four_cells_refunds_120_yuan_and_corner_order_is_irrelevant() {
    let mut engine = new_city();
    for x in 10..=13 {
        assert!(engine.apply_command(single(x, 10)).0.ok);
    }
    let (result, _) = engine.apply_command(bulldoze(10, 10, 13, 10));
    assert_eq!(result.accepted_tiles.len(), 4);
    assert_eq!(result.total_cost_cents, -12_000);
    assert_eq!(
        engine.state().treasury_cents,
        4_972_000,
        "4,960,000 + 12,000"
    );

    let mut reversed = new_city();
    for x in 10..=12 {
        assert!(reversed.apply_command(single(x, 10)).0.ok);
    }
    let before = reversed.state().treasury_cents;
    let (r, _) = reversed.apply_command(bulldoze(12, 10, 10, 10));
    assert_eq!(r.accepted_tiles.len(), 3);
    assert_eq!(r.total_cost_cents, -9_000);
    assert_eq!(
        reversed.state().treasury_cents,
        before + 9_000,
        "两角顺序不影响返还"
    );
}

#[test]
fn bulldoze_updates_remaining_masks_and_works_at_zero_treasury() {
    let mut engine = new_city();
    for x in 10..=21 {
        assert!(engine.apply_command(single(x, 10)).0.ok);
    }
    assert_eq!(mask(&engine, 10, 10), ROAD_MASK_E);
    assert_eq!(mask(&engine, 21, 10), ROAD_MASK_W);

    let (result, _) = engine.apply_command(bulldoze(11, 10, 20, 10));
    assert_eq!(result.accepted_tiles.len(), 10);
    assert_eq!(mask(&engine, 10, 10), 0);
    assert_eq!(mask(&engine, 21, 10), 0);

    let mut broke = with_treasury(engine, 0);
    let (penniless, _) = broke.apply_command(bulldoze(10, 10, 10, 10));
    assert!(penniless.ok);
    assert_eq!(penniless.total_cost_cents, -3_000, "拆 1 格返还 ¥30");
    assert_eq!(broke.state().treasury_cents, 3_000);
}

#[test]
fn drag_and_bulldoze_stream_is_deterministic_and_replayable() {
    let commands = [
        road(10, 10, 20, 19, BendDirection::HorizontalFirst),
        road(30, 30, 34, 30, BendDirection::HorizontalFirst),
        bulldoze(30, 30, 34, 30),
    ];
    let mut a = new_city();
    let mut b = new_city();
    for (step, cmd) in commands.iter().enumerate() {
        let (ra, da) = a.apply_command(cmd.clone());
        let (rb, db) = b.apply_command(cmd.clone());
        assert_eq!(ra, rb, "第 {step} 条结果");
        assert_eq!(da, db, "第 {step} 条脏地块");
        assert_eq!(
            a.compute_state_hash(),
            b.compute_state_hash(),
            "第 {step} 条哈希"
        );
    }
    let stream = a.export_replay().to_vec();
    assert_eq!(stream.len(), commands.len());
    let r1 = SimEngine::replay_from_seed([0x62; 32], CITY_ID, &stream).expect("回放 1");
    let r2 = SimEngine::replay_from_seed([0x62; 32], CITY_ID, &stream).expect("回放 2");
    assert_eq!(r1.compute_state_hash(), a.compute_state_hash());
    assert_eq!(r1.compute_state_hash(), r2.compute_state_hash());
}
