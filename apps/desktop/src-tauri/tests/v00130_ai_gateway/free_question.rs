use std::io;
use std::sync::{mpsc, Arc, Mutex};

use serde_json::json;
use sim_protocol::types::{
    AdvisorFreeQuestionRequest, AdvisorFreeQuestionResponse, AdvisorMode, AiConfigUpdateRequest,
    AiFallbackReason, IpcErrorCode,
};
use tauri::async_runtime::block_on;

use super::{envelope, test_connection, with_stub, AiSecretsStore, Reply, VALID};
use crate::ai_advisor::AiAdvisor;
use crate::service::{SimService, DEFAULT_CITY_SEED};
use crate::DISPLAY_VERSION;

fn measured(content: &str, prompt: u64, completion: u64) -> String {
    json!({
        "choices": [{"message": {"content": content}}],
        "usage": {"prompt_tokens": prompt, "completion_tokens": completion}
    })
    .to_string()
}

fn measured_reply(content: &'static str) -> Reply {
    Reply::OnRequest(Box::new(move |_| measured(content, 17, 8)))
}

fn set_limit(store: &AiSecretsStore, daily_limit: u32) {
    let (view, _) = store.load_view().unwrap();
    let mut config = view.config;
    config.daily_limit = daily_limit;
    store
        .save(AiConfigUpdateRequest {
            config,
            api_key: None,
        })
        .unwrap();
}

fn service() -> Arc<Mutex<SimService>> {
    let sim = SimService::new(DEFAULT_CITY_SEED, "city-a").unwrap();
    Arc::new(Mutex::new(sim))
}

fn load_city_b(service: &Mutex<SimService>) {
    let other = SimService::new(DEFAULT_CITY_SEED, "city-b").unwrap();
    let payload = other.encode_payload().unwrap();
    // 回调在网关等待 HTTP 时执行。只要跨 await 持有服务锁，这里就会失败。
    let mut sim = service.try_lock().unwrap();
    sim.load_payload(&payload).unwrap();
    assert_eq!(sim.ai_city_id(), "city-b");
}

fn question(service: &Mutex<SimService>) -> AdvisorFreeQuestionRequest {
    AdvisorFreeQuestionRequest {
        question: "  如何改善供电？  ".into(),
        city_epoch: service.lock().unwrap().ai_city_epoch(),
    }
}

fn ask(advisor: &AiAdvisor, service: &Mutex<SimService>) -> AdvisorFreeQuestionResponse {
    block_on(advisor.free_question(service, question(service))).unwrap()
}

fn assert_local(advisor: &AiAdvisor, service: &Mutex<SimService>, reason: AiFallbackReason) {
    let response = ask(advisor, service);
    let sim = service.lock().unwrap();
    assert_eq!(response.city_epoch, sim.ai_city_epoch());
    assert_eq!(response.mode, AdvisorMode::LocalRules);
    assert_eq!(response.answer, sim.ai_local_summary());
    assert_eq!(response.fallback_reason, Some(reason));
}

fn assert_discarded(response: AdvisorFreeQuestionResponse, epoch: u32) {
    assert_eq!(response.city_epoch, epoch);
    assert_eq!(response.mode, AdvisorMode::LocalRules);
    assert!(response.answer.is_empty());
    assert_eq!(response.fallback_reason, None);
}

#[test]
fn remote_summary_charges_supplier_usage_once() -> io::Result<()> {
    with_stub([measured_reply(VALID)], |store| {
        let advisor = AiAdvisor::with_store(store);
        let sim = service();
        let mut request = question(&sim);
        let epoch = request.city_epoch;
        request.question = format!("  {}  ", "城".repeat(200));
        let response = block_on(advisor.free_question(&sim, request)).unwrap();
        assert_eq!(response.mode, AdvisorMode::RemoteLlm);
        assert_eq!(response.city_epoch, epoch);
        assert_eq!(response.answer, "正常");
        assert_eq!(response.fallback_reason, None);
        assert_eq!(advisor.usage_today().unwrap().used_today, 1);
        let city = advisor.city_quota_status(&sim).unwrap();
        assert_eq!(city.city_id, "city-a");
        assert_eq!(city.tokens_used, 25);
    })
}

