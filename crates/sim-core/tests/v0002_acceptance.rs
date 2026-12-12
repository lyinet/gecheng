//! 格城 v0.0.0.2 验收用例（测试工程师，内核层）。
//!
//! 对应产品验收单 v0.0.0.2 §2.3 第 1–5 条的内核部分：
//! - P0-04 拖拽铺路：一次扣款、4-bit 掩码、方向无关、冲突格跳过、4,096 格上限、资金不足/破产；
//! - P0-05 推土机：按实付造价返还 30%、掩码更新、国库 ¥0 仍可拆；
//! - P0-12 的 2×2 轻确认属前端，内核只验返还与拆除；
//! - 回放流覆盖拖拽与拆除，同种子同指令逐指令哈希一致。
//!
//! 产品验收单：`.worktrees/pm-0002/docs/iterations/v0.0.0.2.md` §2.3；
//! 接口确认：`docs/ipc-v0.0.0.2.md`（PlaceRoadPath 放开拖拽、BulldozeRect 负费用、错误码不变）。

use sim_core::{coord_to_index, SimEngine, INITIAL_TREASURY_CENTS};
use sim_protocol::types::{
    BendDirection, CommandErrorCode, SimCommand, TileCoord, TileOccupancy, TileRejectReason,
    ROAD_MASK_E, ROAD_MASK_N, ROAD_MASK_S, ROAD_MASK_W,
};

const CITY_ID: &str = "city-v0002-acceptance";
const ROAD_COST_CENTS: i64 = 10_000;

fn test_seed() -> [u8; 32] {
    [0x62; 32]
}

fn road_drag(x0: i32, y0: i32, x1: i32, y1: i32, bend: BendDirection) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
        bend,
    }
}

fn place_single(engine: &mut SimEngine, x: i32, y: i32) {
    let (result, _) = engine.apply_command(road_drag(x, y, x, y, BendDirection::HorizontalFirst));
    assert!(result.ok, "单格铺路 ({x},{y}) 应成功");
    assert_eq!(result.accepted_tiles.len(), 1);
}

fn bulldoze(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::BulldozeRect {
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
    }
}

fn mask_of(engine: &SimEngine, x: i32, y: i32) -> u8 {
    let index = coord_to_index(TileCoord { x, y }).expect("坐标应在地图内");
    engine.state().tiles[index as usize].road_mask
}

fn occupancy_of(engine: &SimEngine, x: i32, y: i32) -> TileOccupancy {
    let index = coord_to_index(TileCoord { x, y }).expect("坐标应在地图内");
    engine.state().tiles[index as usize].occupancy
}

fn with_treasury(engine: &SimEngine, cents: i64) -> SimEngine {
    let mut state = engine.state().clone();
    state.treasury_cents = cents;
    SimEngine::from_state(state).expect("应能从状态恢复引擎")
}

/// 验收 1：从 (10,10) 拖到 (20,19)，先横后竖 20 格，一次扣 ¥2,000，掩码 2 / 10 / 12 / 5 / 1。
#[test]
fn drag_l_path_charges_once_and_masks_match_acceptance() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    let (result, dirty) =
        engine.apply_command(road_drag(10, 10, 20, 19, BendDirection::HorizontalFirst));

    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 20);
    assert!(result.rejected_tiles.is_empty());
    assert_eq!(result.total_cost_cents, 20 * ROAD_COST_CENTS);
    assert_eq!(engine.state().treasury_cents, 4_800_000);

    let mut canonical = result.accepted_tiles.clone();
    canonical.sort_unstable();
    assert_eq!(
        result.accepted_tiles, canonical,
        "accepted_tiles 按下标行主序"
    );

    assert_eq!(mask_of(&engine, 10, 10), ROAD_MASK_E, "起点只有东邻");
    for x in 11..=19 {
        assert_eq!(
            mask_of(&engine, x, 10),
            ROAD_MASK_W | ROAD_MASK_E,
            "横段 ({x},10) 应为 10"
        );
    }
    assert_eq!(
        mask_of(&engine, 20, 10),
        ROAD_MASK_W | ROAD_MASK_S,
        "拐角应为 12"
    );
    for y in 11..=18 {
        assert_eq!(
            mask_of(&engine, 20, y),
            ROAD_MASK_N | ROAD_MASK_S,
            "竖段 (20,{y}) 应为 5"
        );
    }
    assert_eq!(mask_of(&engine, 20, 19), ROAD_MASK_N, "终点只有北邻");

    assert_eq!(
        engine.export_replay().len(),
        1,
        "一次拖拽只记 1 条 PlaceRoadPath（T6、D-T-05）"
    );
    assert!(!dirty.is_empty());
}

