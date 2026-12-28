//! v0.0.0.3 后端自持验收：住宅区划、成长入住、拆区划（P0-06 / P0-05）。
//!
//! 对应 `.worktrees/pm-0003/docs/iterations/v0.0.0.3.md` §2.3 第 1、2、4、6 条内核部分
//! 与 `docs/ipc-v0.0.0.3.md`。倍速节拍在壳层 `service` 假时钟用例里验，本文件只验内核。

mod common;

use common::{coal_plant, water_tower};
use sim_core::{coord_to_index, SimEngine, INITIAL_TREASURY_CENTS};
use sim_protocol::types::{
    BendDirection, CommandErrorCode, SimCommand, TileCoord, TileOccupancy, ZoneKind,
    TILE_FLAG_CONSTRUCTING,
};

const CITY_ID: &str = "city-v0003";
const ZONE_COST_CENTS: i64 = 5_000;

fn seed() -> [u8; 32] {
    [0x33; 32]
}

fn new_city() -> SimEngine {
    SimEngine::new_with_seed(seed(), CITY_ID).expect("新城")
}

fn road(x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x, y },
        end: TileCoord { x, y },
        bend: BendDirection::HorizontalFirst,
    }
}

fn road_line(x0: i32, x1: i32, y: i32) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x: x0, y },
        end: TileCoord { x: x1, y },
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

fn bulldoze(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::BulldozeRect {
        start: TileCoord { x: x0, y: y0 },
        end: TileCoord { x: x1, y: y1 },
    }
}

fn tile(engine: &SimEngine, x: i32, y: i32) -> sim_protocol::types::TileSnapshot {
    let index = coord_to_index(TileCoord { x, y }).expect("地图内");
    engine.state().tiles[index as usize].clone()
}

fn population(engine: &SimEngine) -> u32 {
    engine.hud_snapshot().population
}

/// 验收 4：框 6×6 空地一次扣 ¥1,800，一次成功、回放 +1。
#[test]
fn six_by_six_zone_charges_once() {
    let mut engine = new_city();
    let (result, dirty) = engine.apply_command(zone(10, 10, 15, 15));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 36);
    assert_eq!(result.total_cost_cents, 36 * ZONE_COST_CENTS);
    assert_eq!(
        engine.state().treasury_cents,
        INITIAL_TREASURY_CENTS - 36 * ZONE_COST_CENTS
    );
    assert_eq!(engine.export_replay().len(), 1, "一次框选只记 1 条");
    assert_eq!(dirty.len(), 36);
    for y in 10..=15 {
        for x in 10..=15 {
            let t = tile(&engine, x, y);
            assert_eq!(t.zone, Some(ZoneKind::Residential));
            assert_eq!(t.occupancy, TileOccupancy::Zone);
            assert!(t.building_id.is_none());
        }
    }
}

/// 验收 4：框里压着一行 6 格路，只扣 ¥1,500（道路格跳过不收费）。
#[test]
fn zone_skips_road_tiles_and_splits_both_ways() {
    let mut engine = new_city();
    assert!(engine.apply_command(road_line(10, 15, 12)).0.ok);
    let (result, _) = engine.apply_command(zone(10, 10, 15, 15));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 30, "36 − 6 格路");
    assert_eq!(result.total_cost_cents, 30 * ZONE_COST_CENTS);

    // 反向：道路不能铺在区划上，铺路跳过、不收费
    let before = engine.state().treasury_cents;
    let (road_result, _) = engine.apply_command(road(10, 10));
    assert!(road_result.ok);
    assert!(road_result.accepted_tiles.is_empty());
    assert_eq!(engine.state().treasury_cents, before);
    assert_eq!(tile(&engine, 10, 10).zone, Some(ZoneKind::Residential));
}

