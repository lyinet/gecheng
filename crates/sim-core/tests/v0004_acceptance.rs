//! 格城 v0.0.0.4 验收用例（测试工程师，内核层）。
//!
//! 对应验收单 §2.3 第 1、4、5 条的内核部分，由燃煤电站和水塔接入 50 格道路。
//! - 第 1 个月按运转 Tick 计税（每日开工 2 格，13,000 居民·Tick → ¥78）、维护 ¥600、净 −¥522；
//! - 第 2 个月整月 100 人：税 ¥180、维护 ¥600、净 −¥420；
//! - tick 150 铺 1 格路当月维护 ¥1.00；一格路只存活 1 个 Tick 时当月维护 0 分、余数 20,000 留存；
//! - 月度表滚动保留最近 12 个月；
//! - 国库可为负：铺 499 格路 → 月结 −¥898 → 建造 Bankrupt → 拆 10 格返 ¥300 → −¥598；
//! - 跨 2 个月回放一致、内存往返覆盖累加器余数与月度表。
//!
//! 产品验收单：`.worktrees/pm-0004/docs/iterations/v0.0.0.4.md` §2.3；
//! 接口确认：`.worktrees/arch-0004/docs/ipc-v0.0.0.4.md` §2、§4、§5 与 `docs/ipc-v0.0.1.0.md` §2.2/§3。
//!
//! 第 2 条「月中暂停」在壳层假时钟用例 `apps/desktop/src-tauri/tests/v0004_shell.rs`。

mod common;

use common::{coal_plant, water_tower};
use sim_core::save::{decode_state_payload, encode_state_payload};
use sim_core::SimEngine;
use sim_protocol::types::{
    BendDirection, CommandErrorCode, CommandResult, SimCommand, TileCoord, ZoneKind,
};

const SEED: [u8; 32] = [0x74; 32];
const CITY: &str = "city-v0004-acceptance";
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

fn apply(engine: &mut SimEngine, cmd: SimCommand) -> CommandResult {
    engine.apply_command(cmd).0
}

fn tile_at(engine: &SimEngine, x: i32, y: i32) -> &sim_protocol::types::TileSnapshot {
    &engine.state().tiles[(y as usize) * 64 + x as usize]
}

/// 验收 1 的城市：50 格直路 + 路边 10 格住宅区，合计 ¥5,500，国库 ¥44,500。
fn build_item1_city(engine: &mut SimEngine) {
    let plant = apply(engine, coal_plant(5, 8));
    assert!(plant.ok);
    assert_eq!(plant.total_cost_cents, 800_000);
    let roads = apply(engine, road(5, 10, 54, 10));
    assert!(roads.ok, "50 格路应铺成功：{:?}", roads.error);
    assert_eq!(roads.total_cost_cents, 50 * ROAD_COST);
    let tower = apply(engine, water_tower(55, 10));
    assert!(tower.ok);
    assert_eq!(tower.total_cost_cents, 200_000);

    let zones = apply(engine, zone(5, 11, 14, 11));
    assert!(zones.ok, "10 格住宅区应画成功：{:?}", zones.error);
    assert_eq!(zones.total_cost_cents, 10 * ZONE_COST);

    assert_eq!(engine.state().treasury_cents, 3_450_000, "国库 ¥34,500");
}

fn record_at(engine: &SimEngine, index: usize) -> (u32, u8, i64, i64, i64, i64, i64) {
    let r = &engine.state().monthly_records[index];
    (
        r.year,
        r.month,
        r.residential_tax_cents,
        r.commercial_tax_cents,
        r.industrial_tax_cents,
        r.road_upkeep_cents,
        r.net_cents,
    )
}