#[test]
fn missing_usage_counts_request_and_response_characters_once() -> io::Result<()> {
    let (send, recv) = mpsc::channel();
    let reply = Reply::OnRequest(Box::new(move |chars| {
        let mut body = envelope(VALID);
        if (chars + body.chars().count()).is_multiple_of(2) {
            body.push(' ');
        }
        let estimate = (chars + body.chars().count()).div_ceil(2) as u64;
        send.send(estimate).unwrap();
        body
    }));
    with_stub([reply], |store| {
        let advisor = AiAdvisor::with_store(store);
        let sim = service();
        assert_eq!(ask(&advisor, &sim).mode, AdvisorMode::RemoteLlm);
        let city = advisor.city_quota_status(&sim).unwrap();
        assert_eq!(city.tokens_used, recv.try_recv().unwrap());
        assert_eq!(advisor.usage_today().unwrap().used_today, 1);
    })
}

#[test]
fn invalid_and_stale_questions_never_send_or_charge() -> io::Result<()> {
    with_stub([], |store| {
        let advisor = AiAdvisor::with_store(store);
        let sim = service();
        for text in [" \n　 ".to_owned(), "城".repeat(201)] {
            let mut request = question(&sim);
            request.question = text;
            let error = block_on(advisor.free_question(&sim, request)).unwrap_err();
            assert_eq!(error.code, IpcErrorCode::InvalidArgument);
        }
        let mut stale = question(&sim);
        stale.city_epoch += 1;
        let epoch = stale.city_epoch;
        let response = block_on(advisor.free_question(&sim, stale)).unwrap();
        assert_discarded(response, epoch);
        assert_eq!(advisor.usage_today().unwrap().used_today, 0);
        assert_eq!(advisor.city_quota_status(&sim).unwrap().tokens_used, 0);
    })
}

#[test]
fn city_switch_discards_late_answer_and_prevents_stale_retry() -> io::Result<()> {
    for content in [VALID, "{"] {
        let sim = service();
        let switch = sim.clone();
        let reply = Reply::OnRequest(Box::new(move |_| {
            load_city_b(&switch);
            measured(content, 20, 11)
        }));
        with_stub([reply], |store| {
            let advisor = AiAdvisor::with_store(store.clone());
            let epoch = question(&sim).city_epoch;
            assert_discarded(ask(&advisor, &sim), epoch);
            assert_eq!(question(&sim).city_epoch, epoch + 1);
            assert_eq!(advisor.usage_today().unwrap().used_today, 1);
            assert_eq!(store.quota.city_status("city-a").unwrap().tokens_used, 31);
            assert_eq!(advisor.city_quota_status(&sim).unwrap().tokens_used, 0);
        })?;
    }
    Ok(())
}

#[test]
fn new_city_discards_late_answer_even_with_same_city_id() -> io::Result<()> {
    let sim = service();
    let switch = sim.clone();
    let reply = Reply::OnRequest(Box::new(move |_| {
        let mut current = switch.try_lock().unwrap();
        current.new_city("乙城", "plain", DISPLAY_VERSION).unwrap();
        measured(VALID, 10, 7)
    }));
    with_stub([reply], |store| {
        let advisor = AiAdvisor::with_store(store);
        let epoch = question(&sim).city_epoch;
        assert_discarded(ask(&advisor, &sim), epoch);
        assert_eq!(question(&sim).city_epoch, epoch + 1);
        assert_eq!(advisor.usage_today().unwrap().used_today, 1);
        let city = advisor.city_quota_status(&sim).unwrap();
        assert_eq!(city.city_id, "city-a");
        assert_eq!(city.tokens_used, 17);
    })
}

#[test]
fn probes_and_questions_share_the_daily_limit() -> io::Result<()> {
    with_stub([Reply::Content("{}")], |store| {
        set_limit(&store, 1);
        let advisor = AiAdvisor::with_store(store.clone());
        let sim = service();
        assert!(block_on(test_connection(store.clone())).ok);
        assert_local(&advisor, &sim, AiFallbackReason::DailyQuotaExhausted);
        let denied = block_on(test_connection(store));
        assert_eq!(denied.reason, Some(AiFallbackReason::DailyQuotaExhausted));
        assert_eq!(advisor.usage_today().unwrap().used_today, 1);
        assert_eq!(advisor.city_quota_status(&sim).unwrap().tokens_used, 0);
    })
}

