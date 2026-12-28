//! v0.0.0.4 月结计税、月度表与国库可为负（P0-08）后端自持用例。
//!
//! 对应验收单 `.worktrees/pm-0004/docs/iterations/v0.0.0.4.md` §2.3 第 1 条与
//! 接口确认 `docs/ipc-v0.0.0.4.md` §2.1 / §4 / §5 的边界数字。测试工程师另有
//! 独立用例 `v0004_acceptance.rs`，本文件是后端回归基线。

mod common;

use common::{coal_plant, water_tower};
use sim_core::save::{decode_state_payload, encode_state_payload};
use sim_core::SimEngine;
use sim_protocol::types::{BendDirection, CommandErrorCode, SimCommand, TileCoord, ZoneKind};

const SEED: [u8; 32] = [0x74; 32];
const CITY: &str = "city-v0004-backend";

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

fn build_100_residents_city(engine: &mut SimEngine) {
    assert!(engine.apply_command(coal_plant(5, 8)).0.ok);
    assert!(engine.apply_command(road(5, 10, 54, 10)).0.ok, "50 格直路");
    assert!(engine.apply_command(water_tower(55, 10)).0.ok);
    assert!(
        engine.apply_command(zone(5, 11, 14, 11)).0.ok,
        "10 格住宅区"
    );
    engine.step_ticks(191); // 第 19 次日结后水电接通入住
    assert_eq!(engine.state().population, 100);
}

#[test]
fn month_one_and_two_taxes_match_acceptance_numbers() {
    let mut e = engine();
    build_100_residents_city(&mut e);
    assert_eq!(e.state().treasury_cents, 3_450_000);

    // 第 1 个月（E1 关闭后每日开工 2 格）：13,000 居民·Tick → 税 ¥78.00、维护 ¥600、净 −¥522.00。
    e.step_ticks(109);
    assert_eq!(e.state().tick, 300);
    let r0 = &e.state().monthly_records[0];
    assert_eq!((r0.year, r0.month), (1, 1), "第 1 个月记录为第 1 年 1 月");
    assert_eq!(
        (r0.residential_tax_cents, r0.road_upkeep_cents, r0.net_cents),
        (7_800, 60_000, -52_200)
    );
    assert_eq!(e.hud_snapshot().last_month_net_cents, -52_200);
    assert_eq!(e.state().treasury_cents, 3_497_800); // 记账后另发 MS1 奖励。

    // 第 2 个月：整月 100 人 → 税 ¥180、维护 ¥600、净 −¥420。
    e.step_ticks(300);
    let r1 = &e.state().monthly_records[1];
    assert_eq!((r1.year, r1.month), (1, 2));
    assert_eq!(
        (r1.residential_tax_cents, r1.road_upkeep_cents, r1.net_cents),
        (18_000, 60_000, -42_000)
    );
    assert_eq!(e.state().treasury_cents, 3_455_800);
}

#[test]
fn month_close_keeps_tax_remainder_then_divides_exactly() {
    // 13,000 居民·Tick 的 acc_R = 13,000·2,000·9·100 = 23,400,000,000，除 3,000,000 得 7,800 整，
    // 余数为 0；但月结后的后续 Tick 会继续累加，月结只把当月整除部分结掉、余数留存（sim-rules §7.3）。
    let mut e = engine();
    build_100_residents_city(&mut e);
    e.step_ticks(300 - e.state().tick);
    assert_eq!(e.state().monthly_records[0].residential_tax_cents, 7_800);
    assert_eq!(e.state().acc_tax_r, 0);
    e.step_ticks(1);
    assert_eq!(e.state().acc_tax_r, 100 * 2_000 * 9 * 100);
}

#[test]
fn one_tick_road_leaves_twenty_thousand_remainder() {
    let mut e = engine();
    assert!(e.apply_command(road(20, 20, 20, 20)).0.ok);
    e.step_ticks(1);
    assert!(
        e.apply_command(SimCommand::BulldozeRect {
            start: TileCoord { x: 20, y: 20 },
            end: TileCoord { x: 20, y: 20 },
        })
        .0
        .ok
    );
    e.step_ticks(299);

    assert_eq!(e.state().acc_upkeep, 20_000, "余数 20,000 留下月");
    assert_eq!(e.state().monthly_records[0].road_upkeep_cents, 0);
    assert_eq!(e.state().monthly_records[0].net_cents, 0);

    let hash = e.compute_state_hash();
    let payload = encode_state_payload(e.state()).unwrap();
    let restored = SimEngine::from_state(decode_state_payload(&payload).unwrap()).unwrap();
    assert_eq!(restored.state().acc_upkeep, 20_000, "余数随状态往返");
    assert_eq!(restored.compute_state_hash(), hash);
}

#[test]
fn monthly_records_keep_latest_twelve() {
    let mut e = engine();
    e.step_ticks(13 * 300);
    let records = &e.state().monthly_records;
    assert_eq!(records.len(), 12);
    assert_eq!((records[0].year, records[0].month), (1, 2), "第 1 月被挤出");
    assert_eq!((records[11].year, records[11].month), (2, 1));
}

#[test]
fn negative_treasury_rejects_build_but_allows_bulldoze() {
    let mut e = engine();
    for y in 10..=17 {
        assert!(e.apply_command(road(0, y, 61, y)).0.ok);
    }
    assert!(e.apply_command(road(0, 18, 2, 18)).0.ok);
    assert_eq!(e.state().treasury_cents, 10_000);

    e.step_ticks(300);
    assert_eq!(e.state().monthly_records[0].road_upkeep_cents, 99_800);
    assert_eq!(e.state().treasury_cents, -89_800);

    assert_eq!(
        e.apply_command(road(10, 20, 10, 20)).0.error,
        Some(CommandErrorCode::Bankrupt)
    );
    assert_eq!(
        e.apply_command(zone(11, 20, 11, 20)).0.error,
        Some(CommandErrorCode::Bankrupt)
    );
    let refund = e.apply_command(SimCommand::BulldozeRect {
        start: TileCoord { x: 0, y: 10 },
        end: TileCoord { x: 9, y: 10 },
    });
    assert!(refund.0.ok);
    assert_eq!(refund.0.total_cost_cents, -30_000);
    assert_eq!(e.state().treasury_cents, -59_800);
}

#[test]
fn replay_across_two_months_matches_hash() {
    // 同一命令流（电站、铺路、水塔、画区都发生在 tick 0）跑两遍，逐 Tick 哈希一致；再跨两个月月结，
    // 每个月结 Tick 上的哈希与一次性长跑一致（回放确定性，D-T-27、`docs/ipc-v0.0.1.0.md` §5）。
    let mut a = engine();
    build_100_residents_city(&mut a);
    a.step_ticks(600);

    let entries = a.export_replay().to_vec();
    assert_eq!(entries.len(), 4);
    let mut fresh = engine();
    build_100_residents_city(&mut fresh);
    let mut r = SimEngine::replay_from_seed(SEED, CITY, &entries).unwrap();
    // 回放与刚满 100 人的城市对齐，再逐 Tick 比对两个整月。
    r.step_ticks(fresh.state().tick);
    assert_eq!(r.state().tick, fresh.state().tick);
    for _ in 0..600 {
        r.step_ticks(1);
        fresh.step_ticks(1);
        assert_eq!(
            r.compute_state_hash(),
            fresh.compute_state_hash(),
            "第 {} Tick",
            fresh.state().tick
        );
    }
    assert_eq!(r.compute_state_hash(), a.compute_state_hash());
}