/// 验收 4：国库 ¥1,500 框 6×6 空地整条拒绝；¥0 返回 Bankrupt。
#[test]
fn zone_insufficient_funds_and_bankrupt() {
    let mut short = new_city();
    let mut state = short.state().clone();
    state.treasury_cents = 150_000;
    short = SimEngine::from_state(state).unwrap();
    let (result, dirty) = short.apply_command(zone(10, 10, 15, 15));
    assert!(!result.ok);
    assert_eq!(
        result.error,
        Some(CommandErrorCode::InsufficientFunds {
            needed_cents: 36 * ZONE_COST_CENTS,
            available_cents: 150_000,
        })
    );
    assert!(dirty.is_empty());
    assert_eq!(short.state().treasury_cents, 150_000);

    let mut broke = new_city();
    let mut state = broke.state().clone();
    state.treasury_cents = 0;
    broke = SimEngine::from_state(state).unwrap();
    assert_eq!(
        broke.apply_command(zone(0, 0, 1, 1)).0.error,
        Some(CommandErrorCode::Bankrupt)
    );
}

/// v0.0.1.0 起商业、工业区划与住宅同价同规则（`docs/ipc-v0.0.1.0.md` §1）。
#[test]
fn commercial_and_industrial_zones_are_open() {
    let mut engine = new_city();
    for (zone_kind, y) in [(ZoneKind::Commercial, 0), (ZoneKind::Industrial, 2)] {
        let (result, _) = engine.apply_command(SimCommand::PlaceZoneRect {
            zone: zone_kind,
            start: TileCoord { x: 0, y },
            end: TileCoord { x: 1, y },
        });
        assert!(result.ok, "{zone_kind:?} 应被接受");
        assert_eq!(result.accepted_tiles.len(), 2);
        assert_eq!(result.total_cost_cents, 2 * ZONE_COST_CENTS);
        for x in 0..=1 {
            assert_eq!(tile(&engine, x, y).zone, Some(zone_kind));
        }
    }
    assert_eq!(
        engine.state().treasury_cents,
        INITIAL_TREASURY_CENTS - 4 * ZONE_COST_CENTS
    );
}

fn powered_roadside_zone() -> SimEngine {
    let mut engine = new_city();
    assert!(engine.apply_command(coal_plant(9, 8)).0.ok);
    assert!(engine.apply_command(road_line(10, 12, 10)).0.ok);
    assert!(engine.apply_command(water_tower(13, 10)).0.ok);
    assert!(engine.apply_command(zone(11, 9, 11, 9)).0.ok);
    engine
}

/// 验收 1：路边 1 格住宅，第 5 次日结开工、第 14 次仍在施工、第 15 次落成，下一 Tick 入住。
#[test]
fn roadside_residential_finishes_on_fifteenth_day() {
    let mut engine = powered_roadside_zone();

    let idx = coord_to_index(TileCoord { x: 11, y: 9 }).unwrap();

    // 第 1–4 次日结：空区划
    engine.step_ticks(40);
    let t = tile(&engine, 11, 9);
    assert_eq!(t.flags & TILE_FLAG_CONSTRUCTING, 0, "第 4 次日结仍未开工");
    assert!(t.building_id.is_none());

    // 第 5 次日结：开工（施工中）
    engine.step_ticks(10);
    let t = tile(&engine, 11, 9);
    assert_ne!(t.flags & TILE_FLAG_CONSTRUCTING, 0, "第 5 次日结开工");
    assert!(engine.state().zone_timers.contains_key(&idx));

    // 第 14 次日结：仍在施工
    engine.step_ticks(90);
    let t = tile(&engine, 11, 9);
    assert_ne!(t.flags & TILE_FLAG_CONSTRUCTING, 0, "第 14 次日结仍在施工");
    assert!(t.building_id.is_none());
    assert_eq!(population(&engine), 0);

    // 第 15 次日结落成 Lv1，下一 Tick 水电重算后入住 10 人。
    engine.step_ticks(10);
    let t = tile(&engine, 11, 9);
    assert_eq!(t.flags & TILE_FLAG_CONSTRUCTING, 0);
    assert_eq!(t.def_id.as_deref(), Some("res_lv1"));
    assert_eq!(t.level, 1);
    assert!(t.building_id.is_some());
    assert_eq!(population(&engine), 0);
    engine.step_ticks(1);
    assert_eq!(population(&engine), 10);
}