#[test]
fn item1_first_month_and_second_month_tax() {
    let mut engine = engine();
    build_item1_city(&mut engine);

    // 第 19 次日结最后两栋落成，下一 Tick 水电接通后入住。
    engine.step_ticks(190);
    assert_eq!(engine.state().population, 80);
    for x in 5..=14 {
        assert!(
            tile_at(&engine, x, 11).building_id.is_some(),
            "({x},11) 应已落成"
        );
    }

    engine.step_ticks(1);
    assert_eq!(engine.state().population, 100);

    // 第 1 个月末（tick 299）：按运转 Tick 计税，13,000 居民·Tick → ¥78.00。
    engine.step_ticks(109);
    assert_eq!(engine.state().tick, 300);
    assert_eq!(engine.state().monthly_records.len(), 1);
    assert_eq!(
        record_at(&engine, 0),
        (1, 1, 7_800, 0, 0, 60_000, -52_200),
        "第 1 个月：住宅税 ¥78.00、商业/工业 ¥0、维护 ¥600、净 −¥522.00"
    );
    assert_eq!(engine.hud_snapshot().last_month_net_cents, -52_200);
    assert_eq!(engine.state().treasury_cents, 3_397_800, "国库 ¥33,978.00");

    // 第 2 个月整月 100 人、50 格路：税 ¥180、维护 ¥600、净 −¥420。
    engine.step_ticks(300);
    assert_eq!(engine.state().tick, 600);
    assert_eq!(engine.state().monthly_records.len(), 2);
    assert_eq!(
        record_at(&engine, 1),
        (1, 2, 18_000, 0, 0, 60_000, -42_000),
        "第 2 个月：住宅税 ¥180、维护 ¥600、净 −¥420"
    );
    assert_eq!(engine.hud_snapshot().last_month_net_cents, -42_000);
    assert_eq!(engine.state().treasury_cents, 3_355_800, "国库 ¥33,558.00");
    assert_eq!(engine.state().population, 100);
}

#[test]
fn item1_tick_150_extra_road_charges_one_yuan() {
    let mut engine = engine();

    // 前 150 个 Tick 没有任何道路；tick 150 在位 150 铺 1 格路，当 Tick 起计维护。
    engine.step_ticks(150);
    let placed = apply(&mut engine, road(20, 20, 20, 20));
    assert!(placed.ok);
    engine.step_ticks(150);

    assert_eq!(engine.state().tick, 300);
    assert_eq!(
        engine.state().monthly_records.len(),
        1,
        "第 1 个月应有一条记录"
    );
    assert_eq!(
        record_at(&engine, 0),
        (1, 1, 0, 0, 0, 100, -100),
        "1 格路计 150 个 Tick：维护 ¥1.00"
    );
    assert_eq!(engine.state().treasury_cents, 4_989_900, "国库 ¥49,899");
}

#[test]
fn item1_one_tick_road_leaves_remainder_and_roundtrips() {
    let mut engine = engine();

    // 一格路只存在 1 个 Tick：tick 0 铺、tick 1 拆，当月维护 0 分，余数 20,000 留存。
    assert!(apply(&mut engine, road(20, 20, 20, 20)).ok);
    engine.step_ticks(1);
    let removed = apply(&mut engine, bulldoze(20, 20, 20, 20));
    assert!(removed.ok);
    engine.step_ticks(299);

    assert_eq!(engine.state().acc_upkeep, 20_000, "余数 20,000 留到下月");
    assert_eq!(
        record_at(&engine, 0),
        (1, 1, 0, 0, 0, 0, 0),
        "当月维护 0 分"
    );

    let hash = engine.compute_state_hash();
    let payload = encode_state_payload(engine.state()).expect("编码状态");
    let decoded = decode_state_payload(&payload).expect("解码状态");
    let restored = SimEngine::from_state(decoded).expect("恢复引擎");
    assert_eq!(restored.state().acc_upkeep, 20_000, "余数随状态往返");
    assert_eq!(restored.compute_state_hash(), hash, "往返后状态哈希不变");
}

#[test]
fn monthly_table_keeps_latest_twelve_months() {
    let mut engine = engine();
    engine.step_ticks(13 * 300);

    let records = &engine.state().monthly_records;
    assert_eq!(records.len(), 12, "最多保留 12 行");
    assert_eq!(
        (records[0].year, records[0].month),
        (1, 2),
        "最早一行是第 1 年 2 月（第 1 个月被挤掉）"
    );
    assert_eq!(
        (records[11].year, records[11].month),
        (2, 1),
        "最新一行是第 2 年 1 月"
    );
    assert_eq!(engine.state().treasury_cents, 5_000_000, "无税无路国库不变");
}

