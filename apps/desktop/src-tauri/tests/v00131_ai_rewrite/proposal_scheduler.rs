use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use sim_protocol::{PendingProposal, ProposalResult};

use super::{envelope, run, scheduler, Fixture};
use crate::ai_buzz::{process_buzz, process_proposal, BuzzScheduler, BuzzWindow};
use crate::ai_rewrite::{rewrite_proposal, RewriteSource};
use crate::save_repository::{LocalSaveRepository, DEFAULT_SAVE_SLOT};
use crate::service::{ProposalRewriteTask, SimService, DEFAULT_CITY_SEED};

const TITLE: &str = "街坊共议社区更新";
const OPTION_A: &str = "先行试点";
const OPTION_B: &str = "扩大征询范围";

type SharedSim = Arc<Mutex<SimService>>;

fn response(template_id: &str) -> Value {
    json!({
        "template_id": template_id,
        "title": TITLE,
        "background": "居民希望改善街区环境",
        "option_a": OPTION_A,
        "option_b": OPTION_B
    })
}

fn registered(mut sim: SimService) -> (SharedSim, ProposalRewriteTask, PendingProposal) {
    let status = sim.proposal_status();
    let card = status.pending.unwrap();
    let task = sim.take_proposal_task().unwrap();
    assert!(sim.take_proposal_task().is_none());
    assert_eq!(task.city_epoch, status.city_epoch);
    assert_eq!(task.proposal_id, card.proposal_id);
    assert_eq!(task.selected_template_id, card.template_id);
    let selected = task
        .candidates
        .iter()
        .find(|item| item.template_id == card.template_id)
        .unwrap();
    assert_eq!(selected.title, card.topic);
    assert_eq!(selected.option_a, card.option_a);
    assert_eq!(selected.option_b, card.option_b);
    assert!(task
        .candidates
        .iter()
        .all(|item| item.background.is_empty()));
    (Arc::new(Mutex::new(sim)), task, card)
}

#[test]
fn remote_proposal_updates_only_card_text() {
    run(async {
        let (service, task, mut expected) = registered(SimService::first_buzz_for_test());
        let fixture = Fixture::ok(response(&task.selected_template_id));
        let city = task.city_id.clone();
        let message = json!({ "candidates": task.candidates });
        let id = task.proposal_id;
        let effects = service.lock().unwrap().proposal_effects_for_test(id);
        let window = BuzzWindow::new(|| 0);
        process_proposal(&service, task, fixture.store.clone(), &window).await;
        let request = fixture.user_message();
        assert_eq!(request, message);
        let mut ids = Vec::new();
        for item in request["candidates"].as_array().unwrap() {
            ids.push(item["template_id"].as_str().unwrap());
            for field in ["title", "option_a", "option_b"] {
                assert!(!item[field].as_str().unwrap().trim().is_empty());
            }
        }
        ids.sort_unstable();
        assert_eq!(ids, ["city_festival", "city_invest"]);
        assert!(ids.contains(&expected.template_id.as_str()));
        assert_eq!(fixture.usage_for(&city), (1, 21));
        expected.topic = TITLE.into();
        expected.option_a = OPTION_A.into();
        expected.option_b = OPTION_B.into();
        let sim = service.lock().unwrap();
        assert_eq!(sim.proposal_status().pending, Some(expected));
        assert_eq!(sim.proposal_effects_for_test(id), effects);
        assert!(sim.engine().state().ai_proposal_history.is_empty());
    });
}

