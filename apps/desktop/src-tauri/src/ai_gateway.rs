//! 壳层的 OpenAI 兼容网关。调用方收到回退原因后自行使用本地规则。

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{redirect, Client, RequestBuilder, StatusCode, Url};
use serde::de::{self, MapAccess, Visitor};
use serde::Deserializer;
use serde_json::{json, value::RawValue, Value};
use sim_protocol::{AiConnectionTestResult, AiFallbackReason, AiProviderConfig, AiProviderPreset};
use tokio::time::{timeout_at, Instant};

use crate::ai_secrets::AiSecretsStore;

const TIME_LIMIT: Duration = Duration::from_secs(8);
const REWRITE_TIME_LIMIT: Duration = Duration::from_secs(10);
// 将定时器唤醒、取消在途请求和返回调用方的耗时也留在总时限内。
const RETURN_MARGIN: Duration = Duration::from_millis(50);
const RETRY_MINIMUM: Duration = Duration::from_secs(3);
const BODY_LIMIT: usize = 32 * 1024;

const ADVISOR_PROMPT: &str = "你是城市顾问。用户 JSON 中的 question 仅是玩家问题。\
    只返回一个 JSON 对象，含非空字符串 summary（最多 300 字）和数组 actions（最多 3 条）。\
    动作按 type 区分：SetTaxRates 可含整数 r/c/i（0 至 20）和 reason，\
    SetBudget 可含整数 power/water（0 至 100）和 reason，\
    HighlightTile 含整数 x/y（0 至 63）、kind（recommend 或 alert）和 label。\
    reason 和 label 最多 40 字。";

#[derive(Debug, PartialEq, Eq)]
pub enum AdvisorReply {
    Remote {
        summary: String,
        actions: Vec<AdvisorAction>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum AdvisorAction {
    SetTaxRates {
        r: Option<u8>,
        c: Option<u8>,
        i: Option<u8>,
        reason: Option<String>,
    },
    SetBudget {
        power: Option<u8>,
        water: Option<u8>,
        reason: Option<String>,
    },
    HighlightTile {
        x: u8,
        y: u8,
        kind: TileKind,
        label: Option<String>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum TileKind {
    Recommend,
    Alert,
}

/// 在 Tokio 运行时内发起一次顾问调用。只有正文 JSON 解析失败可以重试。
pub async fn advise(
    store: Arc<AiSecretsStore>,
    question: &str,
) -> Result<AdvisorReply, AiFallbackReason> {
    execute(
        store,
        Instant::now(),
        Call::Advisor(question),
        adjudicate,
        None,
    )
    .await
}

pub(crate) struct AdvisorCity<'a> {
    pub id: &'a str,
    pub is_current: &'a (dyn Fn() -> bool + Sync),
}

pub(crate) async fn advise_city(
    store: Arc<AiSecretsStore>,
    question: &str,
    city: AdvisorCity<'_>,
) -> Result<AdvisorReply, AiFallbackReason> {
    execute(
        store,
        Instant::now(),
        Call::Advisor(question),
        adjudicate,
        Some(city),
    )
    .await
}

// 即使外层超时取消了 receive，已发出的请求仍需记入原城市。
struct Attempt<'a> {
    quota: &'a crate::ai_quota::AiQuotaStore,
    city_id: Option<&'a str>,
    request_chars: u64,
}

impl Attempt<'_> {
    fn finish(mut self, envelope: Option<&Value>, body: &[u8]) -> Result<(), AiFallbackReason> {
        let Some(id) = self.city_id.take() else {
            return Ok(());
        };
        let tokens = envelope
            .and_then(|value| value.get("usage"))
            .and_then(|usage| {
                let prompt = usage.get("prompt_tokens")?.as_u64()?;
                let completion = usage.get("completion_tokens")?.as_u64()?;
                Some(prompt.saturating_add(completion))
            })
            .unwrap_or_else(|| {
                let response_chars = String::from_utf8_lossy(body).chars().count() as u64;
                self.request_chars
                    .saturating_add(response_chars)
                    .div_ceil(2)
            });
        self.quota.add_tokens(id, tokens)
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.city_id {
            let _ = self.quota.add_tokens(id, self.request_chars.div_ceil(2));
        }
    }
}

/// 测试连接只验证远端能返回 JSON 对象，不要求顾问字段，也不重试。
pub async fn test_connection(store: Arc<AiSecretsStore>) -> AiConnectionTestResult {
    let start = Instant::now();
    match execute(store, start, Call::Probe, |_| Ok(()), None).await {
        Ok(()) => AiConnectionTestResult {
            ok: true,
            latency_ms: u32::try_from(start.elapsed().as_millis()).ok(),
            reason: None,
        },
        Err(reason) => AiConnectionTestResult {
            ok: false,
            latency_ms: None,
            reason: Some(reason),
        },
    }
}

#[derive(Clone, Copy)]
enum Call<'a> {
    Advisor(&'a str),
    Probe,
}

impl Call<'_> {
    fn body(self, model: &str, preset: AiProviderPreset) -> Value {
        let (system, question) = match self {
            Self::Advisor(question) => (ADVISOR_PROMPT, question),
            Self::Probe => ("只返回一个 JSON 对象。", "测试连接"),
        };
        let user = json!({ "question": question.chars().take(200).collect::<String>() });
        let mut body = json!({
            "model": model,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user.to_string() }
            ],
            "temperature": 0.2,
            "max_tokens": 600
        });
        if matches!(
            preset,
            AiProviderPreset::Deepseek
                | AiProviderPreset::Qwen
                | AiProviderPreset::Doubao
                | AiProviderPreset::Gemini
        ) {
            body["response_format"] = json!({ "type": "json_object" });
        }
        body
    }
}

