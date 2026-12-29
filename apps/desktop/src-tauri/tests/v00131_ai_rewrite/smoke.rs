use std::fs;
use std::future::Future;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sim_protocol::{AiFallbackReason, AiProviderConfig};
use tokio::time::sleep;

use super::AiSecretsStore;
use crate::ai_rewrite::{
    rewrite_headlines, rewrite_proposal, Headline, Proposal, RewriteResult, RewriteSource,
};

const CITY: &str = "river";

#[path = "proposal_scheduler.rs"]
mod proposal_scheduler;
#[path = "scheduler.rs"]
mod scheduler;

fn run(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

fn envelope(content: &str) -> String {
    json!({
        "choices": [{"message": {"content": content}}],
        "usage": {"prompt_tokens": 13, "completion_tokens": 8}
    })
    .to_string()
}

async fn read_more(stream: &mut TcpStream, bytes: &mut Vec<u8>) {
    let mut buf = [0; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => panic!("请求提前结束"),
            Ok(n) => {
                bytes.extend_from_slice(&buf[..n]);
                return;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                sleep(Duration::from_millis(2)).await;
            }
            Err(_) => panic!("读取请求失败"),
        }
    }
}

async fn read_request(stream: &mut TcpStream) -> Value {
    let mut bytes = Vec::new();
    let end = loop {
        read_more(stream, &mut bytes).await;
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
    };
    let head = std::str::from_utf8(&bytes[..end]).unwrap();
    assert!(head.starts_with("POST /v1/chat/completions HTTP/"));
    let size = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .unwrap()
        .1
        .trim()
        .parse::<usize>()
        .unwrap();
    let start = end + 4;
    while bytes.len() < start + size {
        read_more(stream, &mut bytes).await;
    }
    let body = &bytes[start..start + size];
    assert!(!String::from_utf8_lossy(body).contains("demo-token-value"));
    serde_json::from_slice(body).unwrap()
}