#[test]
fn another_candidate_cannot_replace_the_selected_template() {
    run(async {
        let (service, mut task, local) = registered(SimService::first_buzz_for_test());
        let mut other = task.candidates[0].clone();
        other.template_id = "sample-setting-value".into();
        let fixture = Fixture::ok(response(&other.template_id));
        task.candidates.push(other);
        let window = BuzzWindow::new(|| 0);
        process_proposal(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(1);
        assert_eq!(
            service.lock().unwrap().proposal_status().pending,
            Some(local)
        );
    });
}

#[test]
fn remote_choice_of_another_registered_template_keeps_local_card() {
    run(async {
        let (service, task, local) = registered(SimService::first_buzz_for_test());
        let other = task
            .candidates
            .iter()
            .find(|item| item.template_id != local.template_id)
            .unwrap();
        let fixture = Fixture::ok(response(&other.template_id));
        let result = rewrite_proposal(
            fixture.store.clone(),
            &task.candidates,
            &task.selected_template_id,
            Some(&task.city_id),
        )
        .await;
        fixture.assert_requests(1);
        assert_eq!(result.source, RewriteSource::Remote);
        assert_eq!(
            result.value.as_ref().unwrap().template_id,
            other.template_id
        );
        let mut sim = service.lock().unwrap();
        sim.apply_proposal_rewrite(&task, result);
        assert_eq!(sim.proposal_status().pending, Some(local));
    });
}

#[test]
fn malformed_proposal_reply_keeps_local_card_and_counts_as_a_call() {
    run(async {
        let window = BuzzWindow::new(|| 0);
        for _ in 0..14 {
            assert!(window.admit());
        }
        let (service, task, local) = registered(SimService::first_buzz_for_test());
        let city = task.city_id.clone();
        let fixture = Fixture::new(200, envelope("sample-setting-value"), Duration::ZERO);
        process_proposal(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(1);
        assert_eq!(fixture.usage_for(&city), (1, 21));
        assert!(!window.admit());
        assert_eq!(
            service.lock().unwrap().proposal_status().pending,
            Some(local)
        );
    });
}

async fn reply_after(sim: SimService, change: impl Fn(&mut SimService) + Send + 'static) {
    let (service, task, _) = registered(sim);
    let city = task.city_id.clone();
    let pending = service.clone();
    let snapshot = |sim: &SimService| {
        let state = sim.engine().state();
        (
            sim.proposal_status(),
            state.ai_proposal_history.clone(),
            state.treasury_cents,
        )
    };
    let expected = Arc::new(Mutex::new(None));
    let before = expected.clone();
    let fixture = Fixture::with_before_reply(
        200,
        envelope(&response(&task.selected_template_id).to_string()),
        Duration::ZERO,
        move || {
            let mut sim = pending.try_lock().unwrap();
            change(&mut sim);
            *before.lock().unwrap() = Some(snapshot(&sim));
        },
    );
    let window = BuzzWindow::new(|| 0);
    process_proposal(&service, task, fixture.store.clone(), &window).await;
    fixture.assert_requests(1);
    assert_eq!(fixture.usage_for(&city), (1, 21));
    let actual = snapshot(&service.lock().unwrap());
    assert_eq!(actual, expected.lock().unwrap().take().unwrap());
}

#[test]
fn new_city_discards_in_flight_proposal() {
    run(reply_after(SimService::first_buzz_for_test(), |sim| {
        let epoch = sim.proposal_status().city_epoch;
        sim.new_city("新城", "plain", "0.0.13.1").unwrap();
        assert_ne!(sim.proposal_status().city_epoch, epoch);
        assert!(sim.proposal_status().pending.is_none());
    }));
}

#[test]
fn load_payload_discards_in_flight_proposal() {
    run(reply_after(SimService::first_buzz_for_test(), |sim| {
        let epoch = sim.proposal_status().city_epoch;
        sim.reload_buzz_for_test();
        assert_ne!(sim.proposal_status().city_epoch, epoch);
        assert!(sim.proposal_status().pending.is_none());
    }));
}

#[test]
fn load_game_protects_reissued_proposal_with_same_id() {
    let root = tempfile::tempdir().unwrap();
    let mut sim = SimService::new_with_repository(
        DEFAULT_CITY_SEED,
        "council",
        LocalSaveRepository::new(root.path()),
    )
    .unwrap();
    let saved = sim
        .save_game(DEFAULT_SAVE_SLOT, "0.0.13.1", 1_800_000_000_000)
        .unwrap();
    sim.publish_first_buzz_month_for_test();
    run(reply_after(sim, move |sim| {
        let original = sim.proposal_status();
        let loaded = sim.load_game(DEFAULT_SAVE_SLOT, "0.0.13.1").unwrap();
        assert_eq!(loaded.response.revision, saved.revision);
        assert_ne!(loaded.response.snapshot.city_epoch, original.city_epoch);
        assert!(sim.proposal_status().pending.is_none());
        sim.publish_first_buzz_month_for_test();
        assert_eq!(sim.proposal_status().pending, original.pending);
    }));
}

#[test]
fn vote_discards_in_flight_proposal() {
    run(reply_after(SimService::first_buzz_for_test(), |sim| {
        let id = sim.proposal_status().pending.unwrap().proposal_id;
        let vote = sim.proposal_resolve(id, ProposalResult::B).unwrap();
        assert!(vote.result.ok);
        assert!(sim.proposal_status().pending.is_none());
        let history = &sim.engine().state().ai_proposal_history;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].result, ProposalResult::B);
    }));
}