/// 验收 1：拖拽方向与折弯不同，覆盖同一组格，`accepted_tiles` 与状态哈希一致。
#[test]
fn drag_direction_and_bend_are_canonical_and_hash_identical() {
    let mut forward = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("引擎 A");
    let (a, _) = forward.apply_command(road_drag(10, 10, 20, 19, BendDirection::HorizontalFirst));

    let mut backward = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("引擎 B");
    let (b, _) = backward.apply_command(road_drag(20, 19, 10, 10, BendDirection::VerticalFirst));

    assert!(a.ok && b.ok);
    assert_eq!(a.accepted_tiles, b.accepted_tiles);
    assert_eq!(a.total_cost_cents, b.total_cost_cents);
    assert_eq!(
        forward.state().treasury_cents,
        backward.state().treasury_cents
    );
    assert_eq!(forward.compute_state_hash(), backward.compute_state_hash());

    for y in 0..64 {
        for x in 0..64 {
            assert_eq!(
                mask_of(&forward, x, y),
                mask_of(&backward, x, y),
                "掩码 ({x},{y}) 应一致"
            );
        }
    }
}

/// 验收 2：横穿已有竖路，冲突格跳过不收费，十字路口掩码变 15 并进脏地块。
#[test]
fn drag_skips_occupied_tile_and_builds_crossroad() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    for y in 5..=15 {
        place_single(&mut engine, 15, y);
    }
    assert_eq!(engine.state().treasury_cents, 4_890_000);

    let (result, dirty) =
        engine.apply_command(road_drag(10, 10, 20, 10, BendDirection::HorizontalFirst));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 10, "11 格中 1 格冲突");
    assert_eq!(result.total_cost_cents, 10 * ROAD_COST_CENTS);
    assert_eq!(engine.state().treasury_cents, 4_790_000);

    let conflict_index = coord_to_index(TileCoord { x: 15, y: 10 }).unwrap();
    assert_eq!(result.rejected_tiles.len(), 1);
    assert_eq!(result.rejected_tiles[0].index, Some(conflict_index));
    assert_eq!(result.rejected_tiles[0].reason, TileRejectReason::Occupied);

    assert_eq!(
        mask_of(&engine, 15, 10),
        ROAD_MASK_N | ROAD_MASK_E | ROAD_MASK_S | ROAD_MASK_W,
        "十字路口掩码应为 15"
    );
    assert!(
        dirty.iter().any(|tile| tile.index == conflict_index),
        "十字路口应随本次脏地块下发"
    );
}

/// 验收 2：展开后超过 4,096 格整条拒绝（TooManyTiles），什么都不改。
#[test]
fn bulldoze_rect_over_4096_cells_is_rejected_atomically() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    let (result, dirty) = engine.apply_command(bulldoze(-1, -1, 64, 64));
    assert!(!result.ok);
    match result.error {
        Some(CommandErrorCode::TooManyTiles { count, max }) => {
            assert!(count > 4096, "count={count} 应超过 4096");
            assert_eq!(max, 4096);
        }
        other => panic!("应返回 TooManyTiles，实际 {other:?}"),
    }
    assert_eq!(result.total_cost_cents, 0);
    assert!(dirty.is_empty());
    assert_eq!(engine.state().treasury_cents, INITIAL_TREASURY_CENTS);
}

/// 验收 3：国库 ¥1,500 拖 20 格（¥2,000），整条拒绝、零改动、带差额。
#[test]
fn insufficient_funds_rejects_whole_path_without_changes() {
    let engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    let mut short = with_treasury(&engine, 150_000);

    let (result, dirty) =
        short.apply_command(road_drag(10, 10, 20, 19, BendDirection::HorizontalFirst));
    assert!(!result.ok);
    assert_eq!(
        result.error,
        Some(CommandErrorCode::InsufficientFunds {
            needed_cents: 200_000,
            available_cents: 150_000,
        })
    );
    assert_eq!(result.total_cost_cents, 0);
    assert!(dirty.is_empty());
    assert_eq!(short.state().treasury_cents, 150_000);
    assert_eq!(occupancy_of(&short, 10, 10), TileOccupancy::Empty);
    assert_eq!(
        short.export_replay().len(),
        1,
        "被拒绝的指令也要进回放流（tech §6.2）"
    );
}

/// 验收 3：国库正好 ¥0 返回 Bankrupt（不带金额），内核不改。
#[test]
fn zero_treasury_returns_bankrupt_without_amount() {
    let engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    let mut broke = with_treasury(&engine, 0);

    let (result, dirty) =
        broke.apply_command(road_drag(10, 10, 10, 10, BendDirection::HorizontalFirst));
    assert!(!result.ok);
    assert_eq!(result.error, Some(CommandErrorCode::Bankrupt));
    assert_eq!(result.total_cost_cents, 0);
    assert!(dirty.is_empty());
    assert_eq!(broke.state().treasury_cents, 0);
    assert_eq!(occupancy_of(&broke, 10, 10), TileOccupancy::Empty);
}

