//! 格城 v0.0.0.3 验收用例（测试工程师，内核层）。
//!
//! 本文件在 v0.0.1.0 关闭 E1 后按新名额口径重写期望值（空城住宅需求 40 →
//! 每日名额 2 格；原 E1 下为 3 格）。商业/工业已放开，原「不支持」用例移交
//! `v0010_acceptance.rs` 的三区划用例。
//!
//! 对应验收单 §2.3 第 1–4、6 条的内核部分：
//! - 住宅区划 15 日成长、每日开工名额 2（E1 已关闭，空城 D_R = 40）、低地价住宅保持原级、断邻清零；
//! - 不连道路/只有斜角道路不开工；
//! - 日历（tick 400 = 第 1 年 2 月 11 日、tick 3600 = 第 2 年 1 月 1 日）；
//! - 区划批量扣款、冲突格、资金边界、商业/工业已放开、4,096 上限；
//! - 推土机拆区划：人口回落、计数器清零、不退费、不再长回来；
//! - 成长过程的回放一致性与内存往返。
//!
//! 产品验收单：`.worktrees/pm-0003/docs/iterations/v0.0.0.3.md` §2.3；
//! 接口确认：`.worktrees/arch-0003/docs/ipc-v0.0.0.3.md`、`docs/ipc-v0.0.1.0.md` §2.2。

mod common;

use common::{coal_plant, water_tower};
use sim_core::SimEngine;
use sim_protocol::types::{
    BendDirection, CommandErrorCode, CommandResult, SimCommand, SimSpeed, TileCoord, TileOccupancy,
    TileRejectReason, TileSnapshot, ZoneKind, TILE_FLAG_CONSTRUCTING,
};

const SEED: [u8; 32] = [0x73; 32];
const CITY: &str = "city-v0003-acceptance";
const ZONE_COST: i64 = 5_000;

fn engine() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).expect("新城")
}

fn road(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
        bend: BendDirection::HorizontalFirst,
    }
}

fn zone(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone: ZoneKind::Residential,
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
    }
}

/// 按类型在 (10,10) 放一格区划（后端合入的商业/工业放开用例仍用此辅助；测试版已内联其余调用）。
fn zone_kind(kind: ZoneKind) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone: kind,
        start: TileCoord { x: 10, y: 10 },
        end: TileCoord { x: 10, y: 10 },
    }
}

fn bulldoze(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::BulldozeRect {
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
    }
}

fn apply(engine: &mut SimEngine, cmd: SimCommand) -> CommandResult {
    engine.apply_command(cmd).0
}

fn advance_days(engine: &mut SimEngine, days: u64) {
    engine.step_ticks(days * 10);
}

fn tile_at(engine: &SimEngine, x: i32, y: i32) -> &TileSnapshot {
    let index = (y as usize) * 64 + x as usize;
    &engine.state().tiles[index]
}

fn constructing(engine: &SimEngine, x: i32, y: i32) -> bool {
    tile_at(engine, x, y).flags & TILE_FLAG_CONSTRUCTING != 0
}

fn count_constructing(engine: &SimEngine) -> usize {
    engine
        .state()
        .tiles
        .iter()
        .filter(|t| t.flags & TILE_FLAG_CONSTRUCTING != 0)
        .count()
}

fn count_def(engine: &SimEngine, def_id: &str) -> usize {
    engine
        .state()
        .tiles
        .iter()
        .filter(|t| t.def_id.as_deref() == Some(def_id))
        .count()
}

fn with_treasury(engine: &SimEngine, cents: i64) -> SimEngine {
    let mut state = engine.state().clone();
    state.treasury_cents = cents;
    SimEngine::from_state(state).expect("恢复状态")
}

fn setup_single_zone() -> SimEngine {
    let mut engine = engine();
    assert!(apply(&mut engine, coal_plant(10, 8)).ok);
    let road_result = apply(&mut engine, road(10, 10, 10, 10));
    assert!(road_result.ok);
    assert!(apply(&mut engine, water_tower(9, 10)).ok);
    let zone_result = apply(&mut engine, zone(10, 11, 10, 11));
    assert!(zone_result.ok);
    assert_eq!(zone_result.total_cost_cents, ZONE_COST);
    engine
}

