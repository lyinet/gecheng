//! P0-14 / P0-15：分类税率、拨款、赤字预警、破产限制与紧急援助（sim-rules §7、§15）。
mod common;

use common::{coal_plant, water_tower};
use sim_core::{clock::TICKS_PER_MONTH, save, SimEngine};
use sim_protocol::types::{
    BendDirection::HorizontalFirst, CommandErrorCode, ReplayEntry, SimCommand, TileCoord, ZoneKind,
};

const SEED: [u8; 32] = [0x40; 32];
const CITY: &str = "finance";

fn fresh() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).unwrap()
}

fn with_treasury(cents: i64) -> SimEngine {
    let mut state = fresh().state().clone();
    state.treasury_cents = cents;
    SimEngine::from_state(state).unwrap()
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: HorizontalFirst,
    }
}

fn remove(start: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect { start, end: start }
}

fn taxes(r: Option<u8>, c: Option<u8>, i: Option<u8>) -> SimCommand {
    SimCommand::SetTaxRates { r, c, i }
}

fn budget(power: Option<u8>, water: Option<u8>) -> SimCommand {
    SimCommand::SetBudget { power, water }
}

fn apply(engine: &mut SimEngine, command: SimCommand) {
    let (result, _) = engine.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn reject(engine: &mut SimEngine, command: SimCommand) -> CommandErrorCode {
    // 拒绝也要登记指令流水和回放条目，除此之外整个城市状态应保持不变。
    let mut expected = engine.state().clone();
    expected.command_seq += 1;
    expected.replay_log.push(ReplayEntry {
        tick: expected.tick,
        command_seq: expected.command_seq,
        command: command.clone(),
    });
    let seq = engine.state_seq();
    let (result, dirty) = engine.apply_command(command);
    assert!(!result.ok && dirty.is_empty(), "{result:?}");
    assert_eq!(result.state_seq, seq);
    assert_eq!(engine.state_seq(), seq);
    assert!(engine.state() == &expected, "拒绝指令改变了模拟状态");
    result.error.unwrap()
}

#[test]
fn coal_budget_scales_a_full_month_of_upkeep_and_generation() {
    for (power, upkeep, supply) in [(100, 40_000, 1_000), (60, 24_000, 600)] {
        let mut e = fresh();
        apply(&mut e, coal_plant(0, 0));
        apply(&mut e, budget(Some(power), None));
        let balance = e.state().treasury_cents;
        e.step_ticks(TICKS_PER_MONTH);
        let month = &e.state().monthly_records[0];
        assert_eq!(month.road_upkeep_cents, upkeep);
        assert_eq!(month.net_cents, -upkeep);
        assert_eq!(e.state().treasury_cents, balance - upkeep);
        assert_eq!(e.hud_snapshot().power_supply, supply);
    }
}

#[test]
fn one_budget_command_scales_power_and_water_independently_at_k3() {
    let mut e = fresh();
    apply(&mut e, coal_plant(0, 0));
    apply(&mut e, water_tower(2, 0));
    apply(&mut e, road(at(2, 1), at(2, 1)));
    for (power, water, expected) in [
        (100, 100, (1_000, 600)),
        (60, 25, (600, 150)),
        (0, 0, (0, 0)),
        (35, 80, (350, 480)),
    ] {
        apply(&mut e, budget(Some(power), Some(water)));
        e.step_ticks(1);
        let hud = e.hud_snapshot();
        assert_eq!((hud.power_supply, hud.water_supply), expected);
    }
}

fn residential_city() -> SimEngine {
    let mut e = fresh();
    apply(&mut e, coal_plant(5, 8));
    apply(&mut e, road(at(5, 10), at(14, 10)));
    apply(&mut e, water_tower(15, 10));
    apply(
        &mut e,
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: at(5, 11),
            end: at(14, 11),
        },
    );
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().population, 100);
    assert_eq!(e.state().acc_tax_r, 0);
    e
}

