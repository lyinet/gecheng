use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use sim_protocol::{AdvisorFreeQuestionRequest, AdvisorQueryKind, SimSpeed};
use tempfile::TempDir;

use super::*;
use crate::ai_advisor::AiAdvisor;
use crate::save_repository::LocalSaveRepository;
use crate::service::SimService;

const CITY: &str = "river-hill-47";
const DISPLAY_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Default)]
struct Clock(Arc<AtomicU64>);

impl Clock {
    fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::Relaxed);
    }
}

impl SimClock for Clock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

fn recorder(dir: &TempDir, clock: &Clock) -> PlaytestRecorder {
    PlaytestRecorder::with_clock(
        dir.path(),
        || false,
        clock.clone(),
        || NaiveDate::from_ymd_opt(2026, 3, 9).unwrap(),
    )
}

fn service(dir: &TempDir, clock: &Clock) -> SimService {
    SimService::new_with_clock_and_repository(
        [6; 32],
        CITY,
        clock.clone(),
        LocalSaveRepository::new(dir.path().join("saves")),
    )
    .unwrap()
}

fn read(dir: &TempDir) -> Value {
    let bytes = fs::read(dir.path().join("playtest-metrics.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn sample<'a>(tick: u64) -> Observation<'a> {
    Observation {
        tick,
        population: 0,
        treasury_cents: 1,
        monthly_records: &[],
        proposal_history: &[],
    }
}

fn month(net_cents: i64) -> MonthRecord {
    MonthRecord {
        year: 1,
        month: 1,
        residential_tax_cents: net_cents,
        commercial_tax_cents: 0,
        industrial_tax_cents: 0,
        ai_tax_cents: 0,
        road_upkeep_cents: 0,
        one_time_cents: None,
        net_cents,
    }
}

fn proposal(proposal_id: u64, result: ProposalResult) -> ProposalHistoryEntry {
    ProposalHistoryEntry {
        proposal_id,
        template_id: "river".into(),
        result,
        arrived_tick: 1,
        resolved_tick: 10,
    }
}

#[test]
fn writes_all_session_fields() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::default();
    clock.advance(5000);
    let mut recorder = recorder(&dir, &clock);
    recorder.observe(sample(100));
    clock.advance(4200);
    recorder.observe(Observation {
        population: 1,
        monthly_records: &[month(0)],
        ..sample(103)
    });
    let history = [
        proposal(1, ProposalResult::A),
        proposal(2, ProposalResult::Shelved),
    ];
    clock.advance(8000);
    recorder.observe(Observation {
        population: 2,
        treasury_cents: 0,
        monthly_records: &[month(1)],
        proposal_history: &history,
        ..sample(110)
    });
    let index = recorder.current_index().unwrap();
    recorder.count_ai(index, &AdvisorMode::LocalRules);
    recorder.count_ai(index, &AdvisorMode::RemoteLlm);
    recorder.count_ai(index, &AdvisorMode::RemoteLlm);
    let saved = read(&dir);
    assert_eq!(saved["sessions"][0]["ai_calls_local"], 1);
    assert_eq!(saved["sessions"][0]["ai_calls_remote"], 2);
    clock.advance(18_000);
    recorder.observe(Observation {
        population: 3,
        treasury_cents: -1,
        monthly_records: &[month(2)],
        proposal_history: &history,
        ..sample(115)
    });
    recorder.finish();
    let raw = fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
    assert!(!raw.contains(&history[1].template_id));
    for field in [
        "template_id",
        "proposal_id",
        "arrived_tick",
        "resolved_tick",
        "result",
        r#""shelved""#,
    ] {
        assert!(!raw.contains(field));
    }
    assert_eq!(
        read(&dir),
        json!({
            "schema_version": 1,
            "sessions": [{
                "started_on": "2026-03-09",
                "duration_real_seconds": 30,
                "duration_ticks": 15,
                "first_resident": {"real_seconds": 4, "ticks": 3},
                "first_monthly_profit": {"real_seconds": 12, "ticks": 10},
                "bankruptcy_count": 1,
                "ai_calls_remote": 2,
                "ai_calls_local": 1,
                "proposals_shelved": 1,
                "key_configured": false
            }]
        })
    );
}

#[test]
fn load_and_restart_preserve_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::default();
    let mut sim = service(&dir, &clock);
    sim.set_playtest_recorder(recorder(&dir, &clock));
    sim.advance_ticks(4).unwrap();
    let payload = sim.encode_payload().unwrap();
    clock.advance(7000);
    assert!(sim.load_payload(&[]).is_err());
    sim.load_payload(&payload).unwrap();
    let file = read(&dir);
    let sessions = file["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["duration_real_seconds"], 7);
    assert_eq!(sessions[0]["duration_ticks"], 4);
    assert_eq!(sessions[1]["duration_ticks"], 0);
    clock.advance(2000);
    sim.advance_ticks(1).unwrap();
    drop(sim);

    let mut restarted = service(&dir, &clock);
    restarted.set_playtest_recorder(recorder(&dir, &clock));
    let file = read(&dir);
    let after = file["sessions"].as_array().unwrap();
    assert_eq!(after.len(), 3);
    assert_eq!(after[0], sessions[0]);
    assert_eq!(after[1]["duration_ticks"], 1);
    assert_eq!(after[1]["duration_real_seconds"], 2);
    assert_eq!(after[2]["duration_real_seconds"], 0);
}

#[test]
fn stores_only_configuration_flag_and_no_city_identifiers() {
    const NAME: &str = "栖霞石桥镇";
    const PLACEHOLDER: &str = "demo-token-value";
    let dir = tempfile::tempdir().unwrap();
    let advisor = AiAdvisor::new(dir.path().to_owned());
    let mut sim = service(&dir, &Clock::default());
    sim.set_playtest_recorder(advisor.playtest_recorder(dir.path().to_owned()));
    assert_eq!(read(&dir)["sessions"][0]["key_configured"], false);

    let mut config = advisor.config_view().unwrap().config;
    config.enabled = false;
    config.base_url = "https://example.invalid/v1".into();
    config.model = "sample-setting-value".into();
    config.daily_limit = 5;
    let request = serde_json::from_value(json!([config, PLACEHOLDER])).unwrap();
    assert!(advisor.save_config(request).unwrap().key_configured);
    let map = sim.engine().state().map_id.clone();
    sim.new_city(NAME, &map, DISPLAY_VERSION).unwrap();
    let file = read(&dir);
    assert_eq!(file["sessions"][0]["key_configured"], true);
    assert_eq!(file["sessions"][1]["key_configured"], true);
    let raw = fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
    for excluded in [NAME, CITY, "city_id", "city_name", PLACEHOLDER] {
        assert!(!raw.contains(excluded));
    }
    assert!(!advisor.clear_key().unwrap().key_configured);
    drop(sim);
    let file = read(&dir);
    assert_eq!(file["sessions"][0]["key_configured"], true);
    assert_eq!(file["sessions"][1]["key_configured"], false);
}

#[test]
fn new_city_finishes_elapsed_time_and_restarts_at_zero() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::default();
    let mut sim = service(&dir, &clock);
    sim.set_playtest_recorder(recorder(&dir, &clock));
    let map = sim.engine().state().map_id.clone();
    sim.advance_ticks(6).unwrap();
    clock.advance(7500);
    sim.new_city("青石湾", &map, DISPLAY_VERSION).unwrap();
    let file = read(&dir);
    let sessions = file["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["duration_real_seconds"], 7);
    assert_eq!(sessions[0]["duration_ticks"], 6);
    assert_eq!(sessions[1]["duration_real_seconds"], 0);
    assert_eq!(sessions[1]["duration_ticks"], 0);
}

#[test]
fn multi_month_batch_preserves_frame_and_records_first_profit() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::default();
    let mut plain = service(&dir, &clock);
    let mut measured = service(&dir, &clock);
    // 同一份月中存档，已有住宅税待结算，距离首次月结还有 150 Tick。
    plain.advance_ticks(150).unwrap();
    let mut state = plain.engine().state().clone();
    state.acc_tax_r = 100 * 3_000_000;
    let payload = sim_core::save::encode_state_payload(&state).unwrap();
    plain.load_payload(&payload).unwrap();
    measured.load_payload(&payload).unwrap();
    measured.set_playtest_recorder(recorder(&dir, &clock));
    clock.advance(7000);

    let plain_frame = plain.advance_ticks(900).unwrap().unwrap();
    let measured_frame = measured.advance_ticks(900).unwrap().unwrap();
    // 读档后序号归零，四段分别在 Tick 300、600、900 和 1050 出帧。
    assert_eq!(plain_frame.state_seq, 4);
    assert_eq!(measured_frame.state_seq, plain_frame.state_seq);
    let expected_frame = serde_json::to_value(plain_frame).unwrap();
    let actual_frame = serde_json::to_value(measured_frame).unwrap();
    assert_eq!(actual_frame, expected_frame);
    let expected = plain.encode_payload().unwrap();
    assert_eq!(measured.encode_payload().unwrap(), expected);
    let months = &measured.engine().state().monthly_records;
    assert_eq!(months.len(), 3);
    assert!(months[0].net_cents > 0);
    drop(measured);
    let session = &read(&dir)["sessions"][0];
    assert_eq!(session["duration_ticks"], 900);
    assert_eq!(
        session["first_monthly_profit"],
        json!({"real_seconds": 7, "ticks": 150})
    );
}

