//! 格城 v0.0.1.0 后端自持验收用例（内核层）。
//!
//! 对应验收单 `.worktrees/pm-0010/docs/iterations/v0.0.1.0.md` §2.3 第 1、2、3、5、6 条的内核部分
//! 与接口确认 `docs/ipc-v0.0.1.0.md` §2、§4、§5：
//! - 空城需求 40 / 20 / 20、失业率 0，三类每日开工名额 2 / 1 / 1；
//! - 200 名居民、没有岗位：失业率 10000bp、D_R = −60、D_C = D_I = 100；30 格只落成 26 栋；
//! - 1 格商业 + 1 格工业：月度表计入商业税、工业税，累加器余数跨月保留；
//! - 三类名额互不占用；拆商业、工业后岗位与需求随之变化；
//! - 回放一致性与内存往返覆盖三累加器余数、月度表、三类计时器。

use sim_core::save::{decode_state_payload, encode_state_payload};
use sim_core::SimEngine;
use sim_protocol::types::{
    BendDirection, CommandResult, SimCommand, TileCoord, ZoneKind, TILE_FLAG_CONSTRUCTING,
};

const SEED: [u8; 32] = [0x7A; 32];
const CITY: &str = "city-v0010";
const ROAD_COST: i64 = 10_000;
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

fn zone(kind: ZoneKind, x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone: kind,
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

fn apply(engine: &mut SimEngine, cmd: SimCommand) -> CommandResult {
    engine.apply_command(cmd).0
}

fn advance_days(engine: &mut SimEngine, days: u64) {
    engine.step_ticks(days * 10);
}

fn tile_at(engine: &SimEngine, x: i32, y: i32) -> &sim_protocol::types::TileSnapshot {
    &engine.state().tiles[(y as usize) * 64 + x as usize]
}

fn count_constructing(engine: &SimEngine, kind: ZoneKind) -> usize {
    engine
        .state()
        .tiles
        .iter()
        .filter(|t| {
            t.zone == Some(kind) && t.building_id.is_none() && t.flags & TILE_FLAG_CONSTRUCTING != 0
        })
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

/// 验收 1：空城需求 40 / 20 / 20、失业率 0。
#[test]
fn empty_city_demand_is_40_20_20_and_unemployment_zero() {
    let engine = engine();
    let hud = engine.hud_snapshot();
    assert_eq!(hud.population, 0);
    assert_eq!(hud.unemployment_bp, 0);
    assert_eq!((hud.demand_r, hud.demand_c, hud.demand_i), (40, 20, 20));
    // 每日开工名额：住宅 2、商业 1、工业 1（floor((D + 19) / 20)）
    assert_eq!(sim_core::growth::daily_quota(40), 2);
    assert_eq!(sim_core::growth::daily_quota(20), 1);
}

/// 验收 2：200 名居民、没有岗位 → 失业率 10000bp、D_R = −60、D_C = D_I = 100。
#[test]
fn two_hundred_residents_without_jobs() {
    let mut engine = engine();
    assert!(apply(&mut engine, road(10, 10, 29, 10)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Residential, 10, 9, 29, 9)).ok);

    // 第 5–14 次日结每天开工 2 格
    for day in 5..=14 {
        advance_days(&mut engine, if day == 5 { 5 } else { 1 });
        assert_eq!(
            count_constructing(&engine, ZoneKind::Residential),
            ((day - 4) * 2) as usize,
            "第 {day} 次日结后施工中格数"
        );
    }

    // 第 15–24 次日结每天落成 2 栋；人口 20 / 40 / 60 时 D_R 为 28 / 16 / 4，80 时 −8
    let expected_demand_r = [28, 16, 4, -8, -20, -32, -44, -56, -60, -60];
    for (offset, expected) in expected_demand_r.iter().enumerate() {
        advance_days(&mut engine, 1);
        let hud = engine.hud_snapshot();
        let day = 15 + offset as u64;
        assert_eq!(
            hud.population,
            ((offset as u32) + 1) * 20,
            "第 {day} 次日结后人口"
        );
        assert_eq!(hud.demand_r, *expected, "第 {day} 次日结后 D_R");
    }

    let hud = engine.hud_snapshot();
    assert_eq!(hud.population, 200, "第 24 次日结后人口 200");
    assert_eq!(hud.unemployment_bp, 10_000, "劳动力 120、失业率 100%");
    assert_eq!(hud.demand_r, -60);
    assert_eq!((hud.demand_c, hud.demand_i), (100, 100));
    assert_eq!(count_def(&engine, "res_lv1"), 20);
}

/// 验收 2（内核）：改画 30 格时只落成 26 栋，其余 4 格连续天数清零。
#[test]
fn thirty_tiles_only_complete_twenty_six_houses() {
    let mut engine = engine();
    assert!(apply(&mut engine, road(10, 10, 39, 10)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Residential, 10, 9, 39, 9)).ok);
    advance_days(&mut engine, 60);

    assert_eq!(count_def(&engine, "res_lv1"), 26, "需求 ≤ 0 后不再开工");
    assert_eq!(engine.hud_snapshot().population, 260);
    assert_eq!(engine.hud_snapshot().demand_r, -60);
    // 剩下 4 格仍是空区划（哪 4 格由 rng 排序决定），连续天数清零、当日不开工
    let empty: Vec<&sim_protocol::types::TileSnapshot> = engine
        .state()
        .tiles
        .iter()
        .filter(|t| t.zone == Some(ZoneKind::Residential) && t.building_id.is_none())
        .collect();
    assert_eq!(empty.len(), 4, "剩 4 格空区划");
    for tile in empty {
        assert_eq!(tile.flags & TILE_FLAG_CONSTRUCTING, 0);
        assert_eq!(
            engine
                .state()
                .zone_timers
                .get(&tile.index)
                .map(|t| t.ready_days),
            Some(0),
            "空区划 {} 的连续天数清零",
            tile.index
        );
    }
}