#[test]
fn zero_limit_disables_questions_and_probes() -> io::Result<()> {
    with_stub([], |store| {
        set_limit(&store, 0);
        let advisor = AiAdvisor::with_store(store.clone());
        assert_local(&advisor, &service(), AiFallbackReason::NotConfigured);
        let result = block_on(test_connection(store));
        assert_eq!(result.reason, Some(AiFallbackReason::NotConfigured));
        let usage = advisor.usage_today().unwrap();
        assert_eq!((usage.used_today, usage.daily_limit), (0, 0));
    })
}

#[test]
fn retry_charges_both_attempts_and_obeys_daily_limit() -> io::Result<()> {
    with_stub([measured_reply("{"), measured_reply(VALID)], |store| {
        let sim = service();
        set_limit(&store, 2);
        let advisor = AiAdvisor::with_store(store);
        assert_eq!(ask(&advisor, &sim).answer, "正常");
        assert_local(&advisor, &sim, AiFallbackReason::DailyQuotaExhausted);
        assert_eq!(advisor.usage_today().unwrap().used_today, 2);
        assert_eq!(advisor.city_quota_status(&sim).unwrap().tokens_used, 50);
    })?;
    with_stub([measured_reply("{")], |store| {
        set_limit(&store, 1);
        let advisor = AiAdvisor::with_store(store);
        let sim = service();
        assert_local(&advisor, &sim, AiFallbackReason::DailyQuotaExhausted);
        assert_eq!(advisor.usage_today().unwrap().used_today, 1);
        assert_eq!(advisor.city_quota_status(&sim).unwrap().tokens_used, 25);
    })
}

#[test]
fn city_limit_blocks_retry_and_follow_up_but_not_another_city() -> io::Result<()> {
    let first = Reply::OnRequest(Box::new(|_| measured("{", 199_999, 1)));
    with_stub([first, measured_reply(VALID)], |store| {
        let advisor = AiAdvisor::with_store(store);
        let sim = service();
        assert_local(&advisor, &sim, AiFallbackReason::CityQuotaExhausted);
        assert_local(&advisor, &sim, AiFallbackReason::CityQuotaExhausted);
        let city = advisor.city_quota_status(&sim).unwrap();
        assert!(city.exhausted);
        assert_eq!(city.tokens_used, 200_000);
        assert_eq!(advisor.usage_today().unwrap().used_today, 1);
        load_city_b(&sim);
        assert_eq!(ask(&advisor, &sim).mode, AdvisorMode::RemoteLlm);
        assert_eq!(advisor.city_quota_status(&sim).unwrap().tokens_used, 25);
        assert_eq!(advisor.usage_today().unwrap().used_today, 2);
    })
}

#[test]
fn quota_write_failure_prevents_network_access() -> io::Result<()> {
    with_stub([], |store| {
        let mut store = Arc::into_inner(store).unwrap();
        // 密钥仍可读取。悬空目录链接使读取配额时得到 NotFound，随后创建目录失败。
        let blocked = store.dir.join("blocked");
        #[cfg(unix)]
        std::os::unix::fs::symlink(store.dir.join("missing"), &blocked).unwrap();
        #[cfg(not(unix))]
        std::fs::write(&blocked, b"file").unwrap();
        store.quota = crate::ai_quota::AiQuotaStore::new(blocked);
        let advisor = AiAdvisor::with_store(Arc::new(store));
        assert_local(&advisor, &service(), AiFallbackReason::ConnectionFailed);
    })
}

#[test]
fn auth_error_and_timeout_fall_back_and_charge_request_tokens() -> io::Result<()> {
    // 三次提问的请求体相同，用第一次实际收到的字符数核对失败时的估算。
    let (send, recv) = mpsc::channel();
    let first = Reply::OnRequest(Box::new(move |chars| {
        send.send(chars.div_ceil(2) as u64).unwrap();
        measured(VALID, 17, 8)
    }));
    with_stub([first, Reply::Status(401), Reply::StallBody], |store| {
        let sim = service();
        let advisor = AiAdvisor::with_store(store);
        assert_eq!(ask(&advisor, &sim).mode, AdvisorMode::RemoteLlm);
        let estimate = recv.try_recv().unwrap();
        let tokens = || advisor.city_quota_status(&sim).unwrap().tokens_used;
        assert_eq!(tokens(), 25);
        assert_local(&advisor, &sim, AiFallbackReason::AuthFailed);
        assert_eq!(tokens(), 25 + estimate);
        assert_local(&advisor, &sim, AiFallbackReason::Timeout);
        assert_eq!(tokens(), 25 + 2 * estimate);
        assert_eq!(advisor.usage_today().unwrap().used_today, 3);
    })
}