/// 验收 3：切倍速只改速度并出帧，不写回放流（tech §5.3）。
#[test]
fn set_speed_does_not_write_replay_stream() {
    let mut engine = engine();
    let before = engine.export_replay().len();
    let frame = engine.set_speed(SimSpeed::X4);
    assert_eq!(frame.hud.speed, SimSpeed::X4);
    assert_eq!(engine.export_replay().len(), before);
    assert_eq!(engine.hud_snapshot().speed, SimSpeed::X4);
}

/// 验收 1：路边 1 格区划，第 5 次日结开工、第 14 次仍施工、第 15 次落成，下一 Tick 水电接通后入住。
#[test]
fn single_zone_grows_on_day_fifteen() {
    let mut engine = setup_single_zone();
    advance_days(&mut engine, 4);
    let tile = tile_at(&engine, 10, 11);
    assert_eq!(tile.zone, Some(ZoneKind::Residential));
    assert_eq!(tile.occupancy, TileOccupancy::Zone);
    assert!(!constructing(&engine, 10, 11), "第 4 日仍是空区划");
    assert_eq!(engine.hud_snapshot().population, 0);

    advance_days(&mut engine, 1);
    assert!(constructing(&engine, 10, 11), "第 5 日应开工");

    advance_days(&mut engine, 9);
    assert!(constructing(&engine, 10, 11), "第 14 日仍在施工");
    assert_eq!(engine.hud_snapshot().population, 0);

    advance_days(&mut engine, 1);
    let tile = tile_at(&engine, 10, 11);
    assert_eq!(tile.occupancy, TileOccupancy::Building);
    assert_eq!(tile.def_id.as_deref(), Some("res_lv1"));
    assert_eq!(tile.level, 1);
    assert_eq!(engine.hud_snapshot().population, 0, "落成后等待水电重算");
    engine.step_ticks(1);
    assert_eq!(engine.hud_snapshot().population, 10, "水电接通后入住 10 人");
    assert_eq!(
        engine.export_replay().len(),
        4,
        "电站、铺路、水塔与画区各 1 条"
    );
}

/// 验收 1：供给正常、地价不足的住宅，落成后再跑 60 日仍保持原级。
#[test]
fn completed_house_stays_lv1_on_low_value_land() {
    let mut engine = setup_single_zone();
    advance_days(&mut engine, 15);
    engine.step_ticks(1);
    assert_eq!(engine.hud_snapshot().population, 10);
    advance_days(&mut engine, 60);
    let tile = tile_at(&engine, 10, 11);
    assert_eq!(tile.level, 1);
    assert_eq!(tile.def_id.as_deref(), Some("res_lv1"));
    assert_eq!(engine.hud_snapshot().population, 10);
}

/// 验收 1：开工前拆掉相邻道路，连续天数清零，重新铺路后从 0 数起。
#[test]
fn interrupted_road_adjacency_resets_growth_counter() {
    let mut engine = setup_single_zone();
    advance_days(&mut engine, 3);
    let removed = apply(&mut engine, bulldoze(10, 10, 10, 10));
    assert!(removed.ok);
    advance_days(&mut engine, 1);
    let rebuilt = apply(&mut engine, road(10, 10, 10, 10));
    assert!(rebuilt.ok);

    advance_days(&mut engine, 4);
    assert!(
        !constructing(&engine, 10, 11),
        "重建道路后第 4 日还不该开工"
    );
    advance_days(&mut engine, 1);
    assert!(constructing(&engine, 10, 11), "第 5 日重新开工");
}

/// 验收 2：4 邻无路不开工；只有斜角有路也不算。
#[test]
fn zone_without_cardinal_road_never_starts() {
    let mut engine = engine();
    let result = apply(&mut engine, zone(30, 30, 30, 30));
    assert!(result.ok);
    advance_days(&mut engine, 30);
    assert_eq!(tile_at(&engine, 30, 30).occupancy, TileOccupancy::Zone);
    assert!(!constructing(&engine, 30, 30));
    assert_eq!(engine.hud_snapshot().population, 0);

    // (31,31) 只在斜角，不算 4 邻。
    let diagonal = apply(&mut engine, road(31, 31, 31, 31));
    assert!(diagonal.ok);
    advance_days(&mut engine, 30);
    assert!(!constructing(&engine, 30, 30));
    assert_eq!(engine.hud_snapshot().population, 0);
}