#[test]
fn negative_treasury_blocks_building_but_not_bulldoze() {
    let mut engine = engine();

    // 499 格路：8 行 × 62 格 + 3 格，花费 ¥49,900，国库只剩 ¥100。
    for y in 10..=17 {
        let result = apply(&mut engine, road(0, y, 61, y));
        assert!(result.ok, "第 {y} 行道路应铺成功：{:?}", result.error);
    }
    let tail = apply(&mut engine, road(0, 18, 2, 18));
    assert!(tail.ok);
    assert_eq!(engine.state().treasury_cents, 10_000, "国库 ¥100");

    // 第 1 个月维护 499 × ¥2 = ¥998，国库 −¥898。
    engine.step_ticks(300);
    assert_eq!(
        engine.state().monthly_records.len(),
        1,
        "第 1 个月应有一条记录"
    );
    assert_eq!(
        record_at(&engine, 0),
        (1, 1, 0, 0, 0, 99_800, -99_800),
        "月结维护 ¥998"
    );
    assert_eq!(engine.state().treasury_cents, -89_800, "国库 −¥898");

    // 负国库：铺路、画区一律 Bankrupt；拆除照常并返还 30%。
    let road_rejected = apply(&mut engine, road(10, 20, 10, 20));
    assert_eq!(road_rejected.error, Some(CommandErrorCode::Bankrupt));
    let zone_rejected = apply(&mut engine, zone(11, 20, 11, 20));
    assert_eq!(zone_rejected.error, Some(CommandErrorCode::Bankrupt));
    assert_eq!(engine.state().treasury_cents, -89_800, "被拒指令不改国库");

    let refund = apply(&mut engine, bulldoze(0, 10, 9, 10));
    assert!(refund.ok, "拆除不查国库：{:?}", refund.error);
    assert_eq!(refund.total_cost_cents, -30_000, "10 格路返还 ¥300");
    assert_eq!(engine.state().treasury_cents, -59_800, "国库 −¥598");
}

#[test]
fn replay_across_two_month_closes_is_deterministic() {
    let mut original = engine();
    build_item1_city(&mut original);

    original.step_ticks(300);
    let hash_after_month1 = original.compute_state_hash();
    original.step_ticks(300);
    let hash_after_month2 = original.compute_state_hash();

    let entries = original.export_replay().to_vec();
    let mut replay = SimEngine::replay_from_seed(SEED, CITY, &entries).expect("回放初始化");
    replay.step_ticks(300);
    assert_eq!(
        replay.compute_state_hash(),
        hash_after_month1,
        "第 1 个月月结后的状态哈希一致"
    );
    replay.step_ticks(300);
    assert_eq!(
        replay.compute_state_hash(),
        hash_after_month2,
        "第 2 个月月结后的状态哈希一致"
    );
    assert_eq!(
        replay.state().monthly_records,
        original.state().monthly_records,
        "回放重演月度表"
    );
}

#[test]
fn memory_roundtrip_keeps_accumulators_and_monthly_records() {
    let mut engine = engine();
    build_item1_city(&mut engine);

    // 多铺一格路、下一 Tick 拆掉，让维护累加器留下 20,000 余数。
    assert!(apply(&mut engine, road(20, 20, 20, 20)).ok);
    engine.step_ticks(1);
    assert!(apply(&mut engine, bulldoze(20, 20, 20, 20)).ok);
    engine.step_ticks(599);

    assert_eq!(engine.state().tick, 600);
    assert_eq!(engine.state().acc_upkeep, 20_000, "月结后余数继续留存");
    assert_eq!(engine.state().monthly_records.len(), 2, "月度表 2 行");

    let hash = engine.compute_state_hash();
    let payload = encode_state_payload(engine.state()).expect("编码状态");
    let decoded = decode_state_payload(&payload).expect("解码状态");
    assert_eq!(decoded.acc_upkeep, 20_000, "累加器余数随状态往返");
    assert_eq!(decoded.monthly_records, engine.state().monthly_records);

    let restored = SimEngine::from_state(decoded).expect("恢复引擎");
    assert_eq!(restored.compute_state_hash(), hash, "往返后哈希不变");
}
