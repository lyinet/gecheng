use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sim_protocol::{AiFallbackReason, AiProviderConfig, AiProviderPreset};
use tauri::async_runtime::block_on;

use super::{AiSecretsStore, StoredAiConfig, FILE_NAME};
use crate::ai_gateway::{advise, test_connection, AdvisorAction, AdvisorReply};

#[path = "free_question.rs"]
mod free_question;

const TEST_KEY: &str = "local-stub-only";
const LIMIT: usize = 32 * 1024;
const VALID: &str = r#"{"summary":"正常"}"#;

enum Reply {
    // 读完请求再执行回调，供切城和字符数断言使用。
    OnRequest(Box<dyn FnOnce(usize) -> String + Send>),
    Content(&'static str),
    Raw(&'static str),
    Status(u16),
    Redirect(String),
    AtLimit,
    DeclaredOverflow,
    ChunkedOverflow,
    InvalidAfter(Duration),
    StallBody,
}

fn envelope(content: &str) -> String {
    json!({"choices": [{"message": {"content": content}}]}).to_string()
}

fn serve(mut socket: TcpStream, reply: Reply) -> io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(&socket);
    let mut lines = reader.by_ref().lines();
    assert!(lines.next().transpose()?.as_deref() == Some("POST /chat/completions HTTP/1.1"));
    let mut authorized = false;
    let mut length = None;
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("authorization") {
                authorized = value.trim().strip_prefix("Bearer ") == Some(TEST_KEY);
            } else if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    assert!(authorized);
    let mut bytes = vec![0; length.ok_or_else(|| io::Error::other("missing length"))?];
    reader.read_exact(&mut bytes)?;
    assert!(!String::from_utf8_lossy(&bytes).contains(TEST_KEY));
    let body: Value = serde_json::from_slice(&bytes)?;
    assert_eq!(body["max_tokens"], 600);
    assert_eq!(body["model"], "stub");
    assert_eq!(body["response_format"]["type"], "json_object");
    assert!(body.get("tools").is_none());

    // 每个响应都关闭连接，让 accept 次数与请求数一一对应。
    let payload = match reply {
        Reply::OnRequest(reply) => reply(String::from_utf8_lossy(&bytes).chars().count()),
        Reply::Content(content) => envelope(content),
        Reply::Raw(body) => body.to_owned(),
        Reply::Status(code) => {
            // 模拟服务端在错误页中回显敏感信息，调用方不应收到这些细节。
            let body = format!("echoed-secret {TEST_KEY}");
            return write!(
                socket,
                "HTTP/1.1 {code} Error\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
        Reply::Redirect(location) => {
            return write!(
                socket,
                "HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\n\
                 Connection: close\r\nContent-Length: 0\r\n\r\n"
            );
        }
        Reply::DeclaredOverflow => {
            // 不发送正文。读到超限的 Content-Length 就应当返回格式错误。
            return socket.write_all(
                b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 32769\r\n\r\n",
            );
        }
        Reply::AtLimit | Reply::ChunkedOverflow => {
            // 中文摘要的 UTF-8 字节数不同于字符数，按字节补足第一块。
            let mut payload = envelope(VALID);
            payload.push_str(&" ".repeat(LIMIT - payload.len()));
            if matches!(reply, Reply::ChunkedOverflow) {
                // 第二块只多一个空格，去掉上限后整个正文仍是有效 JSON。
                return write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n\
                     8000\r\n{payload}\r\n1\r\n \r\n0\r\n\r\n"
                );
            }
            payload
        }
        Reply::InvalidAfter(delay) => {
            thread::sleep(delay);
            envelope("{")
        }
        Reply::StallBody => {
            socket.write_all(
                b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 100\r\n\r\n{",
            )?;
            // 只发一个字节，等网关取消请求并关闭连接。
            return match socket.read(&mut [0]) {
                Ok(0) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => Ok(()),
                Err(error) => Err(error),
                Ok(_) => Err(io::Error::other("expected cancellation")),
            };
        }
    };
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    )
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_store(
    addr: SocketAddr,
    enabled: bool,
    api_key: Option<&str>,
) -> io::Result<(TempDir, Arc<AiSecretsStore>)> {
    let name = format!("gecheng-ai-{}-{}", std::process::id(), addr.port());
    let path = std::env::temp_dir().join(name);
    fs::create_dir(&path)?;
    let dir = TempDir(path);
    let stored = StoredAiConfig {
        config: AiProviderConfig {
            enabled,
            preset: AiProviderPreset::Deepseek,
            base_url: format!("http://{addr}/"),
            model: "stub".into(),
            ..AiProviderConfig::default()
        },
        api_key: api_key.map(str::to_owned),
    };
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(dir.0.join(FILE_NAME))?;
    serde_json::to_writer(file, &stored)?;

    let store = Arc::new(AiSecretsStore::new(&dir.0));
    Ok((dir, store))
}

fn with_stub<const N: usize>(
    replies: [Reply; N],
    check: impl FnOnce(Arc<AiSecretsStore>),
) -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let (_dir, store) = make_store(listener.local_addr()?, true, Some(TEST_KEY))?;
    listener.set_nonblocking(true)?;
    let (done, stop) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let mut requests = 0_usize;
        let mut replies = replies.into_iter();
        loop {
            match listener.accept() {
                Ok((socket, _)) => {
                    requests += 1;
                    if let Some(reply) = replies.next() {
                        serve(socket, reply)?;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    // 调用结束后即使少发了请求也能退出，额外的连接同样计数。
                    if stop.recv_timeout(Duration::from_millis(2))
                        == Err(mpsc::RecvTimeoutError::Disconnected)
                    {
                        return Ok(requests);
                    }
                }
                Err(error) => return Err(error),
            }
        }
    });
    check(store);
    drop(done);
    let requests = server
        .join()
        .map_err(|_| io::Error::other("stub failed"))??;
    assert_eq!(requests, N);
    Ok(())
}

fn assert_no_connection(listener: &TcpListener) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    match listener.accept() {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::other("unexpected connection")),
    }
}