/// 验收 1（开工名额）：6×6 沿路区划，E1 关闭后第 5/6/7 日各开 2 格，
/// 第 15/16/17 日结后下一 Tick 人口 20/40/60。
#[test]
fn daily_start_quota_is_two_after_e1() {
    let mut engine = engine();
    assert!(apply(&mut engine, coal_plant(11, 8)).ok);
    assert!(apply(&mut engine, road(11, 10, 16, 10)).ok);
    assert!(apply(&mut engine, water_tower(17, 10)).ok);
    let placed = apply(&mut engine, zone(11, 11, 16, 16));
    assert!(placed.ok);
    assert_eq!(placed.accepted_tiles.len(), 36);

    advance_days(&mut engine, 5);
    assert_eq!(count_constructing(&engine), 2, "第 5 日开工 2 格");
    advance_days(&mut engine, 1);
    assert_eq!(count_constructing(&engine), 4, "第 6 日再开 2 格");
    advance_days(&mut engine, 1);
    assert_eq!(count_constructing(&engine), 6, "第 7 日开满沿路 6 格");

    advance_days(&mut engine, 7);
    assert_eq!(count_constructing(&engine), 6, "第 14 日仍在施工");
    assert_eq!(engine.hud_snapshot().population, 0);
    for (day, buildings) in [(15, 2), (16, 4), (17, 6)] {
        engine.step_ticks(day * 10 - engine.state().tick);
        assert_eq!(
            count_def(&engine, "res_lv1"),
            buildings,
            "第 {day} 日落成数"
        );
        engine.step_ticks(1);
        assert_eq!(engine.hud_snapshot().population, buildings as u32 * 10);
    }

    engine.step_ticks(300 - engine.state().tick);
    assert_eq!(count_def(&engine, "res_lv1"), 6);
    assert_eq!(engine.hud_snapshot().population, 60);
    for x in 11..=16 {
        for y in 12..=16 {
            let tile = tile_at(&engine, x, y);
            assert_eq!(tile.occupancy, TileOccupancy::Zone, "不邻路的 30 格不开工");
            assert!(!constructing(&engine, x, y));
        }
    }
}

/// 验收 3：日历 tick 400 = 第 1 年 2 月 11 日，tick 3600 = 第 2 年 1 月 1 日。
#[test]
fn calendar_maps_ticks_to_dates() {
    let mut engine = engine();
    engine.step_ticks(300);
    assert_eq!(
        (
            engine.state().year,
            engine.state().month,
            engine.state().day
        ),
        (1, 2, 1)
    );
    engine.step_ticks(100);
    assert_eq!(engine.state().tick, 400);
    assert_eq!(
        (
            engine.state().year,
            engine.state().month,
            engine.state().day
        ),
        (1, 2, 11)
    );
    engine.step_ticks(3200);
    assert_eq!(engine.state().tick, 3600);
    assert_eq!(
        (
            engine.state().year,
            engine.state().month,
            engine.state().day
        ),
        (2, 1, 1)
    );
}

/// 验收 3：暂停时不推进 Tick，铺路/画区/拆除照常执行，日期不变。
#[test]
fn paused_commands_do_not_advance_time() {
    let mut engine = engine();
    assert!(apply(&mut engine, road(10, 10, 10, 10)).ok);
    assert!(apply(&mut engine, zone(10, 11, 10, 11)).ok);
    assert!(apply(&mut engine, bulldoze(10, 11, 10, 11)).ok);
    assert_eq!(engine.state().tick, 0);
    assert_eq!(
        (
            engine.state().year,
            engine.state().month,
            engine.state().day
        ),
        (1, 1, 1)
    );
    assert_eq!(
        engine.hud_snapshot().speed,
        sim_protocol::types::SimSpeed::Paused
    );
}

/// 验收 4：6×6 区划一次扣 ¥1,800，36 格成为住宅区划，回放只多 1 条。
#[test]
fn zone_rect_charges_once_and_marks_all_tiles() {
    let mut engine = engine();
    let replay_before = engine.export_replay().len();
    let result = apply(&mut engine, zone(10, 10, 15, 15));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 36);
    assert_eq!(result.total_cost_cents, 36 * ZONE_COST);
    assert_eq!(engine.state().treasury_cents, 4_820_000);
    assert_eq!(engine.export_replay().len(), replay_before + 1);
    for x in 10..=15 {
        for y in 10..=15 {
            let tile = tile_at(&engine, x, y);
            assert_eq!(tile.occupancy, TileOccupancy::Zone);
            assert_eq!(tile.zone, Some(ZoneKind::Residential));
        }
    }
}