/// 验收 4：拆 10 格返还 ¥300（30%），负数 `total_cost_cents`。
#[test]
fn bulldoze_ten_cells_refunds_thirty_percent() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    for x in 10..=19 {
        place_single(&mut engine, x, 10);
    }
    assert_eq!(engine.state().treasury_cents, 4_900_000);

    let (result, dirty) = engine.apply_command(bulldoze(10, 10, 19, 10));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 10);
    assert_eq!(result.total_cost_cents, -30_000, "返还 ¥300 记为负数");
    assert_eq!(engine.state().treasury_cents, 4_930_000);
    assert!(dirty
        .iter()
        .all(|tile| tile.occupancy == TileOccupancy::Empty));
    for x in 10..=19 {
        assert_eq!(occupancy_of(&engine, x, 10), TileOccupancy::Empty);
    }
}

/// 验收 5：拆 4 格返还 ¥120（4 × ¥100 × 30%）。
#[test]
fn bulldoze_four_cells_refunds_120_yuan() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    for x in 10..=13 {
        place_single(&mut engine, x, 10);
    }
    let (result, _) = engine.apply_command(bulldoze(10, 10, 13, 10));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 4);
    assert_eq!(result.total_cost_cents, -12_000);
    assert_eq!(engine.state().treasury_cents, 4_972_000);
}

/// 验收 5 补充：矩形两角顺序不约定，内核归一化。
#[test]
fn bulldoze_normalizes_corner_order() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    for x in 10..=12 {
        place_single(&mut engine, x, 10);
    }
    let (result, _) = engine.apply_command(bulldoze(12, 10, 10, 10));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 3);
    assert_eq!(result.total_cost_cents, -9_000);
    assert_eq!(engine.state().treasury_cents, 4_979_000);
}

/// 验收 4：拆掉中间一段后，剩下两端掩码一起归零。
#[test]
fn bulldoze_updates_remaining_road_masks() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    for x in 10..=21 {
        place_single(&mut engine, x, 10);
    }
    assert_eq!(mask_of(&engine, 10, 10), ROAD_MASK_E);
    assert_eq!(mask_of(&engine, 21, 10), ROAD_MASK_W);

    let (result, _) = engine.apply_command(bulldoze(11, 10, 20, 10));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 10);
    assert_eq!(mask_of(&engine, 10, 10), 0);
    assert_eq!(mask_of(&engine, 21, 10), 0);
}

/// 验收 4：国库 ¥0 时照常可拆并拿到返还（sim-rules §7.5）。
#[test]
fn bulldoze_works_at_zero_treasury() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    for x in 10..=13 {
        place_single(&mut engine, x, 10);
    }
    let mut broke = with_treasury(&engine, 0);

    let (result, _) = broke.apply_command(bulldoze(10, 10, 13, 10));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 4);
    assert_eq!(result.total_cost_cents, -12_000);
    assert_eq!(broke.state().treasury_cents, 12_000);
}

/// 验收 1 回归：单格铺路仍按 0.0.0.1 口径工作。
#[test]
fn single_cell_road_still_works() {
    let mut engine = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("新城");
    let (result, _) =
        engine.apply_command(road_drag(10, 10, 10, 10, BendDirection::HorizontalFirst));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 1);
    assert_eq!(result.total_cost_cents, ROAD_COST_CENTS);
    assert_eq!(engine.state().treasury_cents, 4_990_000);
    assert_eq!(mask_of(&engine, 10, 10), 0);
}

/// 验收 6：拖拽 + 拆除同一指令流，两个引擎逐指令哈希一致；回放两次一致。
#[test]
fn drag_and_bulldoze_are_deterministic_and_replayable() {
    let commands = [
        road_drag(10, 10, 20, 19, BendDirection::HorizontalFirst),
        road_drag(30, 30, 34, 30, BendDirection::HorizontalFirst),
        bulldoze(30, 30, 34, 30),
    ];

    let mut a = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("引擎 A");
    let mut b = SimEngine::new_with_seed(test_seed(), CITY_ID).expect("引擎 B");
    for (step, cmd) in commands.iter().enumerate() {
        let (ra, da) = a.apply_command(cmd.clone());
        let (rb, db) = b.apply_command(cmd.clone());
        assert_eq!(ra, rb, "第 {step} 条结果应一致");
        assert_eq!(da, db, "第 {step} 条脏地块应一致");
        assert_eq!(
            a.compute_state_hash(),
            b.compute_state_hash(),
            "第 {step} 条后哈希应一致"
        );
    }

    let stream = a.export_replay().to_vec();
    assert_eq!(stream.len(), commands.len(), "全部指令都进回放流");
    let r1 = SimEngine::replay_from_seed(test_seed(), CITY_ID, &stream).expect("回放 1");
    let r2 = SimEngine::replay_from_seed(test_seed(), CITY_ID, &stream).expect("回放 2");
    assert_eq!(r1.compute_state_hash(), a.compute_state_hash());
    assert_eq!(r1.compute_state_hash(), r2.compute_state_hash());
}
