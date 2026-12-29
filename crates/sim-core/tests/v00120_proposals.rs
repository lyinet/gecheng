//! §7.2–7.3、§8.4、§9.1–9.4。所有表决、搁置和拒绝均通过内核指令入口。

#[path = "common/ai.rs"]
mod ai;

use ai::{apply, at, place, reject, road, save_bytes};
use sim_core::{clock::TICKS_PER_MONTH, save, SimEngine};
use sim_protocol::{
    AdvisorQueryKind, CommandErrorCode, PolicyGroup, ProposalEffect as Effect,
    ProposalHistoryEntry,
    ProposalResult::{self, Shelved, A, B},
    ReplayEntry, SimCommand, ZoneKind, MAX_SAFE_INT,
};

const SEED: [u8; 32] = [12; 32];
const CITY: &str = "proposals";

fn fresh() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).unwrap()
}

fn proposal(
    proposal_id: u64,
    result: ProposalResult,
    arrived_tick: u64,
    effects: impl Into<Vec<Effect>>,
) -> SimCommand {
    SimCommand::ResolveProposal {
        proposal_id,
        result,
        arrived_tick,
        template_id: "city_festival".into(),
        template_version: 2,
        effects: effects.into(),
    }
}

fn cash(amount_yuan: i32) -> Effect {
    Effect::TreasuryDelta { amount_yuan }
}

fn happiness(delta: i16, months: u8) -> Effect {
    Effect::HappinessTempBonus { delta, months }
}

fn tax(pct_delta: i16, months: u8) -> Effect {
    Effect::TaxIncomeMultiplierPct { pct_delta, months }
}

fn jobs(jobs_delta: i16, months: u8) -> Effect {
    Effect::EmploymentTempBonus { jobs_delta, months }
}

/// 比较完整状态，连同未进入哈希的政策、消费历史、当月一次性收支及回放全文。
fn rejected(city: &mut SimEngine, cmd: SimCommand) -> CommandErrorCode {
    let before = city.state().clone();
    let seq = city.state_seq();
    let result = reject(city, cmd);
    assert_eq!(result.state_seq, seq);
    assert_eq!(city.state_seq(), seq);
    assert_eq!(city.state().command_seq, before.command_seq);
    assert_eq!(city.export_replay(), before.replay_log.as_slice());
    assert!(city.state() == &before);
    result.error.unwrap()
}

fn invalid(city: &mut SimEngine, cmd: SimCommand) {
    assert!(matches!(
        rejected(city, cmd),
        CommandErrorCode::InvalidArgument { .. }
    ));
}

/// 同一供水供电分量内各一栋一级住宅、商业和工业，平原无公园，地价低于升级线。
fn district() -> SimEngine {
    let mut city = fresh();
    apply(&mut city, place("power_coal_s", 0, 0));
    apply(&mut city, place("water_tower_s", 0, 2));
    apply(&mut city, road(at(1, 2), at(8, 2)));
    for (x, zone) in [
        (1, ZoneKind::Residential),
        (2, ZoneKind::Commercial),
        (3, ZoneKind::Industrial),
    ] {
        let start = at(x, 3);
        let end = start;
        apply(&mut city, SimCommand::PlaceZoneRect { zone, start, end });
    }
    city.step_ticks(160);
    let hud = city.hud_snapshot();
    assert_eq!((hud.population, hud.effective_jobs), (10, 20));
    city
}

#[test]
fn treasury_is_credited_once_and_does_not_hide_two_operating_losses() {
    let mut city = fresh();
    apply(&mut city, road(at(0, 0), at(0, 0)));
    city.step_ticks(TICKS_PER_MONTH);
    let balance = city.state().treasury_cents;
    let income = apply(&mut city, proposal(1, A, 300, [cash(5000)]));
    assert_eq!(income.total_cost_cents, -500_000);
    assert_eq!(city.state().treasury_cents, balance + 500_000);
    city.step_ticks(299);
    let expense = apply(&mut city, proposal(2, B, 599, [cash(-125)]));
    assert_eq!(expense.total_cost_cents, 12_500);
    assert_eq!(city.state().treasury_cents, balance + 487_500);
    assert_eq!(city.state().month_one_time_cents, 487_500);
    assert!(city.state().active_policies.is_empty());
    city.step_ticks(1);
    let hud = city.hud_snapshot();
    assert_eq!(hud.monthly_records[0].one_time_cents, None);
    assert_eq!(hud.monthly_records[1].one_time_cents, Some(487_500));
    assert_eq!(hud.monthly_records[1].net_cents, -200);
    assert_eq!(hud.last_month_net_cents, -200);
    assert_eq!(hud.treasury_cents, balance + 487_500 - 200);
    assert_eq!(city.state().month_one_time_cents, 0);
    let diagnosis = city.diagnose_advisor(AdvisorQueryKind::OptimizeFinances);
    assert!(diagnosis.items.iter().any(|item| item.rule_id == "A02"));
    city.step_ticks(TICKS_PER_MONTH);
    assert_eq!(city.state().monthly_records[2].one_time_cents, None);
}