/// 验收 4：冲突格跳过不收费；区划与道路互相算占用。
#[test]
fn zone_skips_roads_and_road_skips_zones() {
    let mut engine = engine();
    assert!(apply(&mut engine, road(10, 10, 15, 10)).ok);
    let result = apply(&mut engine, zone(10, 10, 15, 15));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 30);
    assert_eq!(result.rejected_tiles.len(), 6);
    for tile in &result.rejected_tiles {
        assert_eq!(tile.reason, TileRejectReason::Occupied);
    }
    assert_eq!(result.total_cost_cents, 30 * ZONE_COST);
    assert_eq!(engine.state().treasury_cents, 4_790_000);

    // 反向：区划格上不能铺路。
    let before = engine.state().treasury_cents;
    let road_on_zone = apply(&mut engine, road(10, 11, 10, 11));
    assert!(road_on_zone.ok);
    assert!(road_on_zone.accepted_tiles.is_empty());
    assert_eq!(
        road_on_zone.rejected_tiles[0].reason,
        TileRejectReason::Occupied
    );
    assert_eq!(road_on_zone.total_cost_cents, 0);
    assert_eq!(engine.state().treasury_cents, before);
}

/// 验收 4：区划资金边界（¥1,500 不足、¥0 破产）。
#[test]
fn zone_funds_boundaries() {
    let base = engine();
    let mut short = with_treasury(&base, 150_000);
    let result = apply(&mut short, zone(10, 10, 15, 15));
    assert!(!result.ok);
    assert_eq!(
        result.error,
        Some(CommandErrorCode::InsufficientFunds {
            needed_cents: 180_000,
            available_cents: 150_000,
        })
    );
    assert_eq!(short.state().treasury_cents, 150_000);
    assert_eq!(tile_at(&short, 10, 10).occupancy, TileOccupancy::Empty);

    let mut broke = with_treasury(&base, 0);
    let result = apply(&mut broke, zone(10, 10, 10, 10));
    assert!(!result.ok);
    assert_eq!(result.error, Some(CommandErrorCode::Bankrupt));
    assert_eq!(broke.state().treasury_cents, 0);
}

/// 验收 4（v0.0.1.0 改口径）：商业/工业区划与住宅同价同规则，全部生效。
#[test]
fn commercial_and_industrial_zones_are_accepted() {
    let mut engine = engine();
    let commercial = apply(&mut engine, zone_kind(ZoneKind::Commercial));
    assert!(commercial.ok);
    assert_eq!(commercial.total_cost_cents, ZONE_COST);
    assert_eq!(tile_at(&engine, 10, 10).zone, Some(ZoneKind::Commercial));
    let industrial = apply(
        &mut engine,
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Industrial,
            start: TileCoord { x: 10, y: 12 },
            end: TileCoord { x: 10, y: 12 },
        },
    );
    assert!(industrial.ok);
    assert_eq!(industrial.total_cost_cents, ZONE_COST);
    assert_eq!(tile_at(&engine, 10, 12).zone, Some(ZoneKind::Industrial));
    assert_eq!(engine.state().treasury_cents, 5_000_000 - 2 * ZONE_COST);
}

/// 验收 4：区划展开超过 4,096 格整条拒绝。
#[test]
fn zone_rect_over_4096_cells_is_rejected() {
    let mut engine = engine();
    let result = apply(&mut engine, zone(-1, -1, 64, 64));
    assert!(!result.ok);
    match result.error {
        Some(CommandErrorCode::TooManyTiles { count, max }) => {
            assert!(count > 4096);
            assert_eq!(max, 4096);
        }
        other => panic!("应返回 TooManyTiles，实际 {other:?}"),
    }
    assert_eq!(engine.state().treasury_cents, 5_000_000);
}

/// 验收 6：拆已落成住宅，人口 −10、不退费、清成空地、不再长回来。
#[test]
fn bulldoze_completed_house_removes_population_and_never_regrows() {
    let mut engine = setup_single_zone();
    advance_days(&mut engine, 15);
    engine.step_ticks(1);
    assert_eq!(engine.hud_snapshot().population, 10);

    let result = apply(&mut engine, bulldoze(10, 11, 10, 11));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 1);
    assert_eq!(result.total_cost_cents, 0, "区划与建筑不退费");
    assert_eq!(engine.hud_snapshot().population, 0);
    let tile = tile_at(&engine, 10, 11);
    assert_eq!(tile.occupancy, TileOccupancy::Empty);
    assert_eq!(tile.zone, None);

    advance_days(&mut engine, 15);
    assert_eq!(tile_at(&engine, 10, 11).occupancy, TileOccupancy::Empty);
    assert_eq!(engine.hud_snapshot().population, 0);
}