fn assert_redacted(result: &impl std::fmt::Debug) {
    let output = format!("{result:?}");
    assert!(!output.contains(TEST_KEY));
    assert!(!output.contains("echoed-secret"));
}

fn expect_summary_only(store: Arc<AiSecretsStore>) {
    assert_eq!(
        block_on(advise(store, "供电情况如何？")),
        Ok(AdvisorReply::Remote {
            summary: "正常".into(),
            actions: vec![],
        })
    );
}

fn expect_failure(store: Arc<AiSecretsStore>, reason: AiFallbackReason) {
    let result = block_on(advise(store, "供电情况如何？"));
    assert_redacted(&result);
    assert_eq!(result, Err(reason));
}

#[test]
fn parses_advice_and_clamps_integers() -> io::Result<()> {
    let reply = Reply::Content(
        r#"<think>略</think>
```json
{"summary":"调整税率","actions":[
    {"type":"SetBudget","water":1,"water":2},
    {"type":"SetTaxRates","r":-1,"i":25},
    {"type":"SetBudget","power":125,"water":-2}
]}
```"#,
    );
    with_stub([reply], |store| {
        assert_eq!(
            block_on(advise(store, "怎么调整税率？")),
            Ok(AdvisorReply::Remote {
                summary: "调整税率".into(),
                actions: vec![
                    AdvisorAction::SetTaxRates {
                        r: Some(0),
                        c: None,
                        i: Some(20),
                        reason: None,
                    },
                    AdvisorAction::SetBudget {
                        power: Some(100),
                        water: Some(0),
                        reason: None,
                    },
                ],
            })
        );
    })
}

#[test]
fn drops_entire_tax_action_for_float() -> io::Result<()> {
    let reply = Reply::Content(
        r#"{"summary":"正常","actions":[
            {"type":"SetTaxRates","r":8,"c":12.5},
            {"type":"SetTaxRates","i":12.0}
        ]}"#,
    );
    with_stub([reply], expect_summary_only)
}

#[test]
fn successful_probe_reports_latency() -> io::Result<()> {
    with_stub([Reply::Content("{}")], |store| {
        let result = block_on(test_connection(store));
        assert!(result.ok);
        assert!(result.latency_ms.is_some());
        assert_eq!(result.reason, None);
    })
}

#[test]
fn maps_unauthorized_to_auth_failed() -> io::Result<()> {
    with_stub([Reply::Status(401)], |store| {
        let result = block_on(test_connection(store));
        assert_redacted(&result);
        assert!(!result.ok);
        assert_eq!(result.latency_ms, None);
        assert_eq!(result.reason, Some(AiFallbackReason::AuthFailed));
    })
}