#[test]
fn bankruptcy_counts_crossings_and_rebases_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::default();
    let mut recorder = recorder(&dir, &clock);
    recorder.observe(sample(0));
    for (balance, expected) in [(0, 1), (-2, 1), (0, 1), (1, 1), (-1, 2)] {
        clock.advance(30_000);
        recorder.observe(Observation {
            treasury_cents: balance,
            ..sample(0)
        });
        assert_eq!(read(&dir)["sessions"][0]["bankruptcy_count"], expected);
    }
    recorder.observe(sample(0));
    recorder.finish();
    recorder.observe(Observation {
        treasury_cents: -1,
        ..sample(80)
    });
    assert_eq!(read(&dir)["sessions"][1]["bankruptcy_count"], 0);
}

#[test]
fn loaded_milestones_start_at_zero_and_old_shelves_are_excluded() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::default();
    let mut recorder = recorder(&dir, &clock);
    let history = [
        proposal(1, ProposalResult::Shelved),
        proposal(2, ProposalResult::Shelved),
    ];
    recorder.observe(Observation {
        population: 3,
        monthly_records: &[month(1), month(0)],
        proposal_history: &history[..1],
        ..sample(90)
    });
    clock.advance(30_000);
    recorder.observe(Observation {
        proposal_history: &history,
        ..sample(89)
    });
    let session = &read(&dir)["sessions"][0];
    let zero = json!({"real_seconds": 0, "ticks": 0});
    assert_eq!(session["first_resident"], zero);
    assert_eq!(session["first_monthly_profit"], zero);
    assert_eq!(session["duration_ticks"], 0);
    assert_eq!(session["proposals_shelved"], 1);
}