#[test]
fn happiness_changes_all_three_scores_and_replacement_restarts_the_term() {
    let mut city = district();
    let scores = |city: &SimEngine| {
        [193, 194, 195].map(|index| city.inspect_building(index).unwrap().satisfaction.unwrap())
    };
    let original = scores(&city);
    apply(&mut city, proposal(1, A, 120, [happiness(6, 3)]));
    for (before, after) in original.into_iter().zip(scores(&city)) {
        assert_eq!((after.policy, after.total), (6, before.total + 6));
    }
    city.step_ticks(17);
    apply(&mut city, proposal(2, B, 170, [happiness(-5, 3)]));
    assert_eq!(city.state().active_policies.len(), 1);
    let policy = city.state().active_policies[0];
    assert_eq!(
        (
            policy.proposal_id,
            policy.start_tick,
            policy.expires_at_tick
        ),
        (2, 177, 1077)
    );
    for (before, after) in original.into_iter().zip(scores(&city)) {
        assert_eq!((after.policy, after.total), (-5, before.total - 5));
    }
    assert_eq!(city.happiness_avg(), Some(original[0].total - 5));
    city.step_ticks(899);
    assert_eq!(scores(&city)[0].policy, -5);
    city.step_ticks(1);
    assert_eq!(scores(&city), original);
    assert_eq!(city.state().active_policies().count(), 0);
    assert_eq!(city.state().active_policies.len(), 1);
    city.step_ticks(123);
    assert!(city.state().active_policies.is_empty());
}

#[test]
fn employment_changes_total_jobs_unemployment_and_residential_demand_only() {
    let mut city = district();
    let baseline = city.hud_snapshot();
    let cases = [(1, 15, 35, 0), (2, -17, 3, 5000), (3, -200, 0, 10000)];
    for (id, delta, effective, unemployed) in cases {
        apply(&mut city, proposal(id, A, 160, [jobs(delta, 1)]));
        let hud = city.hud_snapshot();
        assert_eq!(hud.effective_jobs, effective);
        assert_eq!(hud.unemployment_bp, unemployed);
        assert_eq!(hud.demand_r, 34 + effective as i8);
        assert_eq!(
            (hud.demand_c, hud.demand_i),
            (baseline.demand_c, baseline.demand_i)
        );
        assert_eq!(hud.jobs_industrial_raw, 12);
    }
    city.step_ticks(299);
    assert_eq!(city.hud_snapshot().effective_jobs, 0);
    city.step_ticks(1);
    assert_eq!(city.hud_snapshot().effective_jobs, baseline.effective_jobs);
}

#[test]
fn last_command_wins_in_one_tick_and_expired_groups_can_be_reused_before_cleanup() {
    let mut city = fresh();
    city.step_ticks(1);
    let first = apply(&mut city, proposal(1, A, 1, [happiness(6, 3), jobs(20, 1)]));
    let last = apply(&mut city, proposal(2, B, 1, [happiness(-5, 1), tax(13, 2)]));
    assert_eq!(last.command_id, first.command_id + 1);
    assert_eq!(city.state().active_policies().count(), 3);
    assert_eq!(city.state().policy_value(PolicyGroup::Happiness), -5);
    assert_eq!(city.state().policy_value(PolicyGroup::TaxIncome), 13);
    assert_eq!(city.hud_snapshot().effective_jobs, 20);
    city.step_ticks(299);
    assert_eq!(city.state().active_policies().count(), 3);
    city.step_ticks(1);
    assert_eq!(city.state().active_policies.len(), 3);
    assert_eq!(city.state().active_policies().count(), 1);
    assert_eq!(city.state().policy_value(PolicyGroup::Happiness), 0);
    apply(&mut city, proposal(3, A, 301, [happiness(4, 2)]));
    assert_eq!(city.state().active_policies().count(), 2);
    assert_eq!(city.state().policy_value(PolicyGroup::Happiness), 4);
    assert_eq!(city.hud_snapshot().effective_jobs, 0);
    apply(&mut city, proposal(4, A, 301, [jobs(50, 1)]));
    assert_eq!(city.state().active_policies.len(), 3);
    assert_eq!(city.state().active_policies().count(), 3);
    assert_eq!(city.hud_snapshot().effective_jobs, 50);
}