#[test]
fn mid_month_tax_change_only_applies_to_remaining_ticks() {
    let city = residential_city();
    let monthly_tax = |first, second| {
        let mut e = SimEngine::from_state(city.state().clone()).unwrap();
        apply(&mut e, taxes(Some(first), None, None));
        e.step_ticks(TICKS_PER_MONTH / 2);
        let accrued = 150 * 100 * 2_000 * i64::from(first) * 100;
        assert_eq!(e.state().acc_tax_r, accrued);
        apply(&mut e, taxes(Some(second), None, None));
        assert_eq!(e.state().acc_tax_r, accrued);
        e.step_ticks(TICKS_PER_MONTH / 2);
        e.state().monthly_records[1].residential_tax_cents
    };
    let (low, split, high) = (monthly_tax(9, 9), monthly_tax(9, 12), monthly_tax(12, 12));
    assert_eq!((low, split, high), (18_000, 21_000, 24_000));
    assert_eq!(split, (low + high) / 2);
}

#[test]
fn finance_hud_publishes_current_settings_without_a_tick() {
    let mut e = fresh();
    let initial = e.hud_snapshot();
    assert_eq!((initial.tax_r, initial.tax_c, initial.tax_i), (9, 9, 9));
    assert_eq!((initial.budget_power, initial.budget_water), (100, 100));
    assert!(!initial.deficit_warning && !initial.is_bankrupt);
    assert!(!initial.emergency_aid_available && !initial.emergency_aid_claimed);

    apply(&mut e, taxes(Some(12), None, Some(0)));
    apply(&mut e, budget(Some(60), Some(75)));
    let hud = e.hud_snapshot();
    assert_eq!(hud.tick, initial.tick);
    assert_eq!((hud.tax_r, hud.tax_c, hud.tax_i), (12, 9, 0));
    assert_eq!((hud.budget_power, hud.budget_water), (60, 75));
    assert_eq!(e.full_snapshot("test").hud, hud);
    assert_eq!(e.build_state_frame(Vec::new()).hud, hud);
}

#[test]
fn tax_and_budget_bounds_partial_updates_and_no_ops_are_atomic() {
    let mut e = fresh();
    apply(&mut e, taxes(Some(0), Some(20), Some(0)));
    apply(&mut e, taxes(None, None, Some(20)));
    apply(&mut e, budget(Some(0), Some(0)));
    apply(&mut e, budget(None, Some(100)));
    let s = e.state();
    assert_eq!((s.tax_r, s.tax_c, s.tax_i), (0, 20, 20));
    assert_eq!((s.budget_power, s.budget_water), (0, 100));

    apply(&mut e, taxes(Some(20), Some(0), None));
    apply(&mut e, budget(Some(100), None));
    e.step_ticks(1);
    let s = e.state();
    assert_eq!((s.tax_r, s.tax_c, s.tax_i), (20, 0, 20));
    assert_eq!((s.budget_power, s.budget_water), (100, 100));

    let seq = e.state_seq();
    for command in [
        taxes(Some(20), Some(0), Some(20)),
        taxes(None, None, None),
        budget(Some(100), Some(100)),
        budget(None, None),
    ] {
        apply(&mut e, command);
        assert_eq!(e.state_seq(), seq);
    }
    for command in [
        taxes(Some(21), Some(9), None),
        taxes(Some(9), Some(21), None),
        taxes(Some(9), None, Some(21)),
        budget(Some(101), Some(0)),
        budget(Some(0), Some(101)),
    ] {
        assert!(matches!(
            reject(&mut e, command),
            CommandErrorCode::InvalidArgument { .. }
        ));
    }
}

