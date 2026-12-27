//! 格城 v0.0.1.0 验收用例（测试工程师，内核层）。
//!
//! 对应验收单 `.worktrees/pm-0010/docs/iterations/v0.0.1.0.md` §2.3 第 1–7 条的内核部分：
//! - 需求/失业率公式与空城值（E1 关闭后从 HUD 实时导出，不存状态）；
//! - 住宅需求逐日数字（第 5–14 日每天开工 2 格、第 15–24 日每天落成 2 栋、第 24 日后 −60）；
//! - 30 格变体在第 19 日后不再开工、只落成 26 栋；
//! - 三类开工名额各算各的（空城 40/20/20 → 2/1/1）；
//! - 商业/工业成长、岗位、需求与商业税/工业税月结（第 1 月 ¥10.80/¥16.20/净 −¥394.00、第 2 月 ¥21.60/¥32.40/净 −¥367.00）；
//! - 商业税累加器余数跨月留存、入哈希、存档往返；
//! - 三区划工具全生效（¥50/格、4×4 扣 ¥800、冲突跳过、资金边界）；
//! - 拆商业/工业后岗位与需求回落、当月两税为 0；
//! - 三类计时器与三累加器的回放确定性、内存往返。
//!
//! 口径来源：`docs/ipc-v0.0.1.0.md` §2（写死公式与时点）、§4、§5（哈希编码）。
//! E2 关闭后，入住和计税场景通过燃煤电站、高压线和道路供电，维护费包含电力设施。

mod common;

use common::coal_plant;
use sim_core::SimEngine;
use sim_protocol::types::{
    BendDirection, CommandErrorCode, CommandResult, SimCommand, TileCoord, TileOccupancy,
    TileRejectReason, TileSnapshot, ZoneKind, TILE_FLAG_CONSTRUCTING,
};

const SEED: [u8; 32] = [0x75; 32];
const CITY: &str = "city-v0010-acceptance";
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

fn res(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    zone(ZoneKind::Residential, x0, y0, x1, y1)
}

fn com(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    zone(ZoneKind::Commercial, x0, y0, x1, y1)
}