fn accumulators(city: &SimEngine) -> [i64; 4] {
    let s = city.state();
    [s.acc_tax_r, s.acc_tax_c, s.acc_tax_i, s.acc_tax_ai]
}

fn assert_settlement(city: &SimEngine, numerators: [i64; 4]) {
    let last = city.state().monthly_records.last().unwrap();
    let taxes = [
        last.residential_tax_cents,
        last.commercial_tax_cents,
        last.industrial_tax_cents,
        last.ai_tax_cents,
    ];
    assert_eq!(taxes, numerators.map(|n| n.div_euclid(3_000_000)));
    assert_eq!(
        accumulators(city),
        numerators.map(|n| n.rem_euclid(3_000_000))
    );
}

#[test]
fn four_taxes_switch_on_the_exact_tick_and_carry_remainders_across_months() {
    let mut state = district().state().clone();
    state.milestone_mask |= 1 << 1;
    let mut city = SimEngine::from_state(state).unwrap();
    apply(&mut city, place("ai_compute_center", 2, 0));
    city.step_ticks(139);
    assert_eq!(city.state().tick, 299);
    assert_eq!(city.hud_snapshot().jobs_ai, 20);
    // 住宅 10 人，商业 8 岗，工业 12 岗，首座中心排位系数 100。
    let base = [10 * 2000 * 9, 8 * 3000 * 9, 12 * 3000 * 9, 150_000 * 100];
    let before = accumulators(&city);
    apply(&mut city, proposal(1, A, 280, [tax(13, 1)]));
    assert_eq!(accumulators(&city), before);
    city.step_ticks(1);
    assert_settlement(&city, std::array::from_fn(|i| before[i] + base[i] * 113));
    let carry = accumulators(&city);
    assert_ne!(carry[0], 0);
    city.step_ticks(298);
    assert_eq!(city.state().tick, 598);
    assert_eq!(city.state().policy_value(PolicyGroup::TaxIncome), 13);
    city.step_ticks(1);
    assert_eq!(city.state().policy_value(PolicyGroup::TaxIncome), 0);
    let at_expiry: [i64; 4] = std::array::from_fn(|i| carry[i] + base[i] * 113 * 299);
    assert_eq!(accumulators(&city), at_expiry);
    city.step_ticks(1);
    assert_settlement(&city, std::array::from_fn(|i| at_expiry[i] + base[i] * 100));
    assert_eq!(city.state().monthly_records[1].road_upkeep_cents, 101_600);
    assert!(city.state().active_policies.is_empty());
}

#[test]
fn effect_limits_are_inclusive_and_every_invalid_tail_rolls_back_the_whole_command() {
    let mut city = fresh();
    let minima = [cash(-5000), happiness(-10, 1), tax(-15, 1), jobs(-200, 1)];
    apply(&mut city, proposal(1, A, 0, minima));
    assert_eq!(city.state().active_policies().count(), 3);
    assert!(city
        .state()
        .active_policies()
        .all(|p| p.expires_at_tick == 300));
    assert_eq!(city.state().policy_value(PolicyGroup::Happiness), -10);
    assert_eq!(city.state().policy_value(PolicyGroup::TaxIncome), -15);
    assert_eq!(city.state().policy_value(PolicyGroup::Employment), -200);
    assert_eq!(city.state().month_one_time_cents, -500_000);
    for bad in [
        cash(-5001),
        cash(5001),
        happiness(-11, 1),
        happiness(11, 1),
        tax(-16, 1),
        tax(16, 1),
        jobs(-201, 1),
        jobs(501, 1),
        happiness(1, 0),
        happiness(1, 7),
        tax(1, 0),
        tax(1, 7),
        jobs(1, 0),
        jobs(1, 7),
    ] {
        invalid(&mut city, proposal(2, B, 0, [cash(100), bad]));
    }
    for policy in [happiness(1, 1), tax(1, 1), jobs(1, 1)] {
        invalid(&mut city, proposal(2, A, 0, [policy, cash(500), policy]));
    }
    let maxima = [cash(5000), happiness(10, 6), tax(15, 6), jobs(500, 6)];
    let result = apply(&mut city, proposal(2, B, 0, maxima));
    assert_eq!(result.command_id, 2);
    assert_eq!(city.state().month_one_time_cents, 0);
    assert_eq!(city.state().active_policies().count(), 3);
    assert!(city
        .state()
        .active_policies()
        .all(|p| p.expires_at_tick == 1800));
    assert_eq!(city.state().policy_value(PolicyGroup::Happiness), 10);
    assert_eq!(city.state().policy_value(PolicyGroup::TaxIncome), 15);
    assert_eq!(city.hud_snapshot().effective_jobs, 500);
}