#[test]
fn zero_and_negative_treasury_block_paid_construction_but_allow_recovery() {
    let pos = at(0, 0);
    let empty = at(2, 0);
    for (ticks, balance) in [(0, 0), (TICKS_PER_MONTH, -200)] {
        let mut e = with_treasury(10_000);
        apply(&mut e, road(pos, pos));
        e.step_ticks(ticks);
        assert_eq!(e.state().treasury_cents, balance);
        assert!(e.is_bankrupt() && e.deficit_warning());
        for command in [
            road(empty, empty),
            SimCommand::PlacePowerLinePath {
                start: empty,
                end: empty,
                bend: HorizontalFirst,
            },
            SimCommand::PlaceZoneRect {
                zone: ZoneKind::Residential,
                start: empty,
                end: empty,
            },
            coal_plant(2, 0),
            water_tower(2, 0),
        ] {
            assert_eq!(reject(&mut e, command), CommandErrorCode::Bankrupt);
        }
        apply(&mut e, taxes(Some(12), None, None));
        apply(&mut e, budget(Some(60), Some(70)));
        assert_eq!(e.state().tax_r, 12);
        assert_eq!((e.state().budget_power, e.state().budget_water), (60, 70));
        apply(&mut e, remove(pos));
        assert_eq!(e.state().treasury_cents, balance + 3_000);
        assert!(!e.is_bankrupt());
        assert!(matches!(
            reject(&mut e, road(pos, pos)),
            CommandErrorCode::InsufficientFunds { .. }
        ));
    }
}

#[test]
fn treasury_warning_is_strict_and_immediate_before_first_month_close() {
    assert!(!with_treasury(200_000).deficit_warning());
    let mut e = with_treasury(209_999);
    e.step_ticks(150);
    assert!(!e.deficit_warning());
    apply(&mut e, road(at(0, 0), at(0, 0)));
    assert_eq!(e.state().treasury_cents, 199_999);
    assert!(e.deficit_warning());
    assert!(e.state().monthly_records.is_empty());
    apply(&mut e, remove(at(0, 0)));
    assert!(!e.deficit_warning());
    assert!(!e.state().deficit_warning_held);
}

#[test]
fn second_loss_triggers_at_month_close_across_the_twelve_record_limit() {
    let mut e = fresh();
    e.step_ticks(11 * TICKS_PER_MONTH);
    apply(&mut e, road(at(0, 0), at(0, 0)));
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().last_month_net_cents, -200);
    assert!(!e.deficit_warning());
    e.step_ticks(TICKS_PER_MONTH - 1);
    assert!(!e.deficit_warning());
    e.step_ticks(1);
    assert_eq!(e.state().monthly_records.len(), 12);
    assert_eq!(e.state().last_month_net_cents, -200);
    assert!(e.state().treasury_cents >= 200_000);
    assert!(e.deficit_warning());
    let hud = e.hud_snapshot();
    assert!(hud.deficit_warning && !hud.is_bankrupt);
    assert_eq!(hud.monthly_records, e.state().monthly_records);
    assert_eq!(hud.monthly_records[0].month, 2);
    let last = hud.monthly_records.last().unwrap();
    assert_eq!((last.year, last.month), (2, 1));
    assert_eq!(last.net_cents, hud.last_month_net_cents);
    let payload = save::encode_state_payload(e.state()).unwrap();
    let restored = SimEngine::from_state(save::decode_state_payload(&payload).unwrap()).unwrap();
    assert!(restored.deficit_warning());
    assert_eq!(restored.compute_state_hash(), e.compute_state_hash());
}

#[test]
fn break_even_and_profit_both_interrupt_losses_and_clear_an_active_warning() {
    let city = residential_city();
    assert!(city.state().last_month_net_cents < 0);
    assert!(!city.deficit_warning());
    // 住宅税 18,000 分，十格道路维护 2,000 分，水电拨款控制剩余维护费。
    for (power, water, net) in [(35, 20, 0), (10, 10, 11_000)] {
        let mut e = SimEngine::from_state(city.state().clone()).unwrap();
        for (p, w, expected_net, warning) in [
            (power, water, net, false),
            (100, 100, -34_000, false),
            (100, 100, -34_000, true),
            (power, water, net, false),
        ] {
            apply(&mut e, budget(Some(p), Some(w)));
            e.step_ticks(TICKS_PER_MONTH);
            assert_eq!(e.state().last_month_net_cents, expected_net);
            assert_eq!(e.deficit_warning(), warning);
        }
    }
}