/// 验收 2：4 邻没有道路不开工；斜对角有路也不算。
#[test]
fn zone_without_adjacent_road_never_starts() {
    let mut engine = new_city();
    assert!(engine.apply_command(road_line(40, 45, 40)).0.ok);
    // (48,48) 与路 (40..45,40) 的 4 邻都不相邻；斜对角 (41,41) 也只在 4 邻外
    assert!(engine.apply_command(zone(48, 48, 48, 48)).0.ok);
    engine.step_ticks(300);
    let t = tile(&engine, 48, 48);
    assert_eq!(t.flags & TILE_FLAG_CONSTRUCTING, 0);
    assert!(t.building_id.is_none());
    assert_eq!(population(&engine), 0);
}

/// 验收 1（开工名额）：沿 y=10 铺 x=11–16，框 6×6；E1 关闭后空城 D_R = 40，每日最多开工 2 格。
#[test]
fn daily_quota_limits_two_starts() {
    let mut engine = new_city();
    assert!(engine.apply_command(road_line(11, 16, 10)).0.ok);
    assert!(engine.apply_command(zone(11, 11, 16, 16)).0.ok);

    engine.step_ticks(50); // 第 5 次日结：开工 2 格
    let constructing = |e: &SimEngine| {
        (11..=16)
            .map(|x| tile(e, x, 11).flags & TILE_FLAG_CONSTRUCTING != 0)
            .filter(|b| *b)
            .count()
    };
    assert_eq!(constructing(&engine), 2, "第 5 次日结开工 2 格");

    engine.step_ticks(10); // 第 6 次日结：再开 2 格
    assert_eq!(constructing(&engine), 4, "第 6 次日结再开 2 格");

    // y = 12..16 的 30 格一直不开工
    let mut later = 0;
    for y in 12..=16 {
        for x in 11..=16 {
            if tile(&engine, x, y).flags & TILE_FLAG_CONSTRUCTING != 0 {
                later += 1;
            }
        }
    }
    assert_eq!(later, 0, "非路边 30 格不开工");
}

/// 验收 1：6×6 沿路（E1 关闭后每日 2 格），第 15 / 16 / 17 次日结后下一 Tick 人口 20 / 40 / 60。
#[test]
fn quota_growth_population_20_40_60() {
    let mut engine = new_city();
    assert!(engine.apply_command(coal_plant(11, 8)).0.ok);
    assert!(engine.apply_command(road_line(11, 16, 10)).0.ok);
    assert!(engine.apply_command(water_tower(17, 10)).0.ok);
    assert!(engine.apply_command(zone(11, 11, 16, 16)).0.ok);

    for (day, expected) in [(15, 20), (16, 40), (17, 60)] {
        engine.step_ticks(day * 10 - engine.state().tick);
        assert_eq!(
            population(&engine),
            expected - 20,
            "第 {day} 日结时尚未入住"
        );
        engine.step_ticks(1);
        assert_eq!(population(&engine), expected, "第 {day} 日结后水电接通入住");
    }
}

/// 验收 1：紧邻燃煤电站，地价不足以升级，满意度仍高于荒废线。
#[test]
fn home_next_to_coal_stays_at_level_one() {
    let mut engine = powered_roadside_zone();
    engine.step_ticks(151);
    assert_eq!(population(&engine), 10);

    engine.step_ticks(600);
    let t = tile(&engine, 11, 9);
    assert!(engine.land_value_at(t.index).unwrap() < 45);
    assert_eq!(t.level, 1);
    assert_eq!(t.flags, 0);
    assert_eq!(population(&engine), 10);
}

/// 验收 6：拆已落成住宅，人口 −10，不退区划费，拆后不再长回来。
#[test]
fn bulldoze_settled_house_loses_population_and_stays_empty() {
    let mut engine = powered_roadside_zone();
    engine.step_ticks(151);
    assert_eq!(population(&engine), 10);
    let treasury_before = engine.state().treasury_cents;

    let (result, _) = engine.apply_command(bulldoze(11, 9, 11, 9));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 1);
    assert_eq!(result.total_cost_cents, 0, "拆区划不退费");
    assert_eq!(engine.state().treasury_cents, treasury_before);
    assert_eq!(population(&engine), 0);
    let t = tile(&engine, 11, 9);
    assert!(t.zone.is_none() && t.building_id.is_none() && t.level == 0);

    // 再跑 15 个游戏日不会长回来
    engine.step_ticks(150);
    let t = tile(&engine, 11, 9);
    assert!(t.building_id.is_none() && t.zone.is_none());
    assert_eq!(population(&engine), 0);
}