#[test]
fn paused_pump_refreshes_elapsed_time_and_configuration_at_interval() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::default();
    let mut sim = service(&dir, &clock);
    let configured = Arc::new(AtomicBool::new(false));
    let current = Arc::clone(&configured);
    sim.set_playtest_recorder(PlaytestRecorder::with_clock(
        dir.path(),
        move || current.load(Ordering::Relaxed),
        clock.clone(),
        || NaiveDate::from_ymd_opt(2026, 3, 9).unwrap(),
    ));
    sim.set_speed(SimSpeed::Paused).unwrap();
    let start = read(&dir);
    assert_eq!(start["sessions"][0]["key_configured"], false);
    assert_eq!(start["sessions"][0]["first_resident"], Value::Null);
    assert_eq!(start["sessions"][0]["first_monthly_profit"], Value::Null);
    configured.store(true, Ordering::Relaxed);
    clock.advance(29_999);
    sim.pump(DISPLAY_VERSION).unwrap();
    assert_eq!(read(&dir), start);
    clock.advance(1);
    sim.pump(DISPLAY_VERSION).unwrap();
    let session = &read(&dir)["sessions"][0];
    assert_eq!(session["duration_real_seconds"], 30);
    assert_eq!(session["duration_ticks"], 0);
    assert_eq!(session["key_configured"], true);
}

#[test]
fn counts_local_advice_and_discards_stale_answers() {
    let dir = tempfile::tempdir().unwrap();
    let advisor = AiAdvisor::new(dir.path().to_owned());
    let clock = Clock::default();
    let mut sim = service(&dir, &clock);
    sim.set_playtest_recorder(recorder(&dir, &clock));
    sim.advisor_diagnose(AdvisorQueryKind::DiagnoseBottleneck)
        .unwrap();
    let epoch = sim.engine().city_epoch();
    let service = Mutex::new(sim);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for city_epoch in [epoch, epoch + 1] {
        let request = AdvisorFreeQuestionRequest {
            city_epoch,
            question: "怎样改善交通？".into(),
        };
        let answer = runtime
            .block_on(advisor.free_question(&service, request))
            .unwrap();
        assert_eq!(answer.answer.is_empty(), city_epoch != epoch);
    }
    service.lock().unwrap().reset([2; 32], CITY).unwrap();
    let file = read(&dir);
    assert_eq!(file["sessions"][0]["ai_calls_local"], 2);
    assert_eq!(file["sessions"][0]["ai_calls_remote"], 0);
    assert_eq!(file["sessions"][1]["ai_calls_local"], 0);
}

#[test]
fn preserves_corrupt_or_unknown_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    for original in ["{", r#"{"schema_version":2,"sessions":[]}"#] {
        fs::write(&path, original).unwrap();
        let mut recorder = recorder(&dir, &Clock::default());
        recorder.observe(sample(0));
        recorder.finish();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
}

#[test]
fn write_failure_does_not_block_reset() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("occupied");
    let recorder = PlaytestRecorder::new(&blocked, || false);
    fs::write(&blocked, "occupied").unwrap();
    let mut sim = service(&dir, &Clock::default());
    sim.set_playtest_recorder(recorder);
    sim.advance_ticks(1).unwrap();
    sim.reset([4; 32], CITY).unwrap();
    assert_eq!(sim.engine().state().tick, 0);
    assert_eq!(fs::read_to_string(blocked).unwrap(), "occupied");
}

#[test]
fn late_rewrite_counts_in_originating_session() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Clock::default();
    let mut sim = service(&dir, &clock);
    sim.set_playtest_recorder(recorder(&dir, &clock));
    let origin = sim.playtest_index();
    sim.reset([3; 32], CITY).unwrap();
    clock.advance(4000);
    sim.count_ai(origin, &AdvisorMode::RemoteLlm);
    let file = read(&dir);
    assert_eq!(file["sessions"][0]["ai_calls_remote"], 1);
    assert_eq!(file["sessions"][0]["duration_real_seconds"], 0);
    assert_eq!(file["sessions"][1]["ai_calls_remote"], 0);
    assert_eq!(file["sessions"][1]["duration_real_seconds"], 4);
}