#[test]
fn break_even_alone_does_not_clear_low_cash_until_refund_reaches_threshold() {
    let mut e = fresh();
    for x in (0..12).step_by(2) {
        apply(&mut e, coal_plant(x, 0));
    }
    assert_eq!(e.state().treasury_cents, 200_000);
    assert!(!e.deficit_warning());
    e.step_ticks(TICKS_PER_MONTH);
    assert!(e.is_bankrupt() && e.deficit_warning());
    apply(&mut e, budget(Some(0), None));
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().last_month_net_cents, 0);
    assert!(e.deficit_warning());
    assert!(!e.state().deficit_warning_held);
    apply(&mut e, remove(at(0, 0)));
    assert_eq!(e.state().treasury_cents, 200_000);
    assert!(!e.is_bankrupt() && !e.deficit_warning());
    assert!(!e.state().deficit_warning_held);
}

#[test]
fn loading_discards_stale_hold_without_losing_a_low_cash_warning() {
    for balance in [200_000, 199_999] {
        let mut e = with_treasury(balance);
        e.step_ticks(TICKS_PER_MONTH);
        assert_eq!(e.state().last_month_net_cents, 0);
        let mut stale = e.state().clone();
        stale.deficit_warning_held = true;
        let loaded = SimEngine::from_state(stale).unwrap();
        assert_eq!(loaded.deficit_warning(), balance < 200_000);
        assert!(!loaded.state().deficit_warning_held);
        assert_eq!(loaded.compute_state_hash(), e.compute_state_hash());
    }
}

#[test]
fn repeated_refunds_and_partial_construction_keep_warning_until_losses_end() {
    let mut e = with_treasury(238_600);
    apply(&mut e, road(at(0, 0), at(2, 0)));
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().last_month_net_cents, -600);
    assert!(!e.deficit_warning());
    let pos = at(3, 0);
    apply(&mut e, road(pos, pos));
    apply(&mut e, remove(pos));
    assert_eq!(e.state().treasury_cents, 201_000);
    assert!(e.deficit_warning() && e.state().deficit_warning_held);
    assert!(matches!(
        reject(&mut e, coal_plant(5, 0)),
        CommandErrorCode::InsufficientFunds { .. }
    ));

    // 已铺的首格被跳过，实际扣一格路费。此时余额本身足以触发预警。
    let (result, _) = e.apply_command(road(at(2, 0), pos));
    assert!(result.ok);
    assert_eq!(result.accepted_tiles, [3]);
    assert_eq!(result.rejected_tiles.len(), 1);
    assert_eq!(e.state().treasury_cents, 191_000);
    assert!(e.deficit_warning() && !e.state().deficit_warning_held);
    apply(
        &mut e,
        SimCommand::BulldozeRect {
            start: at(1, 0),
            end: pos,
        },
    );
    assert_eq!(e.state().treasury_cents, 200_000);
    assert!(e.deficit_warning() && e.state().deficit_warning_held);

    // 连亏两月后，退款即使补足国库，月报仍触发预警，不再需要保留位。
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().last_month_net_cents, -200);
    assert!(e.deficit_warning() && !e.state().deficit_warning_held);
    apply(&mut e, remove(at(0, 0)));
    assert_eq!(e.state().treasury_cents, 202_800);
    assert!(e.deficit_warning() && !e.state().deficit_warning_held);
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().last_month_net_cents, 0);
    assert!(!e.deficit_warning() && !e.state().deficit_warning_held);
}