/// 验收 3：1 格商业 + 1 格工业，月结计入商业税、工业税。
#[test]
fn one_commercial_and_one_industrial_tile_are_taxed_monthly() {
    let mut engine = engine();
    assert!(apply(&mut engine, road(10, 10, 19, 10)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Commercial, 10, 11, 10, 11)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Industrial, 12, 11, 12, 11)).ok);
    assert_eq!(engine.state().treasury_cents, 4_890_000, "国库 ¥48,900");

    // 第 5 次日结开工、第 15 次日结落成
    advance_days(&mut engine, 4);
    assert_eq!(count_constructing(&engine, ZoneKind::Commercial), 0);
    advance_days(&mut engine, 1);
    assert_eq!(count_constructing(&engine, ZoneKind::Commercial), 1);
    assert_eq!(count_constructing(&engine, ZoneKind::Industrial), 1);
    advance_days(&mut engine, 9);
    assert_eq!(count_def(&engine, "com_lv1"), 0);
    advance_days(&mut engine, 1);
    assert_eq!(count_def(&engine, "com_lv1"), 1);
    assert_eq!(count_def(&engine, "ind_lv1"), 1);

    // 落成后 D_R = 60、D_C = −12、D_I = −28（有岗位没人）
    let hud = engine.hud_snapshot();
    assert_eq!((hud.demand_r, hud.demand_c, hud.demand_i), (60, -12, -28));
    assert_eq!(hud.unemployment_bp, 0);

    // 第 1 个月：第 16 天起计岗位，150 个 Tick
    engine.step_ticks(300 - 150);
    assert_eq!(engine.state().tick, 300);
    let r0 = &engine.state().monthly_records[0];
    assert_eq!(r0.residential_tax_cents, 0);
    assert_eq!(r0.commercial_tax_cents, 1_080, "商业税 ¥10.80");
    assert_eq!(r0.industrial_tax_cents, 1_620, "工业税 ¥16.20");
    assert_eq!(r0.road_upkeep_cents, 2_000, "道路维护 ¥20");
    assert_eq!(r0.net_cents, 700, "净收支 +¥7.00");
    assert_eq!(engine.state().treasury_cents, 4_890_700, "国库 ¥48,907.00");

    // 第 2 个月（整月）：商业 ¥21.60、工业 ¥32.40、维护 ¥20、净 +¥34.00
    engine.step_ticks(300);
    let r1 = &engine.state().monthly_records[1];
    assert_eq!(r1.commercial_tax_cents, 2_160);
    assert_eq!(r1.industrial_tax_cents, 3_240);
    assert_eq!(r1.road_upkeep_cents, 2_000);
    assert_eq!(r1.net_cents, 3_400);
    assert_eq!(engine.state().treasury_cents, 4_894_100, "国库 ¥48,941.00");
    assert_eq!(engine.hud_snapshot().last_month_net_cents, 3_400);
}