#[test]
fn automatic_shelving_discards_in_flight_proposal() {
    let (sim, expire) = SimService::council_with_expiry_for_test();
    run(reply_after(sim, move |sim| {
        expire(sim);
        assert!(sim.proposal_status().pending.is_none());
        let history = &sim.engine().state().ai_proposal_history;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].result, ProposalResult::Shelved);
    }));
}

#[test]
fn missing_selection_leaves_the_last_hourly_slot_free() {
    run(async {
        let window = BuzzWindow::new(|| 0);
        for _ in 0..14 {
            assert!(window.admit());
        }
        let (service, mut task, local) = registered(SimService::first_buzz_for_test());
        let city = task.city_id.clone();
        let fixture = Fixture::ok(response(&task.selected_template_id));
        task.candidates.clear();
        process_proposal(&service, task, fixture.store.clone(), &window).await;
        assert_eq!(
            service.lock().unwrap().proposal_status().pending,
            Some(local)
        );

        let (service, mut task, local) = registered(SimService::first_buzz_for_test());
        task.selected_template_id.clear();
        process_proposal(&service, task, fixture.store.clone(), &window).await;
        assert_eq!(
            service.lock().unwrap().proposal_status().pending,
            Some(local)
        );
        fixture.assert_requests(0);
        assert_eq!(fixture.usage_for(&city), (0, 0));
        assert!(window.admit());
        assert!(!window.admit());
    });
}

#[test]
fn one_dispatch_charges_buzz_and_proposal_separately() {
    run(async {
        let sim = SimService::first_buzz_for_test();
        let status = sim.proposal_status();
        let card = status.pending.unwrap();
        // 同一份响应只适用于提案。热搜格式回退仍占一个名额，也不能阻断提案。
        let fixture = Fixture::ok(response(&card.template_id));
        let service = Arc::new(Mutex::new(sim));
        let mut scheduler = BuzzScheduler::new(fixture.store.clone());
        scheduler.dispatch(&service, |sim| sim);
        let window = scheduler.finish_for_test().await;
        fixture.assert_requests(2);
        assert_eq!(fixture.usage().0, 2);
        let updated = service.lock().unwrap().proposal_status();
        assert_eq!(updated.current_buzz, status.current_buzz);
        assert_eq!(updated.pending.unwrap().topic, TITLE);
        for _ in 2..15 {
            assert!(window.admit());
        }
        assert!(!window.admit());
    });
}

#[test]
fn fifteen_buzz_calls_block_proposal_without_charging_usage() {
    run(async {
        let window = BuzzWindow::new(|| 0);
        let (service, task, local) = registered(SimService::first_buzz_for_test());
        let city = task.city_id.clone();
        let buzz = service.lock().unwrap().take_buzz_task().unwrap();
        let fixture = Fixture::ok(scheduler::response(&buzz));
        process_buzz(&service, buzz, fixture.store.clone(), &window).await;
        for _ in 1..15 {
            let mut sim = SimService::first_buzz_for_test();
            let buzz = sim.take_buzz_task().unwrap();
            process_buzz(&Mutex::new(sim), buzz, fixture.store.clone(), &window).await;
        }
        fixture.assert_requests(15);
        assert_eq!(fixture.usage_for(&city), (15, 15 * 21));
        process_proposal(&service, task, fixture.store.clone(), &window).await;
        assert_eq!(
            service.lock().unwrap().proposal_status().pending,
            Some(local)
        );
        fixture.assert_requests(15);
        assert_eq!(fixture.usage_for(&city), (15, 15 * 21));
    });
}