#[test]
fn refund_after_one_loss_preserves_warning_across_save_and_replay_until_break_even() {
    let mut e = fresh();
    for x in (0..10).step_by(2) {
        apply(&mut e, coal_plant(x, 0));
    }
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().last_month_net_cents, -200_000);
    assert!(!e.deficit_warning());
    apply(&mut e, coal_plant(10, 0));
    assert!(e.is_bankrupt() && e.deficit_warning());
    apply(&mut e, remove(at(10, 0)));
    assert_eq!(e.state().treasury_cents, 240_000);
    assert!(!e.is_bankrupt() && e.deficit_warning());

    let payload = save::encode_state_payload(e.state()).unwrap();
    let restored = SimEngine::from_state(save::decode_state_payload(&payload).unwrap()).unwrap();
    let replay = || SimEngine::replay_from_seed(SEED, CITY, e.export_replay()).unwrap();
    let mut cities = [restored, replay(), replay()];
    for city in &mut cities {
        assert!(city.deficit_warning());
        assert_eq!(city.compute_state_hash(), e.compute_state_hash());
        apply(city, budget(Some(0), None));
        assert!(city.deficit_warning());
        city.step_ticks(TICKS_PER_MONTH);
        assert_eq!(city.state().last_month_net_cents, 0);
        assert!(!city.deficit_warning());
    }
    assert_eq!(
        cities[0].compute_state_hash(),
        cities[1].compute_state_hash()
    );
    assert_eq!(
        cities[1].compute_state_hash(),
        cities[2].compute_state_hash()
    );

    // 同一国库与月报无法区分是否曾经跌破门槛。旧载荷缺少这一位时按未保留处理。
    let mut legacy: serde_json::Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(
        legacy
            .as_object_mut()
            .unwrap()
            .remove("deficit_warning_held"),
        Some(true.into())
    );
    let bytes = serde_json::to_vec(&legacy).unwrap();
    let previous = SimEngine::from_state(save::decode_state_payload(&bytes).unwrap()).unwrap();
    assert!(!previous.deficit_warning());
    assert_ne!(previous.compute_state_hash(), e.compute_state_hash());
    assert!(serde_json::to_value(previous.state()).unwrap() == legacy);
}

fn aid_round_trip(e: &SimEngine) -> SimEngine {
    let payload = save::encode_state_payload(e.state()).unwrap();
    let restored = SimEngine::from_state(save::decode_state_payload(&payload).unwrap()).unwrap();
    assert!(restored.state() == e.state());
    assert_eq!(restored.compute_state_hash(), e.compute_state_hash());
    restored
}

#[test]
fn aid_requires_three_consecutive_deep_closes_including_break_even() {
    let mut e = with_treasury(-999_999);
    e.step_ticks(3 * TICKS_PER_MONTH);
    assert_eq!(e.state().treasury_cents, -999_999);
    assert!(e.state().monthly_records.iter().all(|m| m.net_cents == 0));
    assert_eq!(e.state().emergency_aid_months, 0);
    assert!(!e.emergency_aid_available());

    // 最近三个月都未盈利，但只有最后一个月的国库达标，不能立刻领取。
    let mut state = e.state().clone();
    state.acc_upkeep = 30_000;
    let mut e = SimEngine::from_state(state).unwrap();
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().treasury_cents, -1_000_000);
    assert_eq!(e.state().last_month_net_cents, -1);
    assert_eq!(e.state().emergency_aid_months, 1);
    assert!(!e.emergency_aid_available());
    let mut e = aid_round_trip(&e);
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().last_month_net_cents, 0);
    assert_eq!(e.state().emergency_aid_months, 2);
    assert!(!e.emergency_aid_available());
    assert!(matches!(
        reject(&mut e, SimCommand::AcceptEmergencyAid),
        CommandErrorCode::InvalidArgument { .. }
    ));
    let mut e = aid_round_trip(&e);
    e.step_ticks(TICKS_PER_MONTH - 1);
    assert!(!e.emergency_aid_available());
    e.step_ticks(1);
    assert!(e.emergency_aid_available());
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().emergency_aid_months, 3);
    assert!(e.emergency_aid_available());
}