#[test]
fn maps_http_errors_without_retry_or_leaks() -> io::Result<()> {
    use AiFallbackReason::{AuthFailed, ConnectionFailed, DailyQuotaExhausted};

    for (code, reason) in [
        (401, AuthFailed),
        (403, AuthFailed),
        (429, DailyQuotaExhausted),
        (500, ConnectionFailed),
        (503, ConnectionFailed),
    ] {
        with_stub([Reply::Status(code)], |store| {
            expect_failure(store, reason);
        })?;
    }
    Ok(())
}

#[test]
fn maps_refused_connection_to_connection_failed() -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let (_dir, store) = make_store(listener.local_addr()?, true, Some(TEST_KEY))?;
    drop(listener);
    expect_failure(store, AiFallbackReason::ConnectionFailed);
    Ok(())
}

#[test]
fn rejects_cross_origin_redirect_without_contacting_target() -> io::Result<()> {
    let target = TcpListener::bind("127.0.0.1:0")?;
    let location = format!("http://{}/chat/completions", target.local_addr()?);
    with_stub([Reply::Redirect(location)], |store| {
        expect_failure(store, AiFallbackReason::ConnectionFailed);
    })?;
    assert_no_connection(&target)
}

#[test]
fn skips_network_when_key_missing_or_disabled() -> io::Result<()> {
    for (enabled, key) in [(true, None), (false, Some(TEST_KEY))] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let (_dir, store) = make_store(listener.local_addr()?, enabled, key)?;
        expect_failure(Arc::clone(&store), AiFallbackReason::NotConfigured);
        let result = block_on(test_connection(store.clone()));
        assert_redacted(&result);
        assert!(!result.ok);
        assert_eq!(result.reason, Some(AiFallbackReason::NotConfigured));
        assert_eq!(store.quota.usage_today(50).unwrap().used_today, 0);
        assert_no_connection(&listener)?;
    }
    Ok(())
}

#[test]
fn rejects_bad_envelope_or_missing_fields_without_retry() -> io::Result<()> {
    for reply in [
        Reply::Raw("not json"),
        Reply::Raw(r#"{"choices":[{"message":{}}]}"#),
        Reply::Content("{}"),
    ] {
        with_stub([reply], |store| {
            expect_failure(store, AiFallbackReason::FormatError);
        })?;
    }
    Ok(())
}

#[test]
fn enforces_body_limit_for_declared_and_chunked_responses() -> io::Result<()> {
    with_stub([Reply::AtLimit], expect_summary_only)?;
    for reply in [Reply::DeclaredOverflow, Reply::ChunkedOverflow] {
        with_stub([reply], |store| {
            expect_failure(store, AiFallbackReason::FormatError);
        })?;
    }
    Ok(())
}

#[test]
fn retries_invalid_content_exactly_once() -> io::Result<()> {
    let replies = [Reply::Content("{"), Reply::Content(VALID)];
    with_stub(replies, expect_summary_only)?;
    with_stub([Reply::Content("{"), Reply::Content("not json")], |store| {
        expect_failure(store, AiFallbackReason::FormatError);
    })
}

#[test]
fn skips_retry_when_less_than_three_seconds_remain() -> io::Result<()> {
    let reply = Reply::InvalidAfter(Duration::from_millis(5100));
    with_stub([reply], |store| {
        expect_failure(store, AiFallbackReason::FormatError);
    })
}

#[test]
fn cancels_stalled_body_within_eight_seconds() -> io::Result<()> {
    // 首次解析失败消耗的时间也要计入 8 秒，重试不能重置时限。
    let first = Reply::InvalidAfter(Duration::from_millis(500));
    with_stub([first, Reply::StallBody], |store| {
        block_on(async {
            let start = Instant::now();
            let result = advise(store, "供电情况如何？").await;
            let elapsed = start.elapsed();
            assert_redacted(&result);
            assert_eq!(result, Err(AiFallbackReason::Timeout));
            let window = Duration::from_secs(7)..=Duration::from_secs(8);
            assert!(window.contains(&elapsed), "elapsed = {elapsed:?}");
        });
    })
}
