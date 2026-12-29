use super::*;
use crate::service::{SimClock, DEFAULT_CITY_SEED};
use serde_json::json;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

#[derive(Clone, Default)]
struct Clock(Arc<AtomicU64>);

impl SimClock for Clock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Clock {
    fn elapse(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::Relaxed);
    }
}

fn city() -> (SimService, Clock) {
    let clock = Clock::default();
    let seed = DEFAULT_CITY_SEED;
    let service = SimService::new_with_clock(seed, "council", clock.clone()).unwrap();
    (service, clock)
}

fn first_council() -> (SimService, Clock) {
    let (mut service, clock) = city();
    // 已有盈利月的城市。用实际月结发起议会，不依赖经济模型的初始收支。
    service.proposals.profitable = true;
    service.set_speed(SimSpeed::X4).unwrap();
    clock.elapse(7_500);
    service.pump("0.0.12.0").unwrap();
    let card = service.proposal_status().pending.unwrap();
    assert_eq!((card.proposal_id, card.arrived_tick), (1, 300));
    (service, clock)
}

#[test]
fn paused_time_counts_for_real_cooldown_but_does_not_replace_game_ticks() {
    let (mut service, clock) = first_council();
    let vote = service.proposal_resolve(1, ProposalResult::A).unwrap();
    assert!(vote.result.ok);
    assert!(service.proposal_resolve(1, ProposalResult::B).is_err());
    assert_eq!(service.engine.state().ai_proposal_history.len(), 1);

    service.set_speed(SimSpeed::Paused).unwrap();
    clock.elapse(240_000);
    service.set_speed(SimSpeed::X4).unwrap();
    service.advance_ticks(1_799).unwrap();
    assert!(service.proposal_status().pending.is_none());
    service.advance_ticks(1).unwrap();
    assert_eq!(service.proposal_status().pending.unwrap().proposal_id, 2);
}

#[test]
fn game_cooldown_alone_does_not_open_a_council() {
    let (mut service, clock) = first_council();
    let vote = service.proposal_resolve(1, ProposalResult::B).unwrap();
    assert!(vote.result.ok);
    clock.elapse(239_999);
    service.advance_ticks(1_800).unwrap();
    assert!(service.proposal_status().pending.is_none());
    clock.elapse(1);
    service.advance_ticks(299).unwrap();
    assert!(service.proposal_status().pending.is_none());
    service.advance_ticks(1).unwrap();
    assert_eq!(service.proposal_status().pending.unwrap().proposal_id, 2);
}

#[test]
fn a_pending_card_survives_another_month_and_a_long_pause() {
    let (mut service, clock) = first_council();
    let first = service.proposal_status();
    clock.elapse(7_500);
    service.pump("0.0.12.0").unwrap();
    assert_eq!(service.engine.state().tick, 600);
    assert_eq!(service.proposal_status(), first);
    service.set_speed(SimSpeed::Paused).unwrap();
    clock.elapse(300_000);
    service.advance_ticks(0).unwrap();
    assert_eq!(service.proposal_status(), first);
    assert!(service.engine.state().ai_proposal_history.is_empty());

    service.set_speed(SimSpeed::X1).unwrap();
    clock.elapse(112_499);
    service.advance_ticks(1_124).unwrap();
    assert_eq!(service.proposal_status().pending, first.pending);
    let balance = service.engine.state().treasury_cents;
    clock.elapse(1);
    let frame = service.advance_ticks(0).unwrap();
    assert!(frame.is_some());
    assert!(service.proposal_status().pending.is_none());
    service.advance_ticks(0).unwrap();
    let state = service.engine.state();
    assert_eq!(state.ai_proposal_history.len(), 1);
    assert_eq!(state.ai_proposal_history[0].result, ProposalResult::Shelved);
    assert_eq!(state.last_proposal_tick, 300);
    assert_eq!(state.treasury_cents, balance);
    assert_eq!(state.month_one_time_cents, 0);
    assert!(state.active_policies.is_empty());
}

#[test]
fn running_time_alone_cannot_shelve_a_proposal() {
    let (mut service, clock) = first_council();
    clock.elapse(120_000);
    service.advance_ticks(299).unwrap();
    assert!(service.proposal_status().pending.is_some());
    service.advance_ticks(1).unwrap();
    assert!(service.proposal_status().pending.is_none());
    assert_eq!(service.engine.state().ai_proposal_history.len(), 1);
}