async fn write_response(stream: &mut TcpStream, mut remaining: &[u8]) {
    while !remaining.is_empty() {
        match stream.write(remaining) {
            Ok(0) => panic!("响应提前结束"),
            Ok(n) => remaining = &remaining[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                sleep(Duration::from_millis(2)).await;
            }
            Err(_) => panic!("写入响应失败"),
        }
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    store: Arc<AiSecretsStore>,
    listener: TcpListener,
    connections: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<Value>>>,
    server: tokio::task::JoinHandle<()>,
}

impl Fixture {
    fn new(status: u16, response: String, delay: Duration) -> Self {
        Self::with_before_reply(status, response, delay, || {})
    }

    fn with_before_reply(
        status: u16,
        response: String,
        delay: Duration,
        before_reply: impl Fn() + Send + 'static,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(AiSecretsStore::new(dir.path()));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let socket = listener.try_clone().unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let accepted = Arc::clone(&connections);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        let server = tokio::spawn(async move {
            loop {
                let mut stream = match socket.accept() {
                    Ok((stream, _)) => stream,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        sleep(Duration::from_millis(2)).await;
                        continue;
                    }
                    Err(_) => panic!("接收连接失败"),
                };
                accepted.fetch_add(1, Ordering::Relaxed);
                stream.set_nonblocking(true).unwrap();
                let request = read_request(&mut stream).await;
                seen.lock().unwrap().push(request);
                before_reply();
                if status == 0 {
                    // 读完请求就断开，模拟未收到 HTTP 响应。
                    continue;
                }
                if !delay.is_zero() {
                    sleep(delay).await;
                }
                let reply = format!(
                    "HTTP/1.1 {status} Stub\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                );
                write_response(&mut stream, reply.as_bytes()).await;
            }
        });
        let fixture = Self {
            _dir: dir,
            store,
            listener,
            connections,
            requests,
            server,
        };
        fixture.configure(true, |_| {});
        fixture
    }

    fn ok(content: Value) -> Self {
        Self::new(200, envelope(&content.to_string()), Duration::ZERO)
    }

    fn configure(&self, configured: bool, edit: impl FnOnce(&mut AiProviderConfig)) {
        let (mut stored, _) = self.store.read_with_key().unwrap();
        stored.config.enabled = true;
        stored.config.base_url = format!("http://{}/v1/", self.listener.local_addr().unwrap());
        stored.config.model = "sample-setting-value".into();
        stored.config.daily_limit = 50;
        edit(&mut stored.config);
        let _ = stored.api_key.take();
        if configured {
            let value = String::from("demo-token-value");
            let _ = stored.api_key.replace(value);
        }
        self.store.write_file(&stored).unwrap();
        let (view, _) = self.store.load_view().unwrap();
        assert_eq!(view.config.base_url, stored.config.base_url);
        assert_eq!(view.key_configured, configured);
    }

    fn usage(&self) -> (u32, u64) {
        self.usage_for(CITY)
    }

    fn usage_for(&self, city: &str) -> (u32, u64) {
        let limit = self.store.load_view().unwrap().0.config.daily_limit;
        let quota = &self.store.quota;
        (
            quota.usage_today(limit).unwrap().used_today,
            quota.city_status(city).unwrap().tokens_used,
        )
    }

    fn assert_requests(&self, count: usize) {
        assert_eq!(self.connections.load(Ordering::Relaxed), count);
        assert_eq!(self.requests.lock().unwrap().len(), count);
        assert!(matches!(self.listener.accept(), Err(e) if e.kind() == ErrorKind::WouldBlock));
    }

    fn request_chars(&self) -> u64 {
        self.requests.lock().unwrap()[0].to_string().chars().count() as u64
    }

    fn user_message(&self) -> Value {
        self.assert_requests(1);
        let requests = self.requests.lock().unwrap();
        let body = &requests[0];
        assert!(body.as_object().unwrap().keys().all(|key| matches!(
            key.as_str(),
            "model" | "messages" | "max_tokens" | "temperature" | "response_format"
        )));
        assert_eq!(body["max_tokens"], 800);
        assert_eq!(body["model"], "sample-setting-value");
        assert!(body["temperature"].is_number());
        if let Some(format) = body.get("response_format") {
            assert_eq!(format, &json!({"type": "json_object"}));
        }
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "system");
        assert!(messages[0]["content"].as_str().unwrap().contains("JSON"));
        assert_eq!(messages[1]["role"], "user");
        let user = messages[1]["content"].as_str().unwrap();
        assert!(!user.contains("demo-token-value"));
        serde_json::from_str(user).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn headlines() -> Vec<Headline> {
    [
        ("park", "公园新增3处绿地"),
        ("bus", "公交线路延长"),
        ("port", "港区启用"),
    ]
    .into_iter()
    .map(|(id, text)| Headline {
        template_id: id.into(),
        text: text.into(),
    })
    .collect()
}

fn proposals() -> Vec<Proposal> {
    vec![
        Proposal {
            template_id: "park".into(),
            title: "公园建设".into(),
            background: String::new(),
            option_a: "建设".into(),
            option_b: "暂缓".into(),
        },
        Proposal {
            template_id: "bus".into(),
            title: "公交扩容".into(),
            background: "已有2条线路".into(),
            option_a: "增开班次".into(),
            option_b: "维持现状".into(),
        },
    ]
}

fn proposal_reply() -> Value {
    json!({
        "template_id": "bus", "title": "公交如何扩容", "background": "客流上升",
        "option_a": "增加运力", "option_b": "保持原有班次"
    })
}

fn assert_local<T>(result: &RewriteResult<T>, reason: AiFallbackReason) {
    assert_eq!(result.source, RewriteSource::Local);
    assert_eq!(result.fallback_reason, Some(reason));
}

#[test]
fn rewrites_headlines_and_charges_usage_once() {
    run(async {
        let stub = Fixture::ok(json!({
            "headlines": [
                {"template_id": "bus", "text": " 公交服务延伸 "},
                {"template_id": "park", "text": "街角添新绿"}
            ],
            "ignored": 13
        }));
        let candidates = headlines();
        let reply = rewrite_headlines(stub.store.clone(), &candidates, Some(CITY)).await;
        assert_eq!(reply.source, RewriteSource::Remote);
        assert_eq!(reply.fallback_reason, None);
        assert_eq!(reply.value.len(), 2);
        assert_eq!(reply.value[0].template_id, "bus");
        assert_eq!(reply.value[0].text, "公交服务延伸");
        assert_eq!(reply.value[1].text, "街角添新绿");
        assert_eq!(stub.user_message(), json!({"candidates": candidates}));
        assert_eq!(stub.usage(), (1, 21));
        let other = stub.store.quota.city_status("hill").unwrap();
        assert_eq!(other.tokens_used, 0);
    });
}