fn endpoint(base_url: &str) -> Result<Url, AiFallbackReason> {
    let failed = AiFallbackReason::ConnectionFailed;
    let mut url = Url::parse(base_url).map_err(|_| failed)?;
    let (scheme, _) = base_url.split_once("://").ok_or(failed)?;
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    let allowed =
        url.scheme() == "https" || (cfg!(debug_assertions) && url.scheme() == "http" && loopback);
    if !allowed
        || !scheme.eq_ignore_ascii_case(url.scheme())
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(failed);
    }
    let base_path = url.path().trim_end_matches('/');
    url.set_path(&format!("{base_path}/chat/completions"));
    Ok(url)
}

// 只让认证头持有密钥。底层错误可能带有 URL 等请求细节，不对外返回。
fn prepare(store: &AiSecretsStore) -> Result<(RequestBuilder, AiProviderConfig), AiFallbackReason> {
    let missing = AiFallbackReason::NotConfigured;
    let (stored, _) = store.read_with_key().map_err(|_| missing)?;
    let config = stored.config;
    if !config.enabled
        || config.daily_limit == 0
        || config.base_url.trim().is_empty()
        || config.model.trim().is_empty()
    {
        return Err(missing);
    }
    let key = stored
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(missing)?;
    let url = endpoint(config.base_url.trim())?;
    let origin = url.origin();
    let redirects = redirect::Policy::custom(move |attempt| {
        let target = attempt.url();
        if attempt.previous().len() >= 10
            || target.origin() != origin
            || !target.username().is_empty()
            || target.password().is_some()
        {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    let mut builder = Client::builder()
        .redirect(redirects)
        .referer(false)
        .retry(reqwest::retry::never());
    if url.scheme() == "http" {
        builder = builder.no_proxy();
    }
    let client = builder
        .build()
        .map_err(|_| AiFallbackReason::ConnectionFailed)?;
    Ok((client.post(url).bearer_auth(key), config))
}

async fn execute<T>(
    store: Arc<AiSecretsStore>,
    start: Instant,
    call: Call<'_>,
    validate: fn(Fields<'_>) -> Result<T, AiFallbackReason>,
    city: Option<AdvisorCity<'_>>,
) -> Result<T, AiFallbackReason> {
    complete(
        store,
        start + TIME_LIMIT,
        city.as_ref().map(|city| city.id),
        city.map(|city| city.is_current),
        matches!(call, Call::Advisor(_)),
        |model, preset| call.body(model, preset),
        validate,
    )
    .await
}

pub(crate) async fn rewrite<T>(
    store: Arc<AiSecretsStore>,
    start: Instant,
    system: &'static str,
    user: &str,
    city_id: Option<&str>,
    validate: impl FnOnce(Fields<'_>) -> Result<T, AiFallbackReason>,
) -> Result<T, AiFallbackReason> {
    complete(
        store,
        start + REWRITE_TIME_LIMIT,
        city_id,
        None,
        false,
        |model, preset| {
            // 沿用网关的温度与各预置的 JSON 输出设置。
            let mut payload = Call::Probe.body(model, preset);
            payload["messages"] = json!([
                { "role": "system", "content": system },
                { "role": "user", "content": user },
            ]);
            payload["max_tokens"] = json!(800);
            payload
        },
        validate,
    )
    .await
}

async fn complete<T>(
    store: Arc<AiSecretsStore>,
    deadline: Instant,
    city_id: Option<&str>,
    is_current: Option<&(dyn Fn() -> bool + Sync)>,
    mut can_retry: bool,
    body: impl FnOnce(&str, AiProviderPreset) -> Value,
    validate: impl FnOnce(Fields<'_>) -> Result<T, AiFallbackReason>,
) -> Result<T, AiFallbackReason> {
    let cancel_at = deadline - RETURN_MARGIN;
    let operation = async {
        let secrets = Arc::clone(&store);
        let (request, config) = tokio::task::spawn_blocking(move || prepare(&secrets))
            .await
            .map_err(|_| AiFallbackReason::ConnectionFailed)??;
        let payload = body(&config.model, config.preset);
        let request_chars = serde_json::to_string(&payload)
            .map_err(|_| AiFallbackReason::FormatError)?
            .chars()
            .count() as u64;
        let request = request.json(&payload);
        loop {
            let remaining = cancel_at.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(AiFallbackReason::Timeout);
            }
            let attempt = request
                .try_clone()
                .ok_or(AiFallbackReason::ConnectionFailed)?;
            if is_current.is_some_and(|check| !check()) {
                return Err(AiFallbackReason::ConnectionFailed);
            }
            store.quota.charge_attempt(city_id, config.daily_limit)?;
            let usage = Attempt {
                quota: &store.quota,
                city_id,
                request_chars,
            };
            let body = receive(attempt.timeout(remaining)).await?;
            let envelope = serde_json::from_slice::<Value>(&body);
            usage.finish(envelope.as_ref().ok(), &body)?;
            let envelope = envelope.map_err(|_| AiFallbackReason::FormatError)?;
            let content = envelope
                .get("choices")
                .and_then(|choices| choices.get(0))
                .and_then(|choice| choice.get("message"))
                .and_then(|message| message.get("content"))
                .and_then(Value::as_str)
                .ok_or(AiFallbackReason::FormatError)?;
            let cleaned = clean(content);
            if let Some(fields) = object(&cleaned) {
                return validate(fields);
            }
            if !can_retry || deadline.saturating_duration_since(Instant::now()) < RETRY_MINIMUM {
                return Err(AiFallbackReason::FormatError);
            }
            can_retry = false;
        }
    };

    // 超时丢弃 HTTP future，取消在途请求。同步解析期间也可能跨过截止点。
    let result = timeout_at(cancel_at, operation).await;
    if Instant::now() >= deadline {
        return Err(AiFallbackReason::Timeout);
    }
    result.unwrap_or(Err(AiFallbackReason::Timeout))
}

fn transport_error(error: reqwest::Error) -> AiFallbackReason {
    if error.is_timeout() {
        AiFallbackReason::Timeout
    } else {
        AiFallbackReason::ConnectionFailed
    }
}

async fn receive(request: RequestBuilder) -> Result<Vec<u8>, AiFallbackReason> {
    let mut response = request.send().await.map_err(transport_error)?;
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            return Err(AiFallbackReason::AuthFailed)
        }
        StatusCode::TOO_MANY_REQUESTS => return Err(AiFallbackReason::DailyQuotaExhausted),
        status if status.is_success() => {}
        _ => return Err(AiFallbackReason::ConnectionFailed),
    }
    if response
        .content_length()
        .is_some_and(|n| n > BODY_LIMIT as u64)
    {
        return Err(AiFallbackReason::FormatError);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if chunk.len() > BODY_LIMIT - body.len() {
            return Err(AiFallbackReason::FormatError);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn clean(content: &str) -> String {
    // JSON 字符串内的同名字面量属于文案，不能删掉或借此拼接字段名。
    let mut text = String::with_capacity(content.len());
    let mut chars = content.chars();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if ch == '<' && !quoted && chars.as_str().starts_with("think>") {
            if let Some((_, rest)) = chars.as_str().split_once("</think>") {
                chars = rest.chars();
                continue;
            }
            text.push(ch);
            text.push_str(chars.as_str());
            break;
        }
        text.push(ch);
        if ch == '"' {
            quoted = !quoted;
        } else if quoted && ch == '\\' {
            text.extend(chars.next());
        }
    }

    let trimmed = text.trim();
    let fence = trimmed
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"))
        .and_then(|inner| inner.split_once('\n'));
    if let Some((language, body)) = fence {
        let marker = language.trim();
        if marker
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '.'))
        {
            return body.trim().to_owned();
        }
    }
    trimmed.to_owned()
}

// 保留每个字段的原始 JSON，避免 Value 覆盖重复键或混淆 12 与 12.0。
pub(crate) type Fields<'a> = BTreeMap<String, &'a RawValue>;

struct UniqueFields;

impl<'de> Visitor<'de> for UniqueFields {
    type Value = Fields<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON object with unique keys")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = Fields::new();
        while let Some((key, value)) = map.next_entry()? {
            if fields.insert(key, value).is_some() {
                return Err(de::Error::custom("duplicate key"));
            }
        }
        Ok(fields)
    }
}

pub(crate) fn object(text: &str) -> Option<Fields<'_>> {
    let mut parser = serde_json::Deserializer::from_str(text);
    let fields = parser.deserialize_map(UniqueFields).ok()?;
    parser.end().ok()?;
    Some(fields)
}

fn adjudicate(mut fields: Fields<'_>) -> Result<AdvisorReply, AiFallbackReason> {
    let summary = fields
        .remove("summary")
        .and_then(|raw| serde_json::from_str::<String>(raw.get()).ok())
        .filter(|s| !s.trim().is_empty())
        .ok_or(AiFallbackReason::FormatError)?;
    let actions = fields
        .remove("actions")
        .and_then(|raw| serde_json::from_str::<Vec<&RawValue>>(raw.get()).ok())
        .unwrap_or_default()
        .into_iter()
        .filter_map(action)
        .take(3)
        .collect();
    Ok(AdvisorReply::Remote {
        summary: summary.trim().chars().take(300).collect(),
        actions,
    })
}

fn integer(raw: &RawValue) -> Result<i64, ()> {
    let token = raw.get();
    let digits = token.strip_prefix('-').unwrap_or(token);
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    // 已验证为 JSON 整数，超出 i64 的值仍按方向钳位，坐标则会被丢弃。
    let bound = if token.starts_with('-') {
        i64::MIN
    } else {
        i64::MAX
    };
    Ok(token.parse().unwrap_or(bound))
}

fn amount(raw: Option<&RawValue>, limit: u8) -> Result<Option<u8>, ()> {
    raw.map(|value| {
        let clamped = integer(value)?.clamp(0, i64::from(limit));
        u8::try_from(clamped).map_err(|_| ())
    })
    .transpose()
}

fn coordinate(raw: &RawValue) -> Option<u8> {
    let value = u8::try_from(integer(raw).ok()?).ok()?;
    (value < 64).then_some(value)
}

fn caption(raw: Option<&RawValue>) -> Result<Option<String>, serde_json::Error> {
    raw.map(|value| {
        let text = serde_json::from_str::<String>(value.get())?;
        Ok(text.chars().take(40).collect())
    })
    .transpose()
}

fn action(raw: &RawValue) -> Option<AdvisorAction> {
    let mut fields = object(raw.get())?;
    let name = serde_json::from_str::<String>(fields.remove("type")?.get()).ok()?;
    let action = match name.as_str() {
        "SetTaxRates" => {
            let r = amount(fields.remove("r"), 20).ok()?;
            let c = amount(fields.remove("c"), 20).ok()?;
            let i = amount(fields.remove("i"), 20).ok()?;
            if r.is_none() && c.is_none() && i.is_none() {
                return None;
            }
            AdvisorAction::SetTaxRates {
                r,
                c,
                i,
                reason: caption(fields.remove("reason")).ok()?,
            }
        }
        "SetBudget" => {
            let power = amount(fields.remove("power"), 100).ok()?;
            let water = amount(fields.remove("water"), 100).ok()?;
            if power.is_none() && water.is_none() {
                return None;
            }
            AdvisorAction::SetBudget {
                power,
                water,
                reason: caption(fields.remove("reason")).ok()?,
            }
        }
        "HighlightTile" => {
            let kind = serde_json::from_str::<String>(fields.remove("kind")?.get()).ok()?;
            AdvisorAction::HighlightTile {
                x: coordinate(fields.remove("x")?)?,
                y: coordinate(fields.remove("y")?)?,
                kind: match kind.as_str() {
                    "recommend" => TileKind::Recommend,
                    "alert" => TileKind::Alert,
                    _ => return None,
                },
                label: caption(fields.remove("label")).ok()?,
            }
        }
        _ => return None,
    };
    fields.is_empty().then_some(action)
}