#[test]
fn late_vote_shelves_before_the_next_pump_and_rejects_the_option() {
    let (mut service, clock) = first_council();
    clock.elapse(7_500);
    service.pump("0.0.12.0").unwrap();
    clock.elapse(112_500);
    let outcome = service.proposal_resolve(1, ProposalResult::A).unwrap();
    assert!(!outcome.result.ok);
    assert!(outcome.result.error.is_some());
    assert!(outcome.frame.is_some());
    assert!(service.proposal_status().pending.is_none());
    assert!(service.proposal_resolve(1, ProposalResult::B).is_err());
    let state = service.engine.state();
    assert_eq!(state.ai_proposal_history.len(), 1);
    assert_eq!(state.ai_proposal_history[0].result, ProposalResult::Shelved);
    assert!(state.active_policies.is_empty());
    assert_eq!(state.month_one_time_cents, 0);
}

#[test]
fn loading_and_replacing_a_city_drop_pending_votes_without_history() {
    for reload in [true, false] {
        let (mut service, _) = first_council();
        let epoch = service.engine.city_epoch();
        if reload {
            let payload = service.encode_payload().unwrap();
            service.load_payload(&payload).unwrap();
        } else {
            service.new_city("新城", "plain", "0.0.12.0").unwrap();
        }
        let status = service.proposal_status();
        assert_ne!(status.city_epoch, epoch);
        assert!(status.pending.is_none());
        assert!(status.current_buzz.is_none());
        assert!(status.buzz_history.is_empty());
        assert!(service.proposal_resolve(1, ProposalResult::A).is_err());
        assert!(service.engine.state().ai_proposal_history.is_empty());
    }
}

#[test]
fn first_standalone_issue_is_ready_then_both_intervals_apply() {
    let (mut service, clock) = city();
    assert!(service.proposals.standalone_buzz_ready(0));
    // 初次跨过里程碑，尚无盈利月。仅生成独立热搜。
    let mut state = service.engine.state().clone();
    state.milestone_mask = 1;
    let engine = SimEngine::from_state(state).unwrap();
    service.proposals.check(&engine, false).unwrap();
    assert!(service.proposals.pending.is_empty());
    assert_eq!(service.proposals.issues.len(), 1);
    clock.elapse(119_999);
    service.sample_proposal_clock();
    assert!(!service.proposals.standalone_buzz_ready(600));
    clock.elapse(1);
    service.sample_proposal_clock();
    assert!(!service.proposals.standalone_buzz_ready(599));
    assert!(service.proposals.standalone_buzz_ready(600));
    // 首次例行议会不受独立热搜的间隔限制。
    service.proposals.profitable = true;
    service.proposals.check(&engine, true).unwrap();
    assert!(!service.proposals.pending.is_empty());
    assert_eq!(service.proposals.issues.len(), 2);
}

#[test]
fn consecutive_issues_have_two_or_three_filled_headlines_and_no_recent_duplicates() {
    let (mut service, clock) = first_council();
    for id in 1..6 {
        let vote = service.proposal_resolve(id, ProposalResult::B).unwrap();
        assert!(vote.result.ok);
        clock.elapse(240_000);
        service.advance_ticks(1_800).unwrap();
    }
    let status = service.proposal_status();
    assert_eq!(status.buzz_history.len(), 5);
    let mut recent = VecDeque::new();
    let issues = status.buzz_history.iter().chain(&status.current_buzz);
    for issue in issues {
        let lines: &[String] = match &issue.headlines {
            BuzzHeadlines::Two(lines) => lines,
            BuzzHeadlines::Three(lines) => lines,
        };
        assert!((2..=3).contains(&lines.len()));
        for line in lines {
            assert!(!line.is_empty());
            assert!(!line.contains(['{', '}']), "{line}");
            assert!(!recent.contains(line), "最近十条内重复：{line}");
            recent.push_back(line.clone());
            if recent.len() > 10 {
                recent.pop_front();
            }
        }
    }
    assert_eq!(recent.len(), 10);
}

#[test]
fn both_transports_reject_extra_fields_and_dispatch_rejects_internal_resolution() {
    for field in ["proposalId", "proposal_id"] {
        let mut body = json!({ (field): 1, "option": "b" });
        let vote = parse_proposal_vote(&body, field).unwrap();
        assert_eq!(vote, (1, ProposalResult::B));
        body["effects"] = json!([]);
        assert!(parse_proposal_vote(&body, field).is_err());
        let shelve = json!({ (field): 1, "option": "shelved" });
        assert!(parse_proposal_vote(&shelve, field).is_err());
    }
    let (mut service, _) = first_council();
    let rejected = service.proposal_resolve(1, ProposalResult::Shelved);
    assert!(rejected.is_err());
    let card = service.proposal_status().pending.unwrap();
    let forged = SimCommand::ResolveProposal {
        proposal_id: card.proposal_id,
        result: ProposalResult::Shelved,
        arrived_tick: card.arrived_tick,
        template_id: card.template_id,
        template_version: 1,
        effects: Vec::new(),
    };
    assert!(service.dispatch(forged).is_err());
    assert!(service.proposal_status().pending.is_some());
    assert!(service.engine.state().ai_proposal_history.is_empty());
}