#[test]
fn multi_read_request_and_long_response_preserve_unicode() {
    run(async {
        let mut candidates = headlines();
        candidates[0].text = "Park 公园🌳".repeat(600);
        let stub = Fixture::ok(json!({"headlines": [
            {"template_id": "park", "text": "林🌳A".repeat(1200)},
            {"template_id": "bus", "text": "通勤更便利"}
        ]}));
        let reply = rewrite_headlines(stub.store.clone(), &candidates, None).await;
        assert_eq!(stub.user_message(), json!({"candidates": candidates}));
        assert_eq!(reply.source, RewriteSource::Remote);
        assert_eq!(reply.value[0].text, "林🌳A".repeat(20));
        assert_eq!(reply.value[1].text, "通勤更便利");
    });
}

#[test]
fn missing_usage_counts_characters_and_caps_headlines_at_three() {
    run(async {
        let mut candidates = headlines();
        candidates.push(Headline {
            template_id: "rail".into(),
            text: "城际铁路启用".into(),
        });
        let content = json!({"headlines": [
            {"template_id": "bus", "text": "公交改善"},
            {"template_id": "park", "text": "添绿地3处"},
            {"template_id": "port", "text": "港区迎客"},
            {"template_id": "rail", "text": "通勤提速"}
        ]});
        let response =
            json!({"choices": [{"message": {"content": content.to_string()}}]}).to_string();
        let response_chars = response.chars().count() as u64;
        let stub = Fixture::new(200, response, Duration::ZERO);
        let reply = rewrite_headlines(stub.store.clone(), &candidates, Some(CITY)).await;
        assert_eq!(reply.source, RewriteSource::Remote);
        assert_eq!(reply.value.len(), 3);
        assert_eq!(reply.value[0].text, "公交改善");
        assert_eq!(reply.value[1], candidates[0]);
        assert_eq!(reply.value[2].text, "港区迎客");
        let request_chars = stub.request_chars();
        assert_eq!(
            stub.usage(),
            (1, (request_chars + response_chars).div_ceil(2))
        );
    });
}

#[test]
fn adopts_proposal_with_local_background_when_missing_or_blank() {
    run(async {
        let candidates = proposals();
        for (background, expected) in [
            (Some(" 客流上升 "), "客流上升"),
            (None, "已有2条线路"),
            (Some(""), "已有2条线路"),
            (Some(" \t\n\u{3000}"), "已有2条线路"),
        ] {
            let mut content = proposal_reply();
            if let Some(text) = background {
                content["background"] = json!(text);
            } else {
                content.as_object_mut().unwrap().remove("background");
            }
            content["ignored"] = json!(17);
            let stub = Fixture::ok(content);
            let reply = rewrite_proposal(stub.store.clone(), &candidates, "park", None).await;
            assert_eq!(reply.source, RewriteSource::Remote);
            assert_eq!(reply.fallback_reason, None);
            let proposal = reply.value.unwrap();
            assert_eq!(proposal.template_id, "bus");
            assert_eq!(proposal.title, "公交如何扩容");
            assert_eq!(proposal.option_a, "增加运力");
            assert_eq!(proposal.option_b, "保持原有班次");
            assert_eq!(proposal.background, expected);
            assert_eq!(stub.user_message(), json!({"candidates": candidates}));
            assert_eq!(stub.usage(), (1, 0));
        }
    });
}

#[test]
fn drops_invalid_and_duplicate_headlines_then_fills_in_candidate_order() {
    run(async {
        let stub = Fixture::ok(json!({"headlines": [
            null, "港口", {"template_id": "bus"}, {"template_id": "park", "text": "  "},
            {"template_id": "outside", "text": "无效候选"},
            {"template_id": "park", "text": 7},
            {"template_id": "port", "text": "海".repeat(65)},
            {"template_id": "port", "text": "重复项"}
        ]}));
        let candidates = headlines();
        let reply = rewrite_headlines(stub.store.clone(), &candidates, None).await;
        assert_eq!(reply.source, RewriteSource::Remote);
        assert_eq!(reply.value.len(), 2);
        assert_eq!(reply.value[0].template_id, "port");
        assert_eq!(reply.value[0].text, "海".repeat(60));
        assert_eq!(reply.value[1], candidates[0]);
    });
}

