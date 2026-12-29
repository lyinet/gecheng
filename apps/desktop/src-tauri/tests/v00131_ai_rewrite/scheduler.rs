use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use sim_protocol::BuzzHeadlines;

use super::{envelope, run, Fixture};
use crate::ai_buzz::{process_buzz, BuzzWindow};
use crate::playtest_metrics::PlaytestRecorder;
use crate::save_repository::{LocalSaveRepository, DEFAULT_SAVE_SLOT};
use crate::service::{BuzzTask, SimService, DEFAULT_CITY_SEED};

const REMOTE: [&str; 3] = ["街角绿意渐浓", "市民热议公交出行", "社区活动点亮街区"];

fn displayed(service: &Mutex<SimService>) -> Vec<String> {
    let status = service.lock().unwrap().proposal_status();
    match status.current_buzz.unwrap().headlines {
        BuzzHeadlines::Two(items) => items.to_vec(),
        BuzzHeadlines::Three(items) => items.to_vec(),
    }
}

fn published() -> (Arc<Mutex<SimService>>, BuzzTask) {
    let mut service = SimService::first_buzz_for_test();
    let task = service.take_buzz_task().unwrap();
    assert!(service.take_buzz_task().is_none());
    assert_eq!(task.batch, 1);
    assert_eq!(task.tick, 300);
    let service = Arc::new(Mutex::new(service));
    let local: Vec<_> = task
        .candidates
        .iter()
        .map(|item| item.text.clone())
        .collect();
    assert_eq!(displayed(&service), local);
    (service, task)
}

pub(super) fn response(task: &BuzzTask) -> Value {
    let headlines: Vec<_> = task
        .candidates
        .iter()
        .zip(REMOTE)
        .map(|(item, text)| json!({ "template_id": item.template_id, "text": text }))
        .collect();
    json!({ "headlines": headlines })
}

#[test]
fn current_epoch_updates_displayed_headlines() {
    run(async {
        let (service, task) = published();
        let fixture = Fixture::ok(response(&task));
        let count = task.candidates.len();
        let epoch = task.city_epoch;
        process_buzz(
            &service,
            task,
            fixture.store.clone(),
            &BuzzWindow::new(|| 0),
        )
        .await;
        fixture.assert_requests(1);
        assert_eq!(service.lock().unwrap().proposal_status().city_epoch, epoch);
        assert_eq!(displayed(&service), &REMOTE[..count]);
    });
}

#[test]
fn playtest_counts_only_sent_buzz_rewrites() {
    run(async {
        for valid_reply in [true, false] {
            let window = BuzzWindow::new(|| 0);
            for _ in 0..14 {
                assert!(window.admit());
            }
            // 未配置时保留最后一个名额，发出一次后下一局受 B6 限制。
            for (configured, expected) in [(false, 0), (true, 1), (true, 0)] {
                let dir = tempfile::tempdir().unwrap();
                let (service, task) = published();
                let local = displayed(&service);
                let count = task.candidates.len();
                let fixture = if valid_reply {
                    Fixture::ok(response(&task))
                } else {
                    Fixture::new(200, envelope("sample-setting-value"), Duration::ZERO)
                };
                fixture.configure(configured, |_| {});
                let recorder = PlaytestRecorder::new(dir.path(), move || configured);
                service.lock().unwrap().set_playtest_recorder(recorder);
                process_buzz(&service, task, fixture.store.clone(), &window).await;
                fixture.assert_requests(expected);
                if valid_reply && expected == 1 {
                    assert_eq!(displayed(&service), &REMOTE[..count]);
                } else {
                    assert_eq!(displayed(&service), local);
                }
                let bytes = std::fs::read(dir.path().join("playtest-metrics.json")).unwrap();
                let file: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(file["sessions"][0]["ai_calls_remote"], expected);
                assert_eq!(file["sessions"][0]["ai_calls_local"], 0);
            }
            assert!(!window.admit());
        }
    });
}

#[test]
fn sixteenth_call_stays_local_until_the_oldest_call_expires() {
    run(async {
        let now = Arc::new(AtomicU64::new(0));
        let clock = now.clone();
        let window = BuzzWindow::new(move || clock.load(Ordering::Relaxed));
        let (service, task) = published();
        let fixture = Fixture::ok(response(&task));
        let city = task.city_id.clone();
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        // 各次发刊来自独立的城市会话，进程窗口不随纪元重置。
        for i in 1..15 {
            now.store(i * 1_000, Ordering::Relaxed);
            let (service, task) = published();
            process_buzz(&service, task, fixture.store.clone(), &window).await;
        }
        fixture.assert_requests(15);
        assert_eq!(fixture.usage_for(&city), (15, 15 * 21));

        now.store(3_599_999, Ordering::Relaxed);
        let (service, task) = published();
        let local = displayed(&service);
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(15);
        assert_eq!(fixture.usage_for(&city), (15, 15 * 21));
        assert_eq!(displayed(&service), local);

        now.store(3_600_000, Ordering::Relaxed);
        let (service, task) = published();
        let count = task.candidates.len();
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(16);
        assert_eq!(fixture.usage_for(&city), (16, 16 * 21));
        assert_eq!(displayed(&service), &REMOTE[..count]);
        // 此时只有最早的名额过期，不能把整个窗口清空。
        assert!(!window.admit());
    });
}