#[test]
fn profitable_month_resets_the_wait_and_withdraws_unclaimed_aid() {
    for months in [2, 3] {
        let mut e = with_treasury(-1_500_000);
        e.step_ticks(months * TICKS_PER_MONTH);
        assert_eq!(e.emergency_aid_available(), months == 3);
        let mut state = e.state().clone();
        state.acc_tax_r = 3_000_000;
        let mut e = SimEngine::from_state(state).unwrap();
        e.step_ticks(TICKS_PER_MONTH);
        assert_eq!(e.state().last_month_net_cents, 1);
        assert_eq!(e.state().treasury_cents, -1_499_999);
        assert_eq!(e.state().emergency_aid_months, 0);
        assert!(!e.emergency_aid_available());
        e.step_ticks(2 * TICKS_PER_MONTH);
        assert!(!e.emergency_aid_available());
        e.step_ticks(TICKS_PER_MONTH);
        assert!(e.emergency_aid_available());
    }
}

#[test]
fn mid_month_refund_preserves_aid_only_until_the_next_close() {
    let mut e = fresh();
    apply(&mut e, road(at(0, 0), at(0, 0)));
    let mut state = e.state().clone();
    state.treasury_cents = -999_800;
    let mut e = SimEngine::from_state(state).unwrap();
    e.step_ticks(3 * TICKS_PER_MONTH);
    assert_eq!(e.state().treasury_cents, -1_000_400);
    assert!(e.emergency_aid_available());
    apply(&mut e, remove(at(0, 0)));
    assert_eq!(e.state().treasury_cents, -997_400);
    assert!(e.emergency_aid_available());
    let mut restored = aid_round_trip(&e);
    apply(&mut restored, SimCommand::AcceptEmergencyAid);
    assert_eq!(restored.state().treasury_cents, 1_002_600);
    e.step_ticks(TICKS_PER_MONTH);
    assert_eq!(e.state().last_month_net_cents, 0);
    assert_eq!(e.state().emergency_aid_months, 0);
    assert!(!e.emergency_aid_available());
}

#[test]
fn aid_credits_once_and_rechecks_bankruptcy_and_warning_immediately() {
    for balance in [-1_500_000, -1_800_000, -1_800_001, -2_000_000, -3_000_000] {
        let mut e = with_treasury(balance);
        e.step_ticks(3 * TICKS_PER_MONTH);
        assert!(e.is_bankrupt() && e.deficit_warning());
        let seq = e.state_seq();
        let (result, dirty) = e.apply_command(SimCommand::AcceptEmergencyAid);
        assert!(result.ok && result.error.is_none() && dirty.is_empty());
        assert!(result.accepted_tiles.is_empty() && result.rejected_tiles.is_empty());
        assert_eq!(result.total_cost_cents, -2_000_000);
        assert_eq!(result.state_seq, seq + 1);
        assert_eq!(e.state_seq(), seq + 1);
        let credited = balance + 2_000_000;
        assert_eq!(e.state().treasury_cents, credited);
        assert_eq!(e.is_bankrupt(), credited <= 0);
        assert_eq!(e.deficit_warning(), credited < 200_000);
        assert!(e.state().emergency_aid_claimed);
        assert_eq!(e.state().emergency_aid_months, 0);
        assert!(!e.emergency_aid_available());
        assert!(matches!(
            reject(&mut e, SimCommand::AcceptEmergencyAid),
            CommandErrorCode::InvalidArgument { .. }
        ));
        // 最后一座城领取后仍在深度破产线，连续三次持平也不能再领。
        e.step_ticks(3 * TICKS_PER_MONTH);
        assert!(!e.emergency_aid_available());
        assert_eq!(e.state().emergency_aid_months, 0);
    }
}