fn ind(x0: i32, y0: i32, x1: i32, y1: i32) -> SimCommand {
    zone(ZoneKind::Industrial, x0, y0, x1, y1)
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

fn connect_standard_power(engine: &mut SimEngine) {
    assert!(apply(engine, coal_plant(8, 8)).ok);
    assert!(
        apply(
            engine,
            SimCommand::PlacePowerLinePath {
                start: TileCoord { x: 9, y: 10 },
                end: TileCoord { x: 9, y: 10 },
                bend: BendDirection::HorizontalFirst,
            }
        )
        .ok
    );
}

fn advance_days(engine: &mut SimEngine, days: u64) {
    engine.step_ticks(days * 10);
}

/// 推进到第 `day` 日日结之后（tick = day×10），可重复调用。
fn advance_to_day(engine: &mut SimEngine, day: u64) {
    let target = day * 10;
    assert!(engine.state().tick <= target, "时间不可倒流");
    engine.step_ticks(target - engine.state().tick);
}

fn tile_at(engine: &SimEngine, x: i32, y: i32) -> &TileSnapshot {
    &engine.state().tiles[(y as usize) * 64 + x as usize]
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

fn demands(engine: &SimEngine) -> (i8, i8, i8) {
    let hud = engine.hud_snapshot();
    (hud.demand_r, hud.demand_c, hud.demand_i)
}

fn with_treasury(engine: &SimEngine, cents: i64) -> SimEngine {
    let mut state = engine.state().clone();
    state.treasury_cents = cents;
    SimEngine::from_state(state).expect("恢复状态")
}

fn record_at(engine: &SimEngine, index: usize) -> (u32, u8, i64, i64, i64, i64, i64) {
    let record = &engine.state().monthly_records[index];
    (
        record.year,
        record.month,
        record.residential_tax_cents,
        record.commercial_tax_cents,
        record.industrial_tax_cents,
        record.road_upkeep_cents,
        record.net_cents,
    )
}

/// 验收 1：空城三柱 40/20/20、失业率 0；需求与失业率不存状态，画完区划、尚未日结仍不变。
#[test]
fn empty_city_demands_and_unemployment() {
    let mut engine = engine();
    let hud = engine.hud_snapshot();
    assert_eq!(
        (hud.demand_r, hud.demand_c, hud.demand_i),
        (40, 20, 20),
        "E1 关闭后空城需求为公式值 40/20/20"
    );
    assert_eq!(hud.unemployment_bp, 0, "劳动力为 0 时失业率为 0");
    assert_eq!(hud.population, 0);

    assert!(apply(&mut engine, road(10, 10, 15, 10)).ok);
    assert!(apply(&mut engine, res(10, 9, 15, 9)).ok);
    assert!(apply(&mut engine, com(10, 11, 13, 11)).ok);
    assert!(apply(&mut engine, ind(14, 11, 15, 11)).ok);
    assert_eq!(demands(&engine), (40, 20, 20), "尚无建筑，需求不因区划改变");
    assert_eq!(engine.hud_snapshot().unemployment_bp, 0);
}

/// 验收 6：三类开工名额各算各的——空城 40/20/20 对应住宅 2、商业 1、工业 1。
#[test]
fn daily_start_quota_is_per_category() {
    let mut engine = engine();
    assert!(apply(&mut engine, road(10, 10, 15, 10)).ok);
    assert!(apply(&mut engine, res(10, 9, 15, 9)).ok, "6 格住宅区");
    assert!(apply(&mut engine, com(10, 11, 13, 11)).ok, "4 格商业区");
    assert!(apply(&mut engine, ind(14, 11, 15, 11)).ok, "2 格工业区");

    advance_days(&mut engine, 4);
    assert_eq!(count_constructing(&engine), 0, "第 4 日还不开工");

    advance_days(&mut engine, 1);
    assert_eq!(
        count_constructing(&engine),
        4,
        "第 5 日：2 住宅 + 1 商业 + 1 工业"
    );

    advance_days(&mut engine, 1);
    assert_eq!(
        count_constructing(&engine),
        8,
        "第 6 日各类名额互不挤占：4+2+2"
    );
    assert_eq!(engine.hud_snapshot().population, 0);
}

/// 验收 2：20 格沿路住宅逐日数字。
///
/// 日初口径（§2.1）：第 5–14 日每天开工 2 格；第 15–24 日每天落成 2 栋；
/// 第 15/16/17/18/19 日结后下一 Tick 的 D_R = 28/16/4/−8/−20，第 23 日 −60、第 24 日人口 200。
#[test]
fn residential_demand_progression_day_by_day() {
    let mut engine = engine();
    connect_standard_power(&mut engine);
    assert!(apply(&mut engine, road(10, 10, 29, 10)).ok);
    assert!(apply(&mut engine, res(10, 9, 29, 9)).ok, "20 格沿路住宅");

    advance_days(&mut engine, 4);
    assert_eq!(count_constructing(&engine), 0);
    assert_eq!(demands(&engine), (40, 20, 20));

    for day in 5..=14 {
        engine.step_ticks(10);
        assert_eq!(
            count_constructing(&engine),
            (day - 4) as usize * 2,
            "第 {day} 日累计开工应为 {} 格",
            (day - 4) * 2
        );
        assert_eq!(engine.hud_snapshot().population, 0, "施工期间不入住");
    }
    assert_eq!(count_constructing(&engine), 20);

    let expected_demands: [(u64, u32, i8, u32); 10] = [
        (15, 20, 28, 10000),
        (16, 40, 16, 10000),
        (17, 60, 4, 10000),
        (18, 80, -8, 10000),
        (19, 100, -20, 10000),
        (20, 120, -32, 10000),
        (21, 140, -44, 10000),
        (22, 160, -56, 10000),
        (23, 180, -60, 10000),
        (24, 200, -60, 10000),
    ];
    for (day, population, demand_r, unemployment_bp) in expected_demands {
        advance_to_day(&mut engine, day);
        assert_eq!(engine.state().tick, day * 10);
        assert_eq!(engine.hud_snapshot().population, population - 20);
        engine.step_ticks(1);
        let hud = engine.hud_snapshot();
        assert_eq!(hud.population, population, "第 {day} 日人口");
        assert_eq!(hud.demand_r, demand_r, "第 {day} 日住宅需求");
        assert_eq!(hud.unemployment_bp, unemployment_bp, "第 {day} 日失业率");
        assert_eq!(count_def(&engine, "res_lv1"), population as usize / 10);
        assert_eq!(
            count_constructing(&engine),
            20 - (population as usize / 10),
            "第 {day} 日施工数"
        );
    }
    assert_eq!(
        demands(&engine),
        (-60, 100, 100),
        "20 栋后商业/工业需求顶满 100"
    );

    advance_to_day(&mut engine, 30);
    assert_eq!(engine.hud_snapshot().population, 200);
    assert_eq!(count_def(&engine, "res_lv1"), 20, "需求 ≤ 0 后不再开工");
    assert_eq!(count_constructing(&engine), 0);
}

/// 验收 2：画满 30 格时第 19 日结起需求 ≤ 0，只落成 26 栋。
#[test]
fn thirty_zone_variant_stops_growth_at_twenty_six() {
    let mut engine = engine();
    connect_standard_power(&mut engine);
    assert!(apply(&mut engine, road(10, 10, 29, 10)).ok);
    assert!(apply(&mut engine, res(10, 9, 29, 9)).ok, "沿路 20 格");
    assert!(apply(&mut engine, res(10, 11, 19, 11)).ok, "路南再 10 格");

    advance_to_day(&mut engine, 17);
    assert_eq!(count_def(&engine, "res_lv1"), 6);
    assert_eq!(count_constructing(&engine), 19, "到第 17 日累计开工 25 格");

    advance_to_day(&mut engine, 18);
    engine.step_ticks(1);
    assert_eq!(engine.hud_snapshot().population, 80);
    assert_eq!(engine.hud_snapshot().demand_r, -8, "第 19 日起需求 ≤ 0");
    assert_eq!(
        count_constructing(&engine),
        18,
        "第 18 日再开 1 格后共 26 格"
    );

    advance_to_day(&mut engine, 28);
    engine.step_ticks(1);
    assert_eq!(count_def(&engine, "res_lv1"), 26);
    assert_eq!(engine.hud_snapshot().population, 260);
    assert_eq!(count_constructing(&engine), 0);

    advance_to_day(&mut engine, 60);
    assert_eq!(count_def(&engine, "res_lv1"), 26, "不再开工，也不再长回来");
    assert_eq!(engine.hud_snapshot().population, 260);
    assert_eq!(engine.hud_snapshot().demand_r, -60);
    let empty_zones = (10..=29)
        .flat_map(|x| [(x, 9), (x, 11)])
        .filter(|&(x, y)| {
            let tile = tile_at(&engine, x, y);
            tile.occupancy == TileOccupancy::Zone && !constructing(&engine, x, y)
        })
        .count();
    assert_eq!(empty_zones, 4, "剩下 4 格空区划不再开工");
    assert_eq!(count_def(&engine, "res_lv1") + empty_zones, 30);
}

/// 验收 3：商业/工业落成、岗位与需求；第 1/2 月商业税、工业税与净收支。
#[test]
fn commercial_industrial_growth_and_monthly_taxes() {
    let mut engine = engine();
    connect_standard_power(&mut engine);
    assert!(apply(&mut engine, road(10, 10, 19, 10)).ok, "10 格路");
    assert!(apply(&mut engine, com(10, 11, 10, 11)).ok);
    assert!(apply(&mut engine, ind(12, 11, 12, 11)).ok);
    assert_eq!(engine.state().treasury_cents, 4_085_000);

    advance_days(&mut engine, 5);
    assert!(constructing(&engine, 10, 11), "商业区第 5 日开工");
    assert!(constructing(&engine, 12, 11), "工业区第 5 日开工");
    advance_days(&mut engine, 9);
    assert!(constructing(&engine, 10, 11), "第 14 日仍在施工");
    assert_eq!(count_def(&engine, "com_lv1"), 0);

    advance_days(&mut engine, 1);
    assert_eq!(count_def(&engine, "com_lv1"), 1);
    assert_eq!(count_def(&engine, "ind_lv1"), 1);
    let hud = engine.hud_snapshot();
    assert_eq!(hud.population, 0, "商业/工业不产生居民");
    assert_eq!(
        (hud.demand_r, hud.demand_c, hud.demand_i),
        (60, -12, -28),
        "落成后需求照公式：R 60、C −12、I −28"
    );
    assert_eq!(hud.unemployment_bp, 0, "没有劳动力时失业率为 0");

    engine.step_ticks(300 - engine.state().tick);
    assert_eq!(
        record_at(&engine, 0),
        (1, 1, 0, 1_080, 1_620, 42_100, -39_400),
        "第 1 月：住宅 ¥0、商业 ¥10.80、工业 ¥16.20、维护含电力设施 ¥421、净 −¥394.00"
    );
    assert_eq!(engine.hud_snapshot().last_month_net_cents, -39_400);
    assert_eq!(engine.state().treasury_cents, 4_045_600);

    advance_days(&mut engine, 30);
    assert_eq!(
        record_at(&engine, 1),
        (1, 2, 0, 2_160, 3_240, 42_100, -36_700),
        "第 2 月：商业 ¥21.60、工业 ¥32.40、维护含电力设施 ¥421、净 −¥367.00"
    );
    assert_eq!(engine.state().treasury_cents, 4_008_900);
}

/// 验收 3/5：商业税累加器整除后余数留存跨月，且入哈希、随存档往返。
#[test]
fn commercial_tax_remainder_carries_across_months_and_hashes() {
    let mut engine = engine();
    connect_standard_power(&mut engine);
    assert!(
        apply(&mut engine, road(10, 10, 14, 10)).ok,
        "5 格路 → 维护 ¥10/月"
    );
    assert!(apply(&mut engine, com(10, 11, 10, 11)).ok);
    // 燃煤电站和 1 格高压线共 805,000 分，另扣 5 格道路和 1 格商业区。
    assert_eq!(engine.state().treasury_cents, 4_140_000);

    // 商业第 15 日落成（tick 149 日结），计税从 tick 150 起；跑 37 Tick 后拆掉。
    advance_to_day(&mut engine, 15);
    engine.step_ticks(37);
    assert_eq!(engine.state().tick, 187);
    assert_eq!(engine.state().acc_tax_c, 37 * 8 * 3_000 * 9 * 100);

    assert!(apply(&mut engine, bulldoze(10, 11, 10, 11)).ok);
    assert_eq!(engine.hud_snapshot().demand_c, 20, "拆掉商业后需求实时回落");
    engine.step_ticks(300 - engine.state().tick);

    assert_eq!(
        record_at(&engine, 0),
        (1, 1, 0, 266, 0, 41_100, -40_834),
        "799,200,000 ÷ 3,000,000 = 266 分，余 1,200,000"
    );
    assert_eq!(engine.state().acc_tax_c, 1_200_000, "余数留存，不清零");
    assert_eq!(engine.state().treasury_cents, 4_099_166);

    // 余数仍不足 3,000,000，第 2 月商业税为 0，余数继续留存。
    advance_days(&mut engine, 30);
    assert_eq!(record_at(&engine, 1), (1, 2, 0, 0, 0, 41_100, -41_100));
    assert_eq!(engine.state().acc_tax_c, 1_200_000);
    assert_eq!(engine.state().treasury_cents, 4_058_066);

    // 哈希覆盖两个新累加器（整 3,000,000 的可见差值）。
    let hash = engine.compute_state_hash();
    for field in ["acc_tax_c", "acc_tax_i"] {
        let mut tampered = engine.state().clone();
        match field {
            "acc_tax_c" => tampered.acc_tax_c += 3_000_000,
            _ => tampered.acc_tax_i += 3_000_000,
        }
        let other = SimEngine::from_state(tampered).expect("恢复篡改态");
        assert_ne!(other.compute_state_hash(), hash, "{field} 必须计入状态哈希");
    }

    // 存档往返保留余数，继续推进哈希一致。
    let payload = sim_core::save::encode_state_payload(engine.state()).expect("编码存档");
    let restored =
        SimEngine::from_state(sim_core::save::decode_state_payload(&payload).expect("解码存档"))
            .expect("恢复存档");
    assert_eq!(restored.state().acc_tax_c, 1_200_000);
    assert_eq!(restored.compute_state_hash(), hash);
    let mut a = engine;
    let mut b = restored;
    advance_days(&mut a, 3);
    advance_days(&mut b, 3);
    assert_eq!(a.compute_state_hash(), b.compute_state_hash());
}

/// 验收 6：三类 PlaceZoneRect 全部生效，4×4 商业区一次扣 ¥800。
#[test]
fn three_zone_tools_charge_and_mark_tiles() {
    let mut engine = engine();
    let commercial = apply(&mut engine, com(10, 10, 13, 13));
    assert!(commercial.ok);
    assert_eq!(commercial.accepted_tiles.len(), 16);
    assert_eq!(commercial.total_cost_cents, 16 * ZONE_COST);
    assert_eq!(commercial.total_cost_cents, 80_000, "4×4 × ¥50 = ¥800");
    for x in 10..=13 {
        for y in 10..=13 {
            let tile = tile_at(&engine, x, y);
            assert_eq!(tile.occupancy, TileOccupancy::Zone);
            assert_eq!(tile.zone, Some(ZoneKind::Commercial));
        }
    }

    let industrial = apply(&mut engine, ind(20, 20, 23, 23));
    assert!(industrial.ok);
    assert_eq!(industrial.accepted_tiles.len(), 16);
    assert_eq!(industrial.total_cost_cents, 80_000);
    assert_eq!(engine.state().treasury_cents, 5_000_000 - 160_000);

    // 冲突格跳过：区划上不能铺路，道路上不能画商业区。
    let on_zone = apply(&mut engine, road(11, 11, 11, 11));
    assert!(on_zone.ok);
    assert!(on_zone.accepted_tiles.is_empty());
    assert_eq!(on_zone.rejected_tiles[0].reason, TileRejectReason::Occupied);
    assert_eq!(on_zone.total_cost_cents, 0);

    assert!(apply(&mut engine, road(30, 30, 30, 30)).ok);
    let on_road = apply(&mut engine, com(30, 30, 31, 31));
    assert!(on_road.ok);
    assert_eq!(on_road.accepted_tiles.len(), 3);
    assert_eq!(on_road.total_cost_cents, 15_000);
    assert_eq!(on_road.rejected_tiles.len(), 1);
    assert_eq!(on_road.rejected_tiles[0].reason, TileRejectReason::Occupied);
}

/// 验收 6：商业/工业区划的资金边界与住宅一致（¥50/格，不整条打折）。
#[test]
fn commercial_zone_funds_boundaries() {
    let base = engine();
    let mut short = with_treasury(&base, 50_000);
    let result = apply(&mut short, com(10, 10, 13, 13));
    assert!(!result.ok);
    assert_eq!(
        result.error,
        Some(CommandErrorCode::InsufficientFunds {
            needed_cents: 80_000,
            available_cents: 50_000,
        })
    );
    assert_eq!(short.state().treasury_cents, 50_000);
    assert_eq!(tile_at(&short, 10, 10).occupancy, TileOccupancy::Empty);

    let mut broke = with_treasury(&base, 0);
    let result = apply(&mut broke, ind(10, 10, 10, 10));
    assert_eq!(result.error, Some(CommandErrorCode::Bankrupt));
    assert_eq!(broke.state().treasury_cents, 0);

    let mut exactly = with_treasury(&base, 80_000);
    let result = apply(&mut exactly, ind(10, 10, 13, 13));
    assert!(result.ok, "恰好够钱应允许");
    assert_eq!(exactly.state().treasury_cents, 0);
}

/// 验收 6：拆商业/工业建筑后岗位与需求立刻回落，当月两税为 0、不退区划费。
#[test]
fn bulldoze_commercial_and_industrial_removes_jobs_and_taxes() {
    let mut engine = engine();
    connect_standard_power(&mut engine);
    assert!(apply(&mut engine, road(10, 10, 19, 10)).ok);
    assert!(apply(&mut engine, com(10, 11, 10, 11)).ok);
    assert!(apply(&mut engine, ind(12, 11, 12, 11)).ok);
    advance_days(&mut engine, 15);
    assert_eq!(demands(&engine), (60, -12, -28));

    let removed = apply(&mut engine, bulldoze(10, 11, 12, 11));
    assert!(removed.ok);
    assert_eq!(removed.total_cost_cents, 0, "区划与建筑不退费");
    assert_eq!(removed.accepted_tiles.len(), 2);
    assert_eq!(tile_at(&engine, 10, 11).occupancy, TileOccupancy::Empty);
    assert_eq!(tile_at(&engine, 12, 11).occupancy, TileOccupancy::Empty);
    assert_eq!(engine.hud_snapshot().population, 0);
    assert_eq!(
        demands(&engine),
        (40, 20, 20),
        "岗位清零后需求实时回到空城值，且不需再推进 Tick"
    );
    assert_eq!(engine.hud_snapshot().unemployment_bp, 0);

    engine.step_ticks(300 - engine.state().tick);
    assert_eq!(
        record_at(&engine, 0),
        (1, 1, 0, 0, 0, 42_100, -42_100),
        "落成当 Tick 不计税，拆掉后两税均为 0"
    );
    assert_eq!(engine.state().treasury_cents, 4_085_000 - 42_100);
}

/// 验收 1：失业率万分比整体 floor——4 栋住宅 + 1 商业 + 1 工业（L=24、岗位 20 → 1666bp）。
#[test]
fn unemployment_bp_is_floored_to_basis_points() {
    let mut engine = engine();
    connect_standard_power(&mut engine);
    assert!(apply(&mut engine, road(10, 10, 15, 10)).ok);
    assert!(apply(&mut engine, res(10, 9, 13, 9)).ok);
    assert!(apply(&mut engine, com(14, 9, 14, 9)).ok);
    assert!(apply(&mut engine, ind(15, 9, 15, 9)).ok);
    advance_days(&mut engine, 16);
    engine.step_ticks(1); // 第二批住宅供电后入住

    let hud = engine.hud_snapshot();
    assert_eq!(hud.population, 40);
    assert_eq!(hud.unemployment_bp, 1_666, "10,000×4÷24 = 1666.67 → 1666");
    assert_eq!(
        (hud.demand_r, hud.demand_c, hud.demand_i),
        (36, 28, 28),
        "R：40 + floor(100×−4/100)；C/I：20 + floor(100×2/25)"
    );
}

/// 验收 5：三类计时器、三累加器与月度表的确定性、回放与内存往返。
#[test]
fn three_class_city_is_deterministic_replayable_and_roundtrips() {
    let setup = |engine: &mut SimEngine| {
        connect_standard_power(engine);
        assert!(apply(engine, road(10, 10, 29, 10)).ok);
        assert!(apply(engine, res(10, 9, 19, 9)).ok);
        assert!(apply(engine, com(10, 11, 14, 11)).ok);
        assert!(apply(engine, ind(15, 11, 19, 11)).ok);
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
    assert!(count_def(&a, "com_lv1") > 0 && count_def(&a, "ind_lv1") > 0);
    let hash_after_day_60 = a.compute_state_hash();

    // 施工第 7 日（三类都在施工中）存档往返，计时器与累计值不丢。
    let mut mid = engine();
    setup(&mut mid);
    advance_days(&mut mid, 7);
    let encoded = serde_json::to_vec(mid.state()).expect("序列化");
    let decoded: sim_core::SimState = serde_json::from_slice(&encoded).expect("反序列化");
    let mut restored = SimEngine::from_state(decoded).expect("恢复");
    assert_eq!(restored.compute_state_hash(), mid.compute_state_hash());
    for day in 8..=60 {
        mid.step_ticks(10);
        restored.step_ticks(10);
        assert_eq!(
            mid.compute_state_hash(),
            restored.compute_state_hash(),
            "存档恢复后第 {day} 日哈希"
        );
    }
    assert_eq!(mid.compute_state_hash(), hash_after_day_60);

    // 回放流含电站、高压线、铺路与三条区划，两次回放 60 日终态与直跑一致。
    let stream = a.export_replay().to_vec();
    assert_eq!(
        stream.len(),
        6,
        "电站 + 高压线 + 铺路 + 商业/工业/住宅三条区划"
    );
    let mut r1 = SimEngine::replay_from_seed(SEED, CITY, &stream).expect("回放 1");
    let mut r2 = SimEngine::replay_from_seed(SEED, CITY, &stream).expect("回放 2");
    r1.step_ticks(600);
    r2.step_ticks(600);
    assert_eq!(r1.compute_state_hash(), hash_after_day_60);
    assert_eq!(r1.compute_state_hash(), r2.compute_state_hash());

    // 三类各拆 1 格后继续 10 日，两引擎仍同步。
    for engine in [&mut a, &mut b] {
        assert!(apply(engine, bulldoze(10, 9, 10, 9)).ok);
        assert!(apply(engine, bulldoze(10, 11, 10, 11)).ok);
        assert!(apply(engine, bulldoze(15, 11, 15, 11)).ok);
    }
    assert_eq!(a.compute_state_hash(), b.compute_state_hash());
    let hud = a.hud_snapshot();
    assert_eq!(hud.population, count_def(&a, "res_lv1") as u32 * 10);
    for day in 61..=70 {
        a.step_ticks(10);
        b.step_ticks(10);
        assert_eq!(
            a.compute_state_hash(),
            b.compute_state_hash(),
            "拆除后第 {day} 日哈希"
        );
    }
}