/// 验收 3（内核）：商业税、工业税累加器的余数跨月保留并进状态哈希。
#[test]
fn commercial_and_industrial_remainders_survive_month_close_and_roundtrip() {
    let mut engine = engine();
    assert!(apply(&mut engine, road(10, 10, 19, 10)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Commercial, 10, 11, 10, 11)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Industrial, 12, 11, 12, 11)).ok);
    engine.step_ticks(300);

    // 8 岗位 × 150 Tick × 3000 × 9 × 100 = 3,240,000,000 → 1,080 分，余 0；
    // 工业 12 × 150 × 3000 × 9 × 100 = 4,860,000,000 → 1,620 分，余 0。
    assert_eq!(engine.state().acc_tax_c, 0);
    assert_eq!(engine.state().acc_tax_i, 0);

    // 月结后再推进 1 个 Tick：两个累加器各自留下一个 Tick 的分子（8 × 2,700,000 / 12 × 2,700,000）。
    engine.step_ticks(1);
    assert_eq!(engine.state().acc_tax_c, 8 * 3_000 * 9 * 100);
    assert_eq!(engine.state().acc_tax_i, 12 * 3_000 * 9 * 100);

    let hash = engine.compute_state_hash();
    let payload = encode_state_payload(engine.state()).expect("编码状态");
    let restored =
        SimEngine::from_state(decode_state_payload(&payload).expect("解码状态")).expect("恢复引擎");
    assert_eq!(restored.state().acc_tax_c, 8 * 3_000 * 9 * 100);
    assert_eq!(restored.state().acc_tax_i, 12 * 3_000 * 9 * 100);
    assert_eq!(restored.compute_state_hash(), hash, "往返后哈希不变");
}

/// 验收 6（内核）：三类名额互不占用；拆商业、工业后岗位与需求随之变化。
#[test]
fn per_class_quota_and_bulldoze_jobs() {
    let mut engine = engine();
    // 两条路 y=10、y=12：住宅在 y=9、商业在 y=11（两侧邻路）、工业在 y=13
    assert!(apply(&mut engine, road(10, 10, 19, 10)).ok);
    assert!(apply(&mut engine, road(10, 12, 19, 12)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Residential, 10, 9, 19, 9)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Commercial, 10, 11, 19, 11)).ok);
    assert!(apply(&mut engine, zone(ZoneKind::Industrial, 10, 13, 19, 13)).ok);

    // 空城里同一条路边同时画三类：第 5 次日结开工住宅 2、商业 1、工业 1
    advance_days(&mut engine, 5);
    assert_eq!(count_constructing(&engine, ZoneKind::Residential), 2);
    assert_eq!(count_constructing(&engine, ZoneKind::Commercial), 1);
    assert_eq!(count_constructing(&engine, ZoneKind::Industrial), 1);

    // 跑到全部落成（住宅 10 格每日 2 格，第 9 次日结全部开工；第 19 次日结全部落成）
    advance_days(&mut engine, 20);
    let hud = engine.hud_snapshot();
    assert_eq!(count_def(&engine, "res_lv1"), 10);
    assert_eq!(count_def(&engine, "com_lv1"), 10);
    assert_eq!(count_def(&engine, "ind_lv1"), 10);
    assert_eq!(hud.population, 100);
    assert_eq!(
        hud.unemployment_bp, 0,
        "商业 80 + 工业 120 个岗位 ≥ 劳动力 60"
    );
    assert_eq!(hud.demand_r, 100, "岗位富余，住宅需求顶格");
    assert_eq!(hud.demand_c, -100, "商业岗位 80 远超 T_C = 25，夹到 −100");
    assert_eq!(hud.demand_i, -100, "工业岗位 120 远超 T_I = 35，夹到 −100");

    // 拆 1 栋商业：连建筑带区划清成空地，不退区划费；岗位 −8 由下月商业税体现
    let treasury_before = engine.state().treasury_cents;
    let result = apply(&mut engine, bulldoze(10, 11, 10, 11));
    assert!(result.ok);
    assert_eq!(result.total_cost_cents, 0, "拆区划不退费");
    assert_eq!(engine.state().treasury_cents, treasury_before);
    let tile = tile_at(&engine, 10, 11);
    assert!(tile.zone.is_none() && tile.building_id.is_none());

    // 拆 1 栋工业：岗位 −12
    assert!(apply(&mut engine, bulldoze(10, 13, 10, 13)).ok);
    assert!(tile_at(&engine, 10, 13).zone.is_none());

    // 落成后人口与岗位不再变化：先跑到本月月结，再跑完整一个月，核对商业税 72 岗、工业税 108 岗
    let tick = engine.state().tick;
    engine.step_ticks(300 - (tick % 300));
    engine.step_ticks(300);
    let last = engine.state().monthly_records.last().expect("有月度记录");
    assert_eq!(
        last.commercial_tax_cents,
        72 * 300 * 9 / 10,
        "商业税 = 72 岗 × ¥2.7"
    );
    assert_eq!(
        last.industrial_tax_cents,
        108 * 300 * 9 / 10,
        "工业税 = 108 岗 × ¥2.7"
    );
    assert_eq!(
        last.residential_tax_cents,
        100 * 300 * 6 / 10,
        "住宅税 = 100 人 × ¥1.8"
    );
}