#[test]
fn aid_after_one_loss_holds_warning_until_break_even() {
    let mut e = with_treasury(-1_499_999);
    e.step_ticks(2 * TICKS_PER_MONTH);
    let mut state = e.state().clone();
    state.acc_upkeep = 30_000;
    let mut e = SimEngine::from_state(state).unwrap();
    e.step_ticks(TICKS_PER_MONTH);
    let before = e.hud_snapshot();
    assert!(before.is_bankrupt && before.deficit_warning);
    assert!(before.emergency_aid_available && !before.emergency_aid_claimed);
    apply(&mut e, SimCommand::AcceptEmergencyAid);
    assert_eq!(e.state().treasury_cents, 500_000);
    assert_eq!(e.state().last_month_net_cents, -1);
    assert!(!e.is_bankrupt());
    assert!(e.deficit_warning() && e.state().deficit_warning_held);
    let after = e.hud_snapshot();
    assert!(!after.is_bankrupt && after.deficit_warning);
    assert!(!after.emergency_aid_available && after.emergency_aid_claimed);
    let mut e = aid_round_trip(&e);
    assert_eq!(e.hud_snapshot(), after);
    e.step_ticks(TICKS_PER_MONTH);
    assert!(!e.deficit_warning());
    assert!(!e.hud_snapshot().deficit_warning);
}

#[test]
fn warning_hold_and_aid_have_independent_hash_encodings() {
    // 保持其他字段完全相同，直接检查编码，避免读档校正把保留位清掉。
    let e = fresh();
    let mut state = e.state().clone();
    let mut hashes = std::collections::BTreeSet::new();
    for held in [false, true] {
        state.deficit_warning_held = held;
        for (months, claimed) in [(0, false), (1, false), (2, false), (3, false), (0, true)] {
            state.emergency_aid_months = months;
            state.emergency_aid_claimed = claimed;
            let hash = sim_core::hash::compute_state_hash(&state, &e.game_data().game_data_hash);
            assert!(
                hashes.insert(hash),
                "held={held}, months={months}, claimed={claimed}"
            );
        }
    }
}

#[test]
fn aid_credit_overflow_does_not_consume_the_offer() {
    let mut e = with_treasury(-1_000_000);
    e.step_ticks(3 * TICKS_PER_MONTH);
    let mut state = e.state().clone();
    state.treasury_cents = i64::MAX;
    let mut e = SimEngine::from_state(state).unwrap();
    assert_eq!(
        reject(&mut e, SimCommand::AcceptEmergencyAid),
        CommandErrorCode::IntegerOverflow
    );
    assert!(e.emergency_aid_available());
}

#[test]
fn legacy_payload_omits_aid_and_both_fields_affect_the_hash() {
    let mut e = with_treasury(-1_000_000);
    let bytes = save::encode_state_payload(e.state()).unwrap();
    assert!(!std::str::from_utf8(&bytes)
        .unwrap()
        .contains("emergency_aid"));
    let old = save::decode_state_payload(&bytes).unwrap();
    assert_eq!(old.emergency_aid_months, 0);
    assert!(!old.emergency_aid_claimed);
    assert!(save::encode_state_payload(&old).unwrap() == bytes);

    // 旧月报没有月末国库。缺少计数不能从当前余额推断出曾经满足条件。
    e.step_ticks(3 * TICKS_PER_MONTH);
    let mut legacy = serde_json::to_value(e.state()).unwrap();
    assert_eq!(
        legacy
            .as_object_mut()
            .unwrap()
            .remove("emergency_aid_months"),
        Some(3.into())
    );
    assert!(legacy.get("emergency_aid_claimed").is_none());
    let bytes = serde_json::to_vec(&legacy).unwrap();
    let old = SimEngine::from_state(save::decode_state_payload(&bytes).unwrap()).unwrap();
    assert!(!old.emergency_aid_available());
    assert_eq!(old.state().emergency_aid_months, 0);

    // 其余状态（包括指令流水）相同，计数 0 到 3 以及已领取应有五种哈希。
    let mut hashes = std::collections::BTreeSet::new();
    for months in 0..=3 {
        let mut state = old.state().clone();
        state.emergency_aid_months = months;
        assert!(hashes.insert(SimEngine::from_state(state).unwrap().compute_state_hash()));
    }
    let mut claimed = old.state().clone();
    claimed.emergency_aid_claimed = true;
    assert!(hashes.insert(SimEngine::from_state(claimed).unwrap().compute_state_hash()));
}