#[test]
fn local_only_configuration_does_not_take_the_last_slot() {
    run(async {
        let window = BuzzWindow::new(|| 0);
        for _ in 0..14 {
            assert!(window.admit());
        }
        let (service, task) = published();
        let fixture = Fixture::ok(response(&task));
        let city = task.city_id.clone();
        let local = displayed(&service);
        fixture.configure(false, |_| {});
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        assert_eq!(displayed(&service), local);

        fixture.configure(true, |config| config.enabled = false);
        let (service, task) = published();
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        assert_eq!(displayed(&service), local);

        fixture.configure(true, |config| config.daily_limit = 0);
        let (service, task) = published();
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        assert_eq!(displayed(&service), local);
        fixture.assert_requests(0);
        assert_eq!(fixture.usage_for(&city), (0, 0));

        fixture.configure(true, |_| {});
        let (service, task) = published();
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(1);
        assert_eq!(fixture.usage_for(&city), (1, 21));
        assert!(!window.admit());
    });
}

#[test]
fn exhausted_daily_limit_leaves_the_last_hourly_slot_available() {
    run(async {
        let window = BuzzWindow::new(|| 0);
        for _ in 0..13 {
            assert!(window.admit());
        }
        let (service, task) = published();
        let fixture = Fixture::ok(response(&task));
        let city = task.city_id.clone();
        fixture.configure(true, |config| config.daily_limit = 1);
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        let (service, task) = published();
        let local = displayed(&service);
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(1);
        assert_eq!(fixture.usage_for(&city), (1, 21));
        assert_eq!(displayed(&service), local);

        fixture.configure(true, |_| {});
        let (service, task) = published();
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(2);
        assert_eq!(fixture.usage_for(&city), (2, 42));
        assert!(!window.admit());
    });
}

#[test]
fn malformed_reply_uses_the_last_slot_without_sending_a_sixteenth_request() {
    run(async {
        let window = BuzzWindow::new(|| 0);
        for _ in 0..14 {
            assert!(window.admit());
        }
        let (service, task) = published();
        let local = displayed(&service);
        let city = task.city_id.clone();
        let fixture = Fixture::new(200, envelope("sample-setting-value"), Duration::ZERO);
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(1);
        assert_eq!(fixture.usage_for(&city), (1, 21));
        assert_eq!(displayed(&service), local);
        assert!(!window.admit());
    });
}

async fn replace_before_reply(reload: bool) {
    let (service, task) = published();
    let epoch = task.city_epoch;
    let city = task.city_id.clone();
    let pending = service.clone();
    let fixture = Fixture::with_before_reply(
        200,
        envelope(&response(&task).to_string()),
        Duration::ZERO,
        move || {
            // 请求已读完，暂不回包。切城必须可以立即取得服务锁。
            let mut sim = pending.try_lock().unwrap();
            if reload {
                sim.reload_buzz_for_test();
            } else {
                sim.new_city("新城", "plain", "0.0.13.1").unwrap();
            }
            assert!(sim.proposal_status().current_buzz.is_none());
        },
    );
    process_buzz(
        &service,
        task,
        fixture.store.clone(),
        &BuzzWindow::new(|| 0),
    )
    .await;
    fixture.assert_requests(1);
    assert_eq!(fixture.usage_for(&city), (1, 21));
    let status = service.lock().unwrap().proposal_status();
    assert_ne!(status.city_epoch, epoch);
    assert!(status.current_buzz.is_none());
    assert!(status.buzz_history.is_empty());
}

#[test]
fn new_city_discards_an_in_flight_reply() {
    run(replace_before_reply(false));
}

#[test]
fn loading_payload_discards_an_in_flight_reply() {
    run(replace_before_reply(true));
}

#[test]
fn load_game_preserves_the_republished_issue_when_an_old_reply_arrives() {
    run(async {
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
        assert_eq!(saved.tick, 0);
        sim.publish_first_buzz_month_for_test();
        let task = sim.take_buzz_task().unwrap();
        let epoch = task.city_epoch;
        let issue = (task.batch, task.tick);
        let count = task.candidates.len();
        let city = task.city_id.clone();
        let service = Arc::new(Mutex::new(sim));
        let pending = service.clone();
        let fixture = Fixture::with_before_reply(
            200,
            envelope(&response(&task).to_string()),
            Duration::ZERO,
            move || {
                let mut sim = pending.try_lock().unwrap();
                let loaded = sim.load_game(DEFAULT_SAVE_SLOT, "0.0.13.1").unwrap();
                assert_eq!(loaded.response.revision, saved.revision);
                assert_ne!(loaded.response.snapshot.city_epoch, epoch);
                assert!(sim.proposal_status().current_buzz.is_none());
                // 回包前重新发出同一期号、同一 tick 的本地热搜。
                sim.publish_first_buzz_month_for_test();
                assert!(sim.proposal_status().current_buzz.is_some());
            },
        );
        let window = BuzzWindow::new(|| 0);
        process_buzz(&service, task, fixture.store.clone(), &window).await;
        fixture.assert_requests(1);
        assert_eq!(fixture.usage_for(&city), (1, 21));

        let fresh = service.lock().unwrap().take_buzz_task().unwrap();
        assert_ne!(fresh.city_epoch, epoch);
        assert_eq!((fresh.batch, fresh.tick), issue);
        assert_eq!(fresh.candidates.len(), count);
        let local: Vec<_> = fresh.candidates.into_iter().map(|item| item.text).collect();
        assert_ne!(local, &REMOTE[..count]);
        assert_eq!(displayed(&service), local);
        assert!(service
            .lock()
            .unwrap()
            .proposal_status()
            .buzz_history
            .is_empty());
    });
}