/// 验收 6：拆施工中区划，计数器清零；重新画区后从 0 数起。
#[test]
fn bulldoze_constructing_zone_clears_counter() {
    let mut engine = setup_single_zone();
    advance_days(&mut engine, 5);
    assert!(constructing(&engine, 10, 11));

    let result = apply(&mut engine, bulldoze(10, 11, 10, 11));
    assert!(result.ok);
    assert_eq!(result.total_cost_cents, 0);
    let tile = tile_at(&engine, 10, 11);
    assert_eq!(tile.occupancy, TileOccupancy::Empty);
    assert_eq!(tile.flags, 0);

    assert!(apply(&mut engine, zone(10, 11, 10, 11)).ok);
    advance_days(&mut engine, 4);
    assert!(!constructing(&engine, 10, 11));
    advance_days(&mut engine, 1);
    assert!(constructing(&engine, 10, 11));
}

/// 验收 6：空区划直接清掉；混合矩形只退道路（¥30/格），纯区划不退费。
#[test]
fn bulldoze_empty_zone_and_mixed_rect_refund_only_roads() {
    let mut engine = engine();
    assert!(apply(&mut engine, road(10, 10, 10, 10)).ok);
    assert!(apply(&mut engine, zone(10, 11, 10, 11)).ok);
    let mixed = apply(&mut engine, bulldoze(10, 10, 10, 11));
    assert!(mixed.ok);
    assert_eq!(mixed.accepted_tiles.len(), 2);
    assert_eq!(mixed.total_cost_cents, -3_000, "只退道路 30%");
    assert_eq!(tile_at(&engine, 10, 11).occupancy, TileOccupancy::Empty);

    for x in 20..=24 {
        assert!(apply(&mut engine, zone(x, 20, x, 20)).ok);
    }
    let zones_only = apply(&mut engine, bulldoze(20, 20, 24, 20));
    assert!(zones_only.ok);
    assert_eq!(zones_only.accepted_tiles.len(), 5);
    assert_eq!(zones_only.total_cost_cents, 0);
}

/// 验收 5：同种子同指令流跨 60 日，每次日结后哈希一致；回放两次一致；内存往返哈希不变。
#[test]
fn growth_is_deterministic_replayable_and_roundtrips() {
    let setup = |engine: &mut SimEngine| {
        assert!(apply(engine, road(10, 10, 16, 10)).ok);
        assert!(apply(engine, zone(10, 11, 16, 16)).ok);
    };

    let mut a = engine();
    let mut b = engine();
    setup(&mut a);
    setup(&mut b);
    assert_eq!(a.compute_state_hash(), b.compute_state_hash());

    for day in 1..=60 {
        a.step_ticks(10);
        b.step_ticks(10);
        assert_eq!(
            a.compute_state_hash(),
            b.compute_state_hash(),
            "第 {day} 次日结后哈希应一致"
        );
    }

    // 施工中的计数器/随机数状态经内存往返不变。
    let mut mid = engine();
    setup(&mut mid);
    advance_days(&mut mid, 7);
    let encoded = serde_json::to_vec(mid.state()).expect("序列化");
    let decoded: sim_core::SimState = serde_json::from_slice(&encoded).expect("反序列化");
    let restored = SimEngine::from_state(decoded).expect("恢复");
    assert_eq!(restored.compute_state_hash(), mid.compute_state_hash());

    let bulldozed_a = apply(&mut a, bulldoze(10, 11, 10, 11));
    let bulldozed_b = apply(&mut b, bulldoze(10, 11, 10, 11));
    assert_eq!(bulldozed_a, bulldozed_b);
    assert_eq!(a.compute_state_hash(), b.compute_state_hash());

    let stream = a.export_replay().to_vec();
    assert_eq!(stream.len(), 3);
    let r1 = SimEngine::replay_from_seed(SEED, CITY, &stream).expect("回放 1");
    let r2 = SimEngine::replay_from_seed(SEED, CITY, &stream).expect("回放 2");
    assert_eq!(r1.compute_state_hash(), a.compute_state_hash());
    assert_eq!(r1.compute_state_hash(), r2.compute_state_hash());
}