#[test]
fn numbers_restore_the_returned_template_and_preserve_local_numbers() {
    run(async {
        let candidates = headlines();
        let stub = Fixture::ok(json!({"headlines": [
            {"template_id": "port", "text": "新增3个泊位"},
            {"template_id": "park", "text": "新增５片绿地"},
            {"template_id": "bus", "text": "新增两条线路"},
            {"template_id": "bus", "text": "公交改善"}
        ]}));
        let reply = rewrite_headlines(stub.store.clone(), &candidates, None).await;
        assert_local(&reply, AiFallbackReason::FormatError);
        assert_eq!(
            reply.value,
            vec![
                candidates[2].clone(),
                candidates[0].clone(),
                candidates[1].clone(),
            ]
        );

        let candidates = proposals();
        for (field, number) in [
            ("title", "2"),
            ("background", "９"),
            ("option_a", "两"),
            ("option_b", "壹"),
        ] {
            let mut content = proposal_reply();
            content[field] = json!(format!("{}{}", "站".repeat(85), number));
            let stub = Fixture::ok(content);
            let reply = rewrite_proposal(stub.store.clone(), &candidates, "park", None).await;
            assert_local(&reply, AiFallbackReason::FormatError);
            assert_eq!(reply.value.as_ref(), Some(&candidates[1]));
        }
    });
}

#[test]
fn clamps_proposal_by_character_count() {
    run(async {
        let stub = Fixture::ok(json!({
            "template_id": "bus", "title": "题".repeat(25), "background": "景".repeat(161),
            "option_a": "开".repeat(81), "option_b": "停".repeat(81)
        }));
        let reply = rewrite_proposal(stub.store.clone(), &proposals(), "park", None).await;
        assert_eq!(reply.source, RewriteSource::Remote);
        let value = reply.value.unwrap();
        assert_eq!(value.title, "题".repeat(24));
        assert_eq!(value.background, "景".repeat(160));
        assert_eq!(value.option_a, "开".repeat(80));
        assert_eq!(value.option_b, "停".repeat(80));
    });
}

#[test]
fn unknown_template_or_bad_fields_restore_local_selection() {
    run(async {
        let candidates = proposals();
        for (field, replacement) in [
            ("template_id", Some(json!("outside"))),
            ("template_id", Some(json!(false))),
            ("template_id", None),
            ("title", None),
            ("title", Some(json!(" "))),
            ("background", Some(Value::Null)),
            ("option_a", None),
            ("option_a", Some(json!({}))),
            ("option_b", None),
            ("option_b", Some(json!("\t"))),
        ] {
            let mut content = proposal_reply();
            if let Some(value) = replacement {
                content[field] = value;
            } else {
                content.as_object_mut().unwrap().remove(field);
            }
            let stub = Fixture::ok(content);
            let reply = rewrite_proposal(stub.store.clone(), &candidates, "park", None).await;
            assert_local(&reply, AiFallbackReason::FormatError);
            assert_eq!(reply.value.as_ref(), Some(&candidates[0]));
            stub.assert_requests(1);
            assert_eq!(stub.usage(), (1, 0));
        }
    });
}

#[test]
fn duplicate_top_level_keys_reject_an_otherwise_valid_proposal() {
    run(async {
        let candidates = proposals();
        let raw = r#"{
            "template_id":"bus", "title":"公交调整", "option_a":"扩容", "option_b":"暂缓",
            "extra":true, "extra":false
        }"#;
        let stub = Fixture::new(200, envelope(raw), Duration::ZERO);
        let reply = rewrite_proposal(stub.store.clone(), &candidates, "park", Some(CITY)).await;
        assert_local(&reply, AiFallbackReason::FormatError);
        assert_eq!(reply.value.as_ref(), Some(&candidates[0]));
        stub.assert_requests(1);
        assert_eq!(stub.usage(), (1, 21));
    });
}