/// 验收 5（内核）：回放一致性与内存往返覆盖三累加器、月度表、三类计时器。
#[test]
fn replay_and_roundtrip_cover_three_classes() {
    let setup = |engine: &mut SimEngine| {
        assert!(apply(engine, road(10, 10, 19, 10)).ok);
        assert!(apply(engine, road(10, 12, 19, 12)).ok);
        assert!(apply(engine, zone(ZoneKind::Residential, 10, 9, 19, 9)).ok);
        assert!(apply(engine, zone(ZoneKind::Commercial, 10, 11, 19, 11)).ok);
        assert!(apply(engine, zone(ZoneKind::Industrial, 10, 13, 19, 13)).ok);
    };

    let mut a = engine();
    setup(&mut a);
    // 跑到三类都有施工中计时器
    a.step_ticks(70);
    assert!(!a.state().zone_timers.is_empty(), "确有施工计时器入档");
    let kinds: std::collections::BTreeSet<u8> = a
        .state()
        .zone_timers
        .values()
        .map(|t| t.zone as u8)
        .collect();
    assert_eq!(kinds.len(), 3, "住宅、商业、工业三类计时器都在");

    // 内存往返哈希不变
    let payload = encode_state_payload(a.state()).expect("编码状态");
    let restored =
        SimEngine::from_state(decode_state_payload(&payload).expect("解码状态")).expect("恢复引擎");
    assert_eq!(restored.compute_state_hash(), a.compute_state_hash());

    // 跨两个月结回放一致
    a.step_ticks(600);
    let entries = a.export_replay().to_vec();
    let mut r1 = SimEngine::replay_from_seed(SEED, CITY, &entries).expect("回放 1");
    let mut r2 = SimEngine::replay_from_seed(SEED, CITY, &entries).expect("回放 2");
    r1.step_ticks(a.state().tick);
    r2.step_ticks(a.state().tick);
    assert_eq!(r1.compute_state_hash(), a.compute_state_hash());
    assert_eq!(r1.compute_state_hash(), r2.compute_state_hash());
    assert_eq!(r1.state().monthly_records, a.state().monthly_records);
    let last = a.state().monthly_records.last().expect("有月度记录");
    assert!(last.commercial_tax_cents > 0 && last.industrial_tax_cents > 0);
}

/// 验收 3 的现金口径：三类区划同价（¥50/格），4×4 商业区一次扣 ¥800。
#[test]
fn commercial_zone_rect_costs_the_same_as_residential() {
    let mut engine = engine();
    let result = apply(&mut engine, zone(ZoneKind::Commercial, 30, 30, 33, 33));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles.len(), 16);
    assert_eq!(result.total_cost_cents, 16 * ZONE_COST);
    assert_eq!(engine.state().treasury_cents, 5_000_000 - 16 * ZONE_COST);
    let industrial = apply(&mut engine, zone(ZoneKind::Industrial, 40, 40, 43, 43));
    assert!(industrial.ok);
    assert_eq!(industrial.total_cost_cents, 16 * ZONE_COST);
    let _ = ROAD_COST;
}