#[test]
fn shelving_consumes_the_id_and_uses_arrival_for_cooldown_without_effects() {
    let mut city = fresh();
    apply(&mut city, proposal(1, A, 0, [jobs(100, 6), cash(-1)]));
    city.step_ticks(321);
    for cmd in [
        proposal(2, A, 0, []),
        proposal(2, B, 0, []),
        proposal(2, Shelved, 0, [cash(0)]),
        proposal(2, A, 322, [jobs(1, 1)]),
        proposal(2, Shelved, 322, []),
    ] {
        invalid(&mut city, cmd);
    }
    let hud = city.hud_snapshot();
    let policies = city.state().active_policies.clone();
    let shelve = proposal(2, Shelved, 11, []);
    let result = apply(&mut city, shelve.clone());
    assert_eq!((result.command_id, result.total_cost_cents), (2, 0));
    assert_eq!(city.hud_snapshot(), hud);
    assert_eq!(city.state().active_policies, policies);
    assert_eq!(city.state().last_proposal_tick, 11);
    assert_eq!(city.state().ai_proposal_history.len(), 2);
    assert_eq!(
        city.state().ai_proposal_history[1],
        ProposalHistoryEntry {
            proposal_id: 2,
            template_id: "city_festival".into(),
            result: Shelved,
            arrived_tick: 11,
            resolved_tick: 321,
        }
    );
    assert_eq!(city.export_replay()[1].command, shelve);
    invalid(&mut city, shelve);
    invalid(&mut city, proposal(2, B, 321, [cash(5000)]));
    invalid(&mut city, proposal(1, Shelved, 321, []));
}

#[test]
fn month_start_policy_lasts_all_300_ticks_and_is_cleaned_after_settlement() {
    let mut city = fresh();
    apply(&mut city, proposal(1, A, 0, [jobs(20, 1)]));
    city.step_ticks(299);
    assert_eq!(city.hud_snapshot().effective_jobs, 20);
    city.step_ticks(1);
    assert_eq!(city.hud_snapshot().effective_jobs, 0);
    assert!(city.state().active_policies.is_empty());
}

#[test]
fn unsafe_ids_and_overflow_cannot_commit_any_part_of_a_proposal() {
    let mut city = fresh();
    let unsafe_id = MAX_SAFE_INT as u64 + 1;
    assert_eq!(
        rejected(&mut city, proposal(unsafe_id, Shelved, 0, [])),
        CommandErrorCode::UnsafeIntegerRange
    );
    for (balance, error) in [
        (MAX_SAFE_INT, CommandErrorCode::UnsafeIntegerRange),
        (i64::MAX, CommandErrorCode::IntegerOverflow),
    ] {
        let mut state = city.state().clone();
        state.treasury_cents = balance;
        let mut full = SimEngine::from_state(state).unwrap();
        assert_eq!(
            rejected(&mut full, proposal(1, A, 0, [jobs(10, 3), cash(1)])),
            error
        );
    }
}