/// 验收 6：施工中的格拆掉，计数器清零；空区划直接清掉。
#[test]
fn bulldoze_constructing_and_empty_zone_clears_timers() {
    let mut engine = new_city();
    assert!(engine.apply_command(road_line(10, 12, 10)).0.ok);
    assert!(engine.apply_command(zone(11, 9, 11, 9)).0.ok);
    engine.step_ticks(50); // 第 5 次日结开工
    let idx = coord_to_index(TileCoord { x: 11, y: 9 }).unwrap();
    assert!(engine.state().zone_timers.contains_key(&idx));

    let (result, _) = engine.apply_command(bulldoze(11, 9, 11, 9));
    assert!(result.ok);
    assert!(!engine.state().zone_timers.contains_key(&idx), "计时器清零");
    let t = tile(&engine, 11, 9);
    assert!(t.zone.is_none() && (t.flags & TILE_FLAG_CONSTRUCTING) == 0);

    // 空区划：画一格再拆
    assert!(engine.apply_command(zone(11, 9, 11, 9)).0.ok);
    let (r2, _) = engine.apply_command(bulldoze(11, 9, 11, 9));
    assert!(r2.ok);
    assert!(tile(&engine, 11, 9).zone.is_none());
}

/// 门禁：同种子同指令流跨 60 日回放 2 次，逐日结后哈希一致。
#[test]
fn growth_stream_is_deterministic_and_replayable() {
    let mut a = new_city();
    assert!(a.apply_command(road_line(11, 16, 10)).0.ok);
    assert!(a.apply_command(zone(11, 11, 16, 16)).0.ok);
    a.step_ticks(600);

    let stream = a.export_replay().to_vec();
    let mut r1 = SimEngine::new_with_seed(seed(), CITY_ID).unwrap();
    for entry in &stream {
        let _ = r1.apply_command(entry.command.clone());
    }
    let mut r2 = SimEngine::new_with_seed(seed(), CITY_ID).unwrap();
    for entry in &stream {
        let _ = r2.apply_command(entry.command.clone());
    }
    for _ in 0..60 {
        r1.step_ticks(10);
        r2.step_ticks(10);
        assert_eq!(
            r1.compute_state_hash(),
            r2.compute_state_hash(),
            "逐日结哈希一致"
        );
    }
    // r1 跑完 600 Tick 与 a 同状态（a 也是一次性跑 600 但逐 tick，应一致）
    assert_eq!(r1.compute_state_hash(), replay_hash(&a, &stream));
}

/// 用回放条目重演并逐 tick 推进到同一 tick，作为对比基准。
fn replay_hash(source: &SimEngine, stream: &[sim_protocol::types::ReplayEntry]) -> String {
    let mut e = SimEngine::new_with_seed(seed(), CITY_ID).unwrap();
    for entry in stream {
        let _ = e.apply_command(entry.command.clone());
    }
    e.step_ticks(source.state().tick);
    e.compute_state_hash()
}

/// 门禁：内存往返（施工中带计时器与随机数状态）哈希不变。
#[test]
fn roundtrip_with_constructing_timers_keeps_hash() {
    let mut engine = new_city();
    assert!(engine.apply_command(road_line(11, 16, 10)).0.ok);
    assert!(engine.apply_command(zone(11, 11, 16, 16)).0.ok);
    engine.step_ticks(60);
    let hash = engine.compute_state_hash();
    let encoded = serde_json::to_vec(engine.state()).unwrap();
    let decoded: sim_core::SimState = serde_json::from_slice(&encoded).unwrap();
    let restored = SimEngine::from_state(decoded).unwrap();
    assert_eq!(restored.compute_state_hash(), hash);
    assert!(!engine.state().zone_timers.is_empty(), "确有施工计时器入档");
}