#[test]
fn loading_bounds_aid_months_by_recent_records_and_prior_claim() {
    let mut e = with_treasury(-1_000_000);
    e.step_ticks(3 * TICKS_PER_MONTH);
    let mut state = e.state().clone();
    state.emergency_aid_months = u8::MAX;
    let capped = SimEngine::from_state(state.clone()).unwrap();
    assert!(capped.emergency_aid_available());
    assert_eq!(capped.compute_state_hash(), e.compute_state_hash());

    state.monthly_records[1].net_cents = 1;
    let shortened = SimEngine::from_state(state.clone()).unwrap();
    assert_eq!(shortened.state().emergency_aid_months, 1);
    assert!(!shortened.emergency_aid_available());

    state.emergency_aid_claimed = true;
    let claimed = SimEngine::from_state(state).unwrap();
    assert_eq!(claimed.state().emergency_aid_months, 0);
    assert!(!claimed.emergency_aid_available());
}

#[test]
fn loading_aid_never_invents_history_or_counts_past_a_profit() {
    let mut e = with_treasury(-1_000_000);
    for available in 0..=2 {
        let mut state = e.state().clone();
        state.emergency_aid_months = 3;
        let restored = SimEngine::from_state(state).unwrap();
        assert_eq!(restored.state().emergency_aid_months, available);
        assert!(!restored.emergency_aid_available());
        e.step_ticks(TICKS_PER_MONTH);
    }

    let mut state = e.state().clone();
    state.last_month_net_cents = 1;
    let restored = SimEngine::from_state(state).unwrap();
    assert_eq!(restored.state().emergency_aid_months, 0);
    assert!(!restored.emergency_aid_available());

    // 比计数窗口更早的盈利不应清除或扩大当前连续月数。
    for months in [1, 2] {
        let mut state = e.state().clone();
        state.emergency_aid_months = months;
        state.monthly_records[2 - usize::from(months)].net_cents = 1;
        let restored = SimEngine::from_state(state).unwrap();
        assert_eq!(restored.state().emergency_aid_months, months);
        assert!(!restored.emergency_aid_available());
    }
}

#[test]
fn aid_survives_save_and_replays_twice_from_seed() {
    let mut e = fresh();
    for x in (0..12).step_by(2) {
        apply(&mut e, coal_plant(x, 0));
    }
    // 余额 200,000 分，每月维护 240,000 分，第 5 月首次达标。
    e.step_ticks(6 * TICKS_PER_MONTH);
    assert_eq!(e.state().emergency_aid_months, 2);
    assert!(matches!(
        reject(&mut e, SimCommand::AcceptEmergencyAid),
        CommandErrorCode::InvalidArgument { .. }
    ));
    e.step_ticks(TICKS_PER_MONTH);
    assert!(aid_round_trip(&e).emergency_aid_available());
    apply(&mut e, SimCommand::AcceptEmergencyAid);
    assert_eq!(e.state().treasury_cents, 520_000);
    assert!(!e.is_bankrupt() && e.deficit_warning());
    let mut e = aid_round_trip(&e);
    assert!(e.state().emergency_aid_claimed);
    // 第 14–16 月再次连续三次跌过门槛。跨越 12 条月报窗口后仍不得重复领取。
    for _ in 0..9 {
        e.step_ticks(TICKS_PER_MONTH);
        assert_eq!(e.state().emergency_aid_months, 0);
        assert!(!e.emergency_aid_available());
    }
    assert_eq!(e.state().treasury_cents, -1_640_000);
    assert!(matches!(
        reject(&mut e, SimCommand::AcceptEmergencyAid),
        CommandErrorCode::InvalidArgument { .. }
    ));
    for _ in 0..2 {
        let replay = SimEngine::replay_from_seed(SEED, CITY, e.export_replay()).unwrap();
        assert!(replay.state().emergency_aid_claimed);
        assert!(replay.state() == e.state());
        assert_eq!(replay.compute_state_hash(), e.compute_state_hash());
    }
}
