//! P0-14 / P0-15：分类税率、拨款、赤字预警与破产限制（sim-rules §7、§15）。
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