#[test]
fn reserved_ids_arrival_policies_and_history_survive_save_round_trip() {
    let mut state = fresh().state().clone();
    state.proposal_seq = 40;
    let mut city = SimEngine::from_state(state).unwrap();
    city.step_ticks(20);
    apply(&mut city, proposal(40, A, 10, [cash(100), jobs(10, 6)]));
    assert_eq!(city.state().proposal_seq, 40);
    apply(&mut city, proposal(43, Shelved, 19, []));
    assert_eq!(city.state().proposal_seq, 43);
    city.step_ticks(280);
    assert_eq!(city.state().monthly_records[0].one_time_cents, Some(10_000));
    let bytes = save_bytes(&city);
    let payload = std::str::from_utf8(&bytes[save::SAVE_HEADER_LEN..]).unwrap();
    assert!(payload.contains(r#""active_policies":["#));
    assert!(payload.contains(r#""ai_proposal_history":["#));
    assert!(!payload.contains(r#""one_time_cents":"#));
    assert!(!payload.contains("replay_log"));
    let restored = save::decode_envelope(&bytes).unwrap().engine;
    assert_eq!(restored.state().proposal_seq, 43);
    assert_eq!(restored.state().last_proposal_tick, 19);
    let original = city.state();
    let loaded = restored.state();
    assert_eq!(loaded.active_policies, original.active_policies);
    assert_eq!(loaded.ai_proposal_history, original.ai_proposal_history);
    assert_eq!(restored.compute_state_hash(), city.compute_state_hash());
    assert_eq!(save_bytes(&restored), bytes);
}

#[test]
fn jobs_quota_is_allowed_only_as_an_exact_template_id_in_replay_and_saves() {
    let mut city = fresh();
    let decision = |id, template: &str| SimCommand::ResolveProposal {
        proposal_id: id,
        result: B,
        arrived_tick: 0,
        template_id: template.into(),
        template_version: 1,
        effects: vec![cash(1500), happiness(-6, 3)],
    };
    apply(&mut city, decision(1, "jobs_quota"));
    let bytes = save::encode_state_payload(city.state()).unwrap();
    let decoded = save::decode_state_payload(&bytes).unwrap();
    assert_eq!(decoded.replay_log.as_slice(), city.export_replay());
    let envelope = save_bytes(&city);
    let payload = std::str::from_utf8(&envelope[save::SAVE_HEADER_LEN..]).unwrap();
    assert!(payload.contains(r#""template_id":"jobs_quota""#));
    let saved = save::decode_envelope(&envelope).unwrap();
    let history = &saved.engine.state().ai_proposal_history;
    assert_eq!(history, &city.state().ai_proposal_history);
    for city_id in ["jobs_quota", "jobs_quota_extra", "other_quota"] {
        let mut before = city.state().clone();
        before.city_id = city_id.into();
        assert!(save::encode_state_payload(&before).is_err());
        let invalid = SimEngine::from_state(before).unwrap();
        assert!(save::encode_envelope(&invalid, 1, &saved.metadata).is_err());
    }
    for forbidden in ["jobs_quota_extra", "other_quota", "api_key", "sk-example"] {
        let mut after = city.clone();
        apply(&mut after, decision(2, forbidden));
        assert!(save::encode_state_payload(after.state()).is_err());
    }
}

#[test]
fn replay_twice_reproduces_the_full_state_including_effects_and_consumption() {
    let mut city = district();
    let first = proposal(1, A, 150, [cash(1000), happiness(6, 3)]);
    apply(&mut city, first.clone());
    invalid(&mut city, first);
    invalid(&mut city, proposal(2, B, 160, [cash(-1), tax(16, 2)]));
    apply(
        &mut city,
        proposal(2, B, 160, [tax(-7, 2), happiness(-5, 3)]),
    );
    city.step_ticks(150);
    apply(&mut city, proposal(3, Shelved, 161, []));
    city.step_ticks(4);
    apply(&mut city, proposal(4, B, 313, [cash(-500), jobs(-15, 1)]));
    city.step_ticks(13);

    let encoded = serde_json::to_vec(city.export_replay()).unwrap();
    let log: Vec<ReplayEntry> = serde_json::from_slice(&encoded).unwrap();
    let internal = log.iter().filter(|entry| entry.command.is_internal());
    assert_eq!(internal.count(), 4);
    for (index, entry) in log.iter().enumerate() {
        assert_eq!(entry.command_seq, index as u64 + 1);
    }
    let hash = city.compute_state_hash();
    for _ in 0..2 {
        let mut replay = SimEngine::replay_from_seed(SEED, CITY, &log).unwrap();
        replay.step_ticks(city.state().tick - replay.state().tick);
        assert_eq!(replay.compute_state_hash(), hash);
        assert!(replay.state() == city.state());
        assert_eq!(replay.hud_snapshot(), city.hud_snapshot());
    }
}