#[test]
fn http_and_format_errors_fall_back_without_retry() {
    run(async {
        use AiFallbackReason::{AuthFailed, ConnectionFailed, DailyQuotaExhausted, FormatError};
        let candidates = headlines();
        for (status, response, reason) in [
            (0, String::new(), ConnectionFailed),
            (401, String::new(), AuthFailed),
            (403, String::new(), AuthFailed),
            (429, String::new(), DailyQuotaExhausted),
            (500, String::new(), ConnectionFailed),
            (200, "非 JSON".into(), FormatError),
            (200, envelope("非 JSON"), FormatError),
            (200, envelope("{}"), FormatError),
            (200, envelope(r#"{"headlines":"无效"}"#), FormatError),
            (
                200,
                envelope(r#"{"headlines":[],"headlines":[]}"#),
                FormatError,
            ),
            (200, envelope(r#"{"headlines":[]} {}"#), FormatError),
            (200, envelope("[]"), FormatError),
        ] {
            let stub = Fixture::new(status, response, Duration::ZERO);
            let reply = rewrite_headlines(stub.store.clone(), &candidates, Some(CITY)).await;
            assert_local(&reply, reason);
            assert_eq!(reply.value, candidates);
            stub.assert_requests(1);
            let (daily, tokens) = stub.usage();
            assert_eq!(daily, 1);
            assert!(tokens > 0);
        }
    });
}

#[test]
fn missing_settings_skip_network_and_quota() {
    run(async {
        type ConfigCase = (bool, fn(&mut AiProviderConfig));
        let cases: [ConfigCase; 5] = [
            (false, |_| {}),
            (true, |config| config.enabled = false),
            (true, |config| config.daily_limit = 0),
            (true, |config| config.base_url.clear()),
            (true, |config| config.model.clear()),
        ];
        for (configured, edit) in cases {
            let stub = Fixture::ok(proposal_reply());
            stub.configure(configured, edit);
            let candidates = proposals();
            let reply = rewrite_proposal(stub.store.clone(), &candidates, "park", Some(CITY)).await;
            assert_local(&reply, AiFallbackReason::NotConfigured);
            assert_eq!(reply.value.as_ref(), Some(&candidates[0]));
            stub.assert_requests(0);
            assert_eq!(stub.usage(), (0, 0));
        }
    });
}

#[test]
fn exhausted_daily_or_city_quota_prevents_dispatch() {
    run(async {
        for daily in [true, false] {
            let stub = Fixture::ok(proposal_reply());
            let reason = if daily {
                stub.configure(true, |config| config.daily_limit = 1);
                stub.store.quota.charge_attempt(None, 1).unwrap();
                AiFallbackReason::DailyQuotaExhausted
            } else {
                stub.store.quota.add_tokens(CITY, 200_000).unwrap();
                AiFallbackReason::CityQuotaExhausted
            };
            let before = stub.usage();
            let candidates = proposals();
            let reply = rewrite_proposal(stub.store.clone(), &candidates, "park", Some(CITY)).await;
            assert_local(&reply, reason);
            assert_eq!(reply.value.as_ref(), Some(&candidates[0]));
            stub.assert_requests(0);
            assert_eq!(stub.usage(), before);
        }
    });
}

#[test]
fn unavailable_quota_storage_prevents_dispatch() {
    run(async {
        let mut stub = Fixture::ok(proposal_reply());
        let store = Arc::get_mut(&mut stub.store).unwrap();
        let blocked = store.dir.join("blocked");
        fs::write(&blocked, []).unwrap();
        store.quota = crate::ai_quota::AiQuotaStore::new(&blocked);
        let candidates = proposals();
        let reply = rewrite_proposal(stub.store.clone(), &candidates, "park", Some(CITY)).await;
        assert_local(&reply, AiFallbackReason::ConnectionFailed);
        assert_eq!(reply.value.as_ref(), Some(&candidates[0]));
        stub.assert_requests(0);
    });
}

#[test]
fn timeout_cancels_the_request_and_accounts_for_input() {
    run(async {
        let stub = Fixture::new(200, envelope("{}"), Duration::from_secs(12));
        let candidates = headlines();
        let start = Instant::now();
        let reply = rewrite_headlines(stub.store.clone(), &candidates, Some(CITY)).await;
        let elapsed = start.elapsed();
        assert_local(&reply, AiFallbackReason::Timeout);
        assert_eq!(reply.value, candidates);
        assert!(elapsed >= Duration::from_millis(9500) && elapsed < Duration::from_secs(11));
        stub.assert_requests(1);
        assert_eq!(stub.usage(), (1, stub.request_chars().div_ceil(2)));
    });
}
