#![forbid(unsafe_code)]

//! 浏览器模式服务：把桌面端同款 `SimService`（真内核 + 节拍器 + 安全整数校验）
//! 包成只绑回环的 HTTP 接口，供浏览器里的前端直接调用，不经 Tauri、不经 Mock。
//!
//! 只用标准库手写最小 HTTP/1.1（请求体上限 1 MiB、连接即关），不新增第三方依赖、
//! 不改 Cargo.lock。接口与 Tauri 命令一一对应，帧靠轮询 `sim_frames` 增量拉取；
//! 存读档直接复用内核 payload 编解码落盘到本地文件（见 docs/browser-acceptance.md）。
//!
//! 启动：`cargo run -p gecheng-desktop --bin sim_http`（或 `pnpm dev:browser` 一键起）
//! 端口：环境变量 `SIMCITY_HTTP_PORT`，缺省 8787；存档目录 `SIMCITY_SAVE_DIR`，
//! 未设置时使用本进程专属临时目录。安全边界：只绑 127.0.0.1，
//! 不要改成 0.0.0.0 对外暴露——接口无鉴权，仅供本机验收。

#[path = "sim_http/diag_export.rs"]
mod diag_export_http;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gecheng_desktop_lib::ai_advisor::AiAdvisor;
use gecheng_desktop_lib::save_repository::LocalSaveRepository;
use gecheng_desktop_lib::service::{self, SimService, DEFAULT_CITY_SEED};
use gecheng_desktop_lib::DISPLAY_VERSION;
use serde_json::{json, Map, Value};
use sim_protocol::types::{
    AdvisorQueryKind, IpcErrorCode, NewCityRequest, OverlayLayer, SimCommand, SimSpeed,
};

/// 帧环形缓冲上限（每帧只有脏地块与 HUD，2048 帧足够覆盖轮询间隙；溢出时前端跳号自愈）
const MAX_BUFFERED_FRAMES: usize = 2048;
/// 请求体上限（分发指令为小 JSON；超限直接 413）
const MAX_BODY_BYTES: usize = 1024 * 1024;

struct ServerState {
    service: Mutex<SimService>,
    frames: Mutex<VecDeque<sim_protocol::types::StateFrame>>,
}

impl ServerState {
    // 所有写入先锁 service 再锁 frames，防止旧城的帧在切城清队后才入队。
    fn replace_city<T>(
        &self,
        replace: impl FnOnce(&mut SimService) -> Result<T, sim_protocol::types::IpcError>,
    ) -> Result<T, (u16, Value)> {
        let mut service = self.service.lock().map_err(|_| lock_error())?;
        let mut frames = self.frames.lock().map_err(|_| lock_error())?;
        let result = replace(&mut service).map_err(service_error)?;
        frames.clear();
        Ok(result)
    }

    fn broadcast(&self, frame: sim_protocol::types::StateFrame) {
        if let Ok(mut buf) = self.frames.lock() {
            buf.push_back(frame);
            while buf.len() > MAX_BUFFERED_FRAMES {
                buf.pop_front();
            }
        }
    }

    fn replace_city_slot(
        &self,
        slot: &str,
    ) -> Result<gecheng_desktop_lib::service::LoadGameOutcome, (u16, Value)> {
        let mut service = self.service.lock().map_err(|_| lock_error())?;
        let mut frames = self.frames.lock().map_err(|_| lock_error())?;
        let outcome = service
            .load_slot(slot, DISPLAY_VERSION)
            .map_err(slot_load_error_response)?;
        frames.clear();
        Ok(outcome)
    }

    fn frames_after(&self, after_seq: u64) -> Vec<sim_protocol::types::StateFrame> {
        match self.frames.lock() {
            Ok(buf) => buf
                .iter()
                .filter(|f| f.state_seq > after_seq)
                .cloned()
                .collect(),
            Err(_) => Vec::new(),
        }
    }
}

fn main() {
    let port: u16 = std::env::var("SIMCITY_HTTP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8787);
    let mut service =
        SimService::new_with_repository(DEFAULT_CITY_SEED, "city-browser", http_save_repository())
            .expect("初始化模拟内核失败");
    service.set_playtest_recorder(http_ai_advisor().playtest_recorder(http_ai_dir()));
    let state = Arc::new(ServerState {
        service: Mutex::new(service),
        frames: Mutex::new(VecDeque::new()),
    });

    // 壳层节拍线程（与桌面端 lib.rs 同节奏：50 ms 轮询、由 TickScheduler 决定到期 Tick 数）
    let tick_state = Arc::clone(&state);
    let mut buzz = http_ai_advisor().buzz_scheduler();
    std::thread::spawn(move || loop {
        {
            let mut service = match tick_state.service.lock() {
                Ok(g) => g,
                Err(_) => break,
            };
            if let Ok(Some(frame)) = service.pump(DISPLAY_VERSION) {
                tick_state.broadcast(frame);
            }
        }
        buzz.dispatch(&tick_state, |state| &state.service);
        std::thread::sleep(Duration::from_millis(50));
    });

    let listener = TcpListener::bind(("127.0.0.1", port)).expect("绑定回环端口失败");
    println!("sim_http 已启动: http://127.0.0.1:{port}/api/health（真内核浏览器模式）");
    let _ = std::io::stdout().flush();
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let state = Arc::clone(&state);
                std::thread::spawn(move || handle_connection(stream, state));
            }
            Err(_) => continue,
        }
    }
}

fn http_save_repository() -> LocalSaveRepository {
    LocalSaveRepository::new(http_save_dir())
}

fn http_save_dir() -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(resolve_save_dir).clone()
}

fn resolve_save_dir() -> PathBuf {
    let preferred = std::env::var_os("SIMCITY_SAVE_DIR").map(PathBuf::from);
    preferred
        .filter(|path| !path.as_os_str().is_empty() && std::fs::create_dir_all(path).is_ok())
        .unwrap_or_else(|| {
            let suffix = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default();
            let fallback = std::env::temp_dir()
                .join(format!("gecheng-sim-http-{}-{suffix}", std::process::id()));
            let _ = std::fs::create_dir_all(&fallback);
            fallback
        })
}

fn handle_connection(mut stream: TcpStream, state: Arc<ServerState>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let (method, path, body) = match read_request(&mut stream) {
        Ok(v) => v,
        Err(message) => {
            respond(
                &mut stream,
                400,
                json!({ "code": "BadRequest", "message": message }),
            );
            return;
        }
    };
    if method == "OPTIONS" {
        respond(&mut stream, 204, Value::Null);
        return;
    }
    respond_to_request(&mut stream, &state, &method, &path, &body);
}

#[derive(serde::Deserialize)]
struct OverlayRequest {
    layer: OverlayLayer,
}

#[derive(serde::Deserialize)]
struct InspectRequest {
    index: i32,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DiagnoseRequest {
    query: AdvisorQueryKind,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftRequest {
    draft_id: u64,
}

// 工作线程共享同一把配额写锁，未指定 AI 目录时复用实际选中的存档目录。
static HTTP_AI: OnceLock<AiAdvisor> = OnceLock::new();

fn http_ai_dir() -> PathBuf {
    std::env::var_os("SIMCITY_AI_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(http_save_dir)
}

fn http_ai_advisor() -> &'static AiAdvisor {
    HTTP_AI.get_or_init(|| AiAdvisor::new(http_ai_dir()))
}

fn ai_response<T: serde::Serialize>(result: Result<T, sim_protocol::IpcError>) -> (u16, Value) {
    match result {
        Ok(response) => (200, json!(response)),
        Err(error) => map_invalid_argument(service_error(error)),
    }
}

fn advisor_free_question(state: &ServerState, ai: &AiAdvisor, body: &[u8]) -> (u16, Value) {
    let request = match serde_json::from_slice(body) {
        Ok(req) => req,
        Err(e) => return bad_request(&format!("顾问请求不合法: {e}")),
    };
    ai_async_response(ai.free_question(&state.service, request))
}

fn ai_async_response<T: serde::Serialize>(
    call: impl std::future::Future<Output = Result<T, sim_protocol::IpcError>>,
) -> (u16, Value) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return lock_error();
    };
    ai_response(runtime.block_on(call))
}

fn advisor_request<T: serde::de::DeserializeOwned, R: serde::Serialize>(
    state: &ServerState,
    body: &[u8],
    handle: impl FnOnce(&mut SimService, T) -> Result<R, sim_protocol::IpcError>,
) -> (u16, Value) {
    let request = match serde_json::from_slice(body) {
        Ok(req) => req,
        Err(e) => return bad_request(&format!("顾问请求不合法: {e}")),
    };
    match with_service(state, |service| handle(service, request)) {
        Ok(response) => (200, json!(response)),
        Err(error) => error,
    }
}

fn slot_from_body(body: &[u8]) -> Result<String, (u16, Value)> {
    let value: Value =
        serde_json::from_slice(body).map_err(|_| invalid_argument("slot 字段不合法"))?;
    let Some(slot) = value.get("slot").and_then(Value::as_str) else {
        return Err(invalid_argument("缺少合法的 slot 字段"));
    };
    if slot.is_empty() {
        return Err(invalid_argument("缺少合法的 slot 字段"));
    }
    Ok(slot.to_owned())
}

fn inspect<T: serde::Serialize>(
    state: &ServerState,
    body: &[u8],
    query: fn(&SimService, i32) -> Result<T, sim_protocol::IpcError>,
) -> (u16, Value) {
    let req = match serde_json::from_slice::<InspectRequest>(body) {
        Ok(req) => req,
        Err(e) => return bad_request(&format!("index 字段不合法: {e}")),
    };
    let Ok(service) = state.service.lock() else {
        return lock_error();
    };
    match query(&service, req.index) {
        Ok(inspection) => (200, json!(inspection)),
        Err(e) if matches!(e.code, IpcErrorCode::InvalidArgument) => (400, json!(e)),
        Err(e) => service_error(e),
    }
}

fn respond_to_request(
    stream: &mut impl Write,
    state: &ServerState,
    method: &str,
    path: &str,
    body: &[u8],
) {
    // 仅图层成功响应走原始字节，所有失败仍沿用 JSON 错误体。
    let (status, payload) =
        if method == "POST" && path.split('?').next() == Some("/api/sim_get_overlay") {
            let result = serde_json::from_slice::<OverlayRequest>(body)
                .map_err(|e| bad_request(&format!("layer 字段不合法: {e}")))
                .and_then(|req| with_service(state, |service| service.get_overlay(req.layer)));
            match result {
                Ok(bytes) => return respond_bytes(stream, 200, "application/octet-stream", &bytes),
                Err(error) => error,
            }
        } else {
            route(state, method, path, body)
        };
    respond(stream, status, payload);
}

fn route(state: &ServerState, method: &str, raw_path: &str, body: &[u8]) -> (u16, Value) {
    route_with_ai(state, method, raw_path, body, http_ai_advisor)
}

// 仅 AI 路由初始化本机存储，测试可注入独立目录的顾问实例。
fn route_with_ai<'a>(
    state: &ServerState,
    method: &str,
    raw_path: &str,
    body: &[u8],
    advisor: impl FnOnce() -> &'a AiAdvisor,
) -> (u16, Value) {
    let (path, query) = match raw_path.split_once('?') {
        Some((p, q)) => (p, q),
        None => (raw_path, ""),
    };
    let json_body = |required: bool| -> Result<Value, (u16, Value)> {
        if body.is_empty() {
            if required {
                return Err(bad_request("缺少请求体 JSON"));
            }
            return Ok(Value::Object(Map::new()));
        }
        serde_json::from_slice(body).map_err(|e| bad_request(&format!("请求体不是合法 JSON: {e}")))
    };

    match (method, path) {
        ("GET", "/api/health") => (
            200,
            json!({ "ok": true, "mode": "http-real-kernel", "display_version": DISPLAY_VERSION }),
        ),
        ("GET", "/api/snapshot") | ("POST", "/api/sim_get_full_snapshot") => {
            match with_service(state, |service| {
                service
                    .full_snapshot(DISPLAY_VERSION)
                    .map(|v| serde_json::to_value(v).unwrap_or(Value::Null))
            }) {
                Ok(v) => (200, v),
                Err(e) => e,
            }
        }
        ("POST", "/api/sim_inspect_tile") => inspect(state, body, SimService::inspect_tile),
        ("POST", "/api/sim_inspect_building") => inspect(state, body, SimService::inspect_building),
        ("POST", "/api/proposal_status") => {
            match with_service(state, |service| Ok(service.proposal_status())) {
                Ok(status) => (200, json!(status)),
                Err(e) => e,
            }
        }
        ("POST", "/api/proposal_resolve") => {
            let body = match json_body(true) {
                Ok(body) => body,
                Err(e) => return e,
            };
            match with_service(state, |service| {
                let (id, option) = service::parse_proposal_vote(&body, "proposal_id")?;
                let outcome = service.proposal_resolve(id, option)?;
                if let Some(frame) = outcome.frame {
                    state.broadcast(frame);
                }
                Ok(outcome.result)
            }) {
                Ok(result) => (200, json!(result)),
                Err(e) => map_invalid_argument(e),
            }
        }
        ("POST", "/api/diag_export") => diag_export_http::handle(state, body),
        ("POST", "/api/advisor_free_question") => advisor_free_question(state, advisor(), body),
        ("GET" | "POST", "/api/ai_get_config") => ai_response(advisor().config_view()),
        ("POST", "/api/ai_set_config") => match serde_json::from_slice(body) {
            Ok(request) => ai_response(advisor().save_config(request)),
            // 反序列化错误可能包含请求原文。
            Err(_) => bad_request("AI 配置请求不合法，请检查配置字段和每日限额（0–200）"),
        },
        ("POST", "/api/ai_clear_key") => ai_response(advisor().clear_key()),
        ("POST", "/api/ai_test_connection") => ai_async_response(advisor().test_connection()),
        ("GET" | "POST", "/api/ai_usage_today") => ai_response(advisor().usage_today()),
        ("GET" | "POST", "/api/ai_city_quota_status") => {
            ai_response(advisor().city_quota_status(&state.service))
        }
        ("POST", "/api/advisor_diagnose") => {
            advisor_request(state, body, |service, req: DiagnoseRequest| {
                service.advisor_diagnose(req.query)
            })
        }
        ("POST", "/api/advisor_preview_draft") => {
            advisor_request(state, body, |service, req: DraftRequest| {
                service.advisor_preview_draft(req.draft_id)
            })
        }
        ("POST", "/api/advisor_apply_draft") => {
            advisor_request(state, body, |service, req: DraftRequest| {
                let outcome = service.advisor_apply_draft(req.draft_id)?;
                if let Some(frame) = outcome.frame {
                    state.broadcast(frame);
                }
                Ok(outcome.result)
            })
        }
        ("POST", "/api/advisor_ignore_draft") => {
            advisor_request(state, body, |service, req: DraftRequest| {
                service.advisor_ignore_draft(req.draft_id)
            })
        }
        ("POST", "/api/sim_dispatch") => {
            let value = match json_body(true) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let command: SimCommand = match serde_json::from_value(
                value.get("command").cloned().unwrap_or(Value::Null),
            ) {
                Ok(c) => c,
                Err(e) => return bad_request(&format!("command 字段不合法: {e}")),
            };
            match with_service(state, |service| {
                let outcome = service.dispatch(command)?;
                if let Some(frame) = &outcome.frame {
                    state.broadcast(frame.clone());
                }
                Ok(outcome)
            }) {
                Ok(outcome) => (
                    200,
                    json!({"result": outcome.result, "frame": outcome.frame}),
                ),
                Err(e) => map_invalid_argument(e),
            }
        }
        ("POST", "/api/sim_set_speed") => {
            let value = match json_body(true) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let speed: SimSpeed =
                match serde_json::from_value(value.get("speed").cloned().unwrap_or(Value::Null)) {
                    Ok(s) => s,
                    Err(e) => return bad_request(&format!("speed 字段不合法: {e}")),
                };
            match with_service(state, |service| {
                let frame = service.set_speed(speed)?;
                state.broadcast(frame.clone());
                Ok(frame)
            }) {
                Ok(frame) => (200, json!(frame)),
                Err(e) => e,
            }
        }
        ("GET", "/api/sim_frames") => {
            let after_seq = query_param(query, "after_seq")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let frames = state.frames_after(after_seq);
            let latest = frames.last().map(|f| f.state_seq).unwrap_or(after_seq);
            (
                200,
                json!({
                    "frames": serde_json::to_value(&frames).unwrap_or(Value::Null),
                    "latest_state_seq": latest,
                }),
            )
        }
        ("POST", "/api/sim_save_game") | ("POST", "/api/sim_save") => {
            match with_service(state, |service| service.save_default_game(DISPLAY_VERSION)) {
                Ok(response) => (200, json!(response)),
                Err(error) => error,
            }
        }
        ("POST", "/api/sim_load_game") | ("POST", "/api/sim_load") => {
            let outcome = match state.replace_city(|service| {
                service.load_game(
                    gecheng_desktop_lib::save_repository::DEFAULT_SAVE_SLOT,
                    DISPLAY_VERSION,
                )
            }) {
                Ok(outcome) => outcome,
                Err(error) => return error,
            };
            state.broadcast(outcome.frame);
            (200, json!(outcome.response))
        }
        ("GET", "/api/sim_list_save_slots") => match with_service(state, |service| {
            service::save_slot_list_to_protocol(service.list_save_slots()?)
        }) {
            Ok(slots) => (200, json!(slots)),
            Err(error) => error,
        },
        ("GET", "/api/sim_list_map_presets") => {
            match with_service(state, |service| Ok(service.list_map_presets())) {
                Ok(presets) => (200, json!(presets)),
                Err(error) => error,
            }
        }
        ("POST", "/api/sim_new_city") => {
            let value = match json_body(true) {
                Ok(v) => v,
                Err(error) => return error,
            };
            let request: NewCityRequest = match serde_json::from_value(value) {
                Ok(request) => request,
                Err(error) => return bad_request(&format!("新城市请求不合法: {error}")),
            };
            let outcome = match state.replace_city(|service| {
                service.new_city(&request.city_name, &request.map_id, DISPLAY_VERSION)
            }) {
                Ok(outcome) => outcome,
                Err(error) => return map_invalid_argument(error),
            };
            state.broadcast(outcome.frame);
            (200, json!(outcome.response))
        }
        ("POST", "/api/sim_save_slot") => {
            let slot = match slot_from_body(body) {
                Ok(slot) => slot,
                Err(error) => return error,
            };
            match with_service(state, |service| {
                service.save_slot(&slot, DISPLAY_VERSION, service::unix_time_ms()?)
            }) {
                Ok(response) => (200, json!(response)),
                Err(error) => map_invalid_argument(error),
            }
        }
        ("POST", "/api/sim_load_slot") => {
            let slot = match slot_from_body(body) {
                Ok(slot) => slot,
                Err(error) => return error,
            };
            let outcome = match state.replace_city_slot(&slot) {
                Ok(outcome) => outcome,
                Err(error) => return error,
            };
            state.broadcast(outcome.frame);
            (200, json!(outcome.response))
        }
        ("POST", "/api/sim_delete_save_slot") => {
            let slot = match slot_from_body(body) {
                Ok(slot) => slot,
                Err(error) => return error,
            };
            match with_service(state, |service| service.delete_save_slot(&slot)) {
                Ok(response) => (200, json!(response)),
                Err(error) => map_invalid_argument(error),
            }
        }
        ("GET", "/api/sim_has_unsaved_progress") => {
            match with_service(state, |service| Ok(service.has_unsaved_progress())) {
                Ok(has_unsaved_progress) => (200, json!(has_unsaved_progress)),
                Err(error) => error,
            }
        }
        ("GET", "/api/sim_save_slot_info") => match with_service(state, |service| {
            Ok(service.save_slot_info(gecheng_desktop_lib::save_repository::DEFAULT_SAVE_SLOT))
        }) {
            Ok(info) => (200, json!(info)),
            Err(error) => error,
        },
        ("POST", "/api/sim_reset") => {
            let value = json_body(false).unwrap_or(Value::Null);
            let seed = reset_seed(&value);
            match state.replace_city(|service| service.reset(seed, "city-browser")) {
                Ok(()) => (200, json!({ "ok": true })),
                Err(e) => e,
            }
        }
        _ => (
            404,
            json!({ "code": "NotFound", "message": format!("未知路由: {method} {path}") }),
        ),
    }
}

fn reset_seed(value: &Value) -> [u8; 32] {
    let mut seed = DEFAULT_CITY_SEED;
    if let Some(n) = value.get("seed").and_then(|v| v.as_u64()) {
        seed = [0u8; 32];
        seed[..8].copy_from_slice(&n.to_le_bytes());
    }
    seed
}

fn with_service<T, F: FnOnce(&mut SimService) -> Result<T, sim_protocol::types::IpcError>>(
    state: &ServerState,
    f: F,
) -> Result<T, (u16, Value)> {
    match state.service.lock() {
        Ok(mut service) => f(&mut service).map_err(service_error),
        Err(_) => Err(lock_error()),
    }
}

fn service_error(e: sim_protocol::types::IpcError) -> (u16, Value) {
    let status = match e.code {
        IpcErrorCode::SaveNotFound => 404,
        IpcErrorCode::SaveCorrupted | IpcErrorCode::SaveIncompatible => 422,
        _ => 500,
    };
    (status, serde_json::to_value(&e).unwrap_or(Value::Null))
}

fn map_invalid_argument(error: (u16, Value)) -> (u16, Value) {
    if error.1.get("code") == Some(&Value::String("invalid_argument".into())) {
        (400, error.1)
    } else {
        error
    }
}

fn slot_load_error_response(error: gecheng_desktop_lib::service::SlotLoadError) -> (u16, Value) {
    let code = error.error.code;
    let payload = gecheng_desktop_lib::service::slot_load_error_to_protocol(error);
    (
        status_for_code(code),
        serde_json::to_value(payload).unwrap_or(Value::Null),
    )
}

fn status_for_code(code: IpcErrorCode) -> u16 {
    match code {
        IpcErrorCode::InvalidArgument => 400,
        IpcErrorCode::SaveNotFound => 404,
        IpcErrorCode::SaveCorrupted | IpcErrorCode::SaveIncompatible => 422,
        _ => 500,
    }
}

fn lock_error() -> (u16, Value) {
    (
        500,
        json!({ "code": "SimThreadUnavailable", "message": "模拟核心状态锁不可用" }),
    )
}

fn bad_request(message: &str) -> (u16, Value) {
    (400, json!({ "code": "BadRequest", "message": message }))
}

fn invalid_argument(message: &str) -> (u16, Value) {
    (
        400,
        json!({ "code": "invalid_argument", "message": message }),
    )
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            Some(v)
        } else {
            None
        }
    })
}

/// 读取一个 HTTP 请求：请求行 + 头 + Content-Length 体。只支持短小 JSON 请求。
fn read_request(stream: &mut TcpStream) -> Result<(String, String, Vec<u8>), String> {
    let mut raw: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream
            .read(&mut chunk)
            .map_err(|e| format!("读取请求失败: {e}"))?;
        if n == 0 {
            return Err("连接在发完请求前关闭".to_string());
        }
        raw.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_subsequence(&raw, b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if raw.len() > 64 * 1024 {
            return Err("请求头过大".to_string());
        }
    }
    let header_text = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let mut lines = header_text.lines();
    let request_line = lines.next().ok_or_else(|| "缺少请求行".to_string())?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    if method.is_empty() || path.is_empty() {
        return Err("请求行不合法".to_string());
    }
    let content_length: usize = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse().ok())
        .unwrap_or(0);
    if content_length > MAX_BODY_BYTES {
        return Err("请求体过大（上限 1 MiB）".to_string());
    }
    let mut body = raw[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream
            .read(&mut chunk)
            .map_err(|e| format!("读取请求体失败: {e}"))?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Ok((method, path, body))
}

fn respond(stream: &mut impl Write, status: u16, payload: Value) {
    let body = if status == 204 {
        Vec::new()
    } else {
        serde_json::to_vec(&payload).unwrap_or_default()
    };
    respond_bytes(stream, status, "application/json", &body);
}

fn respond_bytes(stream: &mut impl Write, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Error",
    };
    let headers = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(headers.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gecheng_desktop_lib::save_repository::SaveRepository;
    use sim_protocol::save::SaveMetadata;

    fn request(state: &ServerState, path: &str, json: &[u8]) -> (String, Vec<u8>) {
        let mut response = Vec::new();
        respond_to_request(&mut response, state, "POST", path, json);
        let split = find_subsequence(&response, b"\r\n\r\n").unwrap();
        let body = response.split_off(split + 4);
        (String::from_utf8(response).unwrap(), body)
    }

    fn post(state: &ServerState, path: &str, body: Value) -> Value {
        let (headers, bytes) = request(state, path, &serde_json::to_vec(&body).unwrap());
        assert!(headers.starts_with("HTTP/1.1 200"), "{headers}");
        assert!(headers.contains("Content-Type: application/json"));
        serde_json::from_slice(&bytes).unwrap()
    }

    fn build(state: &ServerState, command: Value) -> Value {
        let response = post(state, "/api/sim_dispatch", json!({ "command": command }));
        assert_eq!(response["result"]["ok"], true, "{response}");
        assert_eq!(response["result"]["rejected_tiles"], json!([]));
        response
    }

    fn district(zones: &[(u16, &str)]) -> ServerState {
        let state = ServerState {
            service: Mutex::new(SimService::new(DEFAULT_CITY_SEED, "http-inspect").unwrap()),
            frames: Mutex::new(VecDeque::new()),
        };
        build(
            &state,
            json!({
                "type": "PlaceRoadPath", "start": {"x": 2, "y": 1}, "end": {"x": 16, "y": 1},
                "bend": "horizontal_first"
            }),
        );
        for (def, x) in [("power_coal_s", 0), ("water_tower_s", 6)] {
            build(
                &state,
                json!({
                    "type": "PlaceBuilding", "def_id": def, "anchor": {"x": x, "y": 0}, "rotation": 0
                }),
            );
        }
        for &(x, zone) in zones {
            let coord = json!({"x": x, "y": 0});
            build(
                &state,
                json!({"type": "PlaceZoneRect", "zone": zone, "start": coord, "end": coord}),
            );
        }
        state
    }

    fn building(state: &ServerState, index: u16) -> Value {
        post(
            state,
            "/api/sim_inspect_building",
            json!({ "index": index }),
        )
    }

    fn environment_cell(state: &ServerState, layer: &str, index: usize) -> u8 {
        let input = serde_json::to_vec(&json!({"layer": layer})).unwrap();
        let (headers, bytes) = request(state, "/api/sim_get_overlay", &input);
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert!(headers.contains("Content-Type: application/octet-stream"));
        assert!(headers.contains("Content-Length: 4108\r\n"));
        assert_eq!(bytes.len(), 4108);
        let service = state.service.lock().unwrap();
        assert_eq!(&bytes[..4], &service.engine().city_epoch().to_le_bytes());
        assert_eq!(&bytes[4..12], &service.engine().state_seq().to_le_bytes());
        bytes[12 + index]
    }

    #[test]
    fn all_overlay_layers_are_binary_http_responses_matching_the_service() {
        let state = ServerState {
            service: Mutex::new(SimService::new(DEFAULT_CITY_SEED, "http-overlay").unwrap()),
            frames: Mutex::new(VecDeque::new()),
        };
        for (wire_layer, layer) in [
            ("power", OverlayLayer::Power),
            ("water", OverlayLayer::Water),
            ("pollution", OverlayLayer::Pollution),
            ("land_value", OverlayLayer::LandValue),
        ] {
            let expected = state.service.lock().unwrap().get_overlay(layer).unwrap();
            let input = serde_json::to_vec(&json!({"layer": wire_layer})).unwrap();
            let (headers, body) = request(&state, "/api/sim_get_overlay", &input);
            assert!(headers.starts_with("HTTP/1.1 200"));
            assert!(headers.contains("Content-Type: application/octet-stream"));
            assert!(headers.contains("Content-Length: 4108\r\n"));
            assert_eq!(body, expected);
        }
    }

    #[test]
    fn park_charge_is_immediate_but_hud_inspection_and_overlays_change_at_day_end() {
        let state = district(&[(2, "residential")]);
        let snapshot = || post(&state, "/api/sim_get_full_snapshot", json!({}));
        assert_eq!(snapshot()["hud"].get("happiness_avg"), Some(&Value::Null));
        let cells = || {
            (
                environment_cell(&state, "pollution", 2),
                environment_cell(&state, "land_value", 2),
            )
        };
        assert_eq!(cells(), (0, 102));
        let advance = |days| {
            state
                .service
                .lock()
                .unwrap()
                .advance_ticks(days * sim_core::clock::TICKS_PER_DAY)
                .unwrap()
                .unwrap()
        };
        let frame = advance(16);
        assert_eq!(frame.hud.happiness_avg, Some(35));
        assert_eq!(snapshot()["hud"]["happiness_avg"], 35);
        assert_eq!(
            building(&state, 2),
            json!({
                "city_epoch": frame.city_epoch, "state_seq": frame.state_seq, "index": 2,
                "building_id": 3, "anchor_index": 2, "def_id": "res_lv1", "level": 1, "abandoned": false,
                "residents": 10, "resident_capacity": 10, "jobs": 0, "job_capacity": 0,
                "powered": true, "watered": true, "land_value": 3, "pollution": 63,
                "good_days": 0, "bad_days": 0, "recover_days": 0,
                "satisfaction": {"tax": 0, "utilities": 10, "pollution": -15, "employment": -20,
                                 "park": 0, "policy": 0, "total": 35}
            })
        );
        assert_eq!(cells(), (160, 7)); // 63 和 3 按 floor(255 * v / 100) 编码
        let park = build(
            &state,
            json!({
                "type": "PlaceBuilding", "def_id": "park_small", "anchor": {"x": 3, "y": 0}, "rotation": 0
            }),
        );
        assert_eq!(park["result"]["accepted_tiles"], json!([3]));
        assert_eq!(park["result"]["total_cost_cents"], 50_000);
        assert_eq!(
            park["frame"]["hud"]["treasury_cents"],
            frame.hud.treasury_cents - 50_000
        );
        assert_eq!(park["frame"]["hud"]["happiness_avg"], 35);
        assert_eq!(building(&state, 3).get("satisfaction"), Some(&Value::Null));
        assert_eq!(cells(), (160, 7));
        let next = advance(1);
        assert_ne!(next.overlay_rev, frame.overlay_rev);
        let home = building(&state, 2);
        assert_eq!(home["pollution"], 59);
        assert_eq!(home["land_value"], 21);
        assert_eq!(home["satisfaction"]["pollution"], -14);
        assert_eq!(home["satisfaction"]["park"], 16);
        assert_eq!(home["satisfaction"]["total"], 52);
        assert_eq!(snapshot()["hud"]["happiness_avg"], 52);
        assert_eq!(cells(), (150, 53));
    }

    #[test]
    fn business_inspections_include_jobs_and_category_specific_scores() {
        let state = district(&[(2, "commercial"), (4, "industrial")]);
        state.service.lock().unwrap().advance_ticks(160).unwrap();
        let taxes = build(
            &state,
            json!({"type": "SetTaxRates", "r": null, "c": 13, "i": 5}),
        );
        let frame = &taxes["frame"];
        for (index, def, jobs, pollution, tax, penalty, total) in [
            (2, "com_lv1", 8, 76, -12, -19, 39),
            (4, "ind_lv1", 12, 69, 12, 0, 82),
        ] {
            assert_eq!(
                building(&state, index),
                json!({
                    "city_epoch": frame["city_epoch"], "state_seq": frame["state_seq"], "index": index,
                    "building_id": index + 1, "anchor_index": index, "def_id": def, "level": 1,
                    "abandoned": false, "residents": 0, "resident_capacity": 0,
                    "jobs": jobs, "job_capacity": jobs, "powered": true, "watered": true,
                    "land_value": 0, "pollution": pollution, "good_days": 0, "bad_days": 0, "recover_days": 0,
                    "satisfaction": {"tax": tax, "utilities": 10, "pollution": penalty,
                                     "employment": 0, "park": 0, "policy": 0, "total": total}
                })
            );
        }
    }

    #[test]
    fn building_inspection_distinguishes_empty_tiles_facilities_and_bad_requests() {
        let state = district(&[]);
        assert_eq!(building(&state, 4095), Value::Null);
        let plant = building(&state, 65);
        assert_eq!(plant["anchor_index"], 0);
        assert_eq!(plant.get("satisfaction"), Some(&Value::Null));
        for (index, code) in [
            (json!(-1), "invalid_argument"),
            (json!(4096), "invalid_argument"),
            (json!(0.5), "BadRequest"),
            (json!(null), "BadRequest"),
        ] {
            let input = serde_json::to_vec(&json!({"index": index})).unwrap();
            let (headers, body) = request(&state, "/api/sim_inspect_building", &input);
            assert!(headers.starts_with("HTTP/1.1 400"));
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap()["code"],
                code
            );
        }
    }

    #[test]
    fn ai_config_routes_validate_requests_and_keep_key_private() {
        let dir = tempfile::tempdir().unwrap();
        let ai = AiAdvisor::new(dir.path().to_owned());
        let state = ServerState {
            service: Mutex::new(SimService::new(DEFAULT_CITY_SEED, "http-settings").unwrap()),
            frames: Mutex::new(VecDeque::new()),
        };
        let key = "demo-token-value";
        let call = |method: &str, path: &str, body: &[u8], expected: u16| {
            let (status, payload) = route_with_ai(&state, method, path, body, || &ai);
            let text = payload.to_string();
            assert!(!text.contains(key));
            assert!(!text.contains("api_key"));
            assert_eq!(status, expected, "{method} {path}");
            payload
        };
        let get = "/api/ai_get_config";
        let set = "/api/ai_set_config";
        let mut config = call("GET", get, b"", 200);
        assert_eq!(config["key_configured"], false);
        config["config"]["enabled"] = json!(true);
        config["config"]["base_url"] = json!("https://example.invalid/v1");
        config["config"]["daily_limit"] = json!(18);
        let mut update = json!({"config": config["config"], "api_key": key});
        let bytes = serde_json::to_vec(&update).unwrap();
        call("POST", set, &bytes[..bytes.len() - 1], 400);
        let saved = call("POST", set, &bytes, 200);
        assert_eq!(saved["key_configured"], true);
        assert_eq!(saved["config"], config["config"]);
        assert_eq!(call("GET", get, b"", 200), saved);
        assert_eq!(call("POST", get, b"{}", 200), saved);

        let blank = json!({"config": config["config"], "api_key": "   "});
        let error = call("POST", set, &serde_json::to_vec(&blank).unwrap(), 400);
        assert_eq!(error["code"], "invalid_argument");
        assert_eq!(error["message"], "API Key 不能为空或全为空白");
        update["config"]["daily_limit"] = json!(201);
        let invalid = serde_json::to_vec(&update).unwrap();
        call("POST", set, &invalid, 400);
        assert_eq!(call("GET", get, b"", 200), saved);
        let cleared = call("POST", "/api/ai_clear_key", b"{}", 200);
        assert_eq!(cleared, config);
        let result = call("POST", "/api/ai_test_connection", b"{}", 200);
        assert_eq!(result, json!({"ok": false, "reason": "not_configured"}));
        let usage = call("GET", "/api/ai_usage_today", b"", 200);
        assert_eq!(usage["used_today"], 0);
        assert_eq!(usage["daily_limit"], 18);
    }

    #[test]
    fn free_question_and_quota_routes_without_credentials() {
        let dir = tempfile::tempdir().unwrap();
        HTTP_AI.get_or_init(|| AiAdvisor::new(dir.path().to_owned()));
        let state = ServerState {
            service: Mutex::new(SimService::new(DEFAULT_CITY_SEED, "http-ai").unwrap()),
            frames: Mutex::new(VecDeque::new()),
        };
        let epoch = state.service.lock().unwrap().engine().city_epoch();
        let path = "/api/advisor_free_question";
        let valid = json!({"question": "如何改善供电？", "city_epoch": epoch});
        let answer = post(&state, path, valid);
        assert_eq!(answer["mode"], "local_rules");
        assert_eq!(answer["city_epoch"], epoch);
        assert_eq!(answer["fallback_reason"], "not_configured");
        assert!(!answer["answer"].as_str().unwrap().is_empty());

        let invalid_epoch = br#"{"question":"x","city_epoch":"1"}"#;
        for body in [b"{".as_slice(), b"{}", invalid_epoch] {
            assert_eq!(route(&state, "POST", path, body).0, 400);
        }
        let empty = serde_json::to_vec(&json!({"question": "  ", "city_epoch": epoch})).unwrap();
        let (status, error) = route(&state, "POST", path, &empty);
        assert_eq!(status, 400);
        assert_eq!(error["code"], "invalid_argument");

        let usage = post(&state, "/api/ai_usage_today", json!({}));
        assert_eq!(usage["used_today"], 0);
        assert_eq!(usage["daily_limit"], 50);
        assert_eq!(usage["date"].as_str().unwrap().len(), 10);
        let usage_get = route(&state, "GET", "/api/ai_usage_today", b"");
        assert_eq!(usage_get, (200, usage));
        let city = post(&state, "/api/ai_city_quota_status", json!({}));
        assert_eq!(
            city,
            json!({
                "city_id": "http-ai",
                "tokens_used": 0,
                "token_limit": 200_000,
                "exhausted": false
            })
        );
        let city_get = route(&state, "GET", "/api/ai_city_quota_status", b"");
        assert_eq!(city_get, (200, city));
    }

    #[test]
    fn advisor_routes_accept_only_ids_and_broadcast_one_combined_frame() {
        let mut service = SimService::new(DEFAULT_CITY_SEED, "http-advisor").unwrap();
        let mut city = service.engine().state().clone();
        city.treasury_cents = 0;
        service
            .load_payload(&sim_core::save::encode_state_payload(&city).unwrap())
            .unwrap();
        let state = ServerState {
            service: Mutex::new(service),
            frames: Mutex::new(VecDeque::new()),
        };
        let diagnose = || {
            let response = post(
                &state,
                "/api/advisor_diagnose",
                json!({"query":"diagnose_bottleneck"}),
            );
            assert_eq!(response["drafts"][0]["rule_id"], "A01");
            response["drafts"][0]["draft_id"].as_u64().unwrap()
        };
        let first = json!({"draft_id":diagnose()});
        let id = diagnose();
        let second = json!({"draft_id":id});
        let preview = post(&state, "/api/advisor_preview_draft", second.clone());
        assert_eq!(preview["status"], "pending");
        assert_eq!(
            preview["changes"][0],
            json!({"field":"tax_r","before":9,"after":11})
        );
        assert_eq!(
            post(&state, "/api/advisor_ignore_draft", first.clone()),
            json!({"type":"Ignored"})
        );
        assert_eq!(
            post(&state, "/api/advisor_apply_draft", first),
            json!({"type":"Rejected","status":"ignored"})
        );

        let actions = json!({"taxes":{"residential":0}});
        for (path, input, code) in [
            (
                "/api/advisor_diagnose",
                json!({"query":"unknown"}),
                "BadRequest",
            ),
            (
                "/api/advisor_preview_draft",
                json!({"draft_id":-1}),
                "BadRequest",
            ),
            ("/api/advisor_ignore_draft", json!({}), "BadRequest"),
            (
                "/api/advisor_apply_draft",
                json!({"draft_id":id,"actions":actions}),
                "BadRequest",
            ),
            (
                "/api/sim_dispatch",
                json!({"command":{
                    "type":"ApplyAdvisorDraft", "draft_id":id, "actions":actions
                }}),
                "invalid_argument",
            ),
        ] {
            let (status, error) = route(&state, "POST", path, &serde_json::to_vec(&input).unwrap());
            assert_eq!(status, 400, "{error}");
            assert_eq!(error["code"], code);
        }
        assert!(state.frames_after(0).is_empty());
        assert!(state
            .service
            .lock()
            .unwrap()
            .engine()
            .export_replay()
            .is_empty());
        let applied = post(&state, "/api/advisor_apply_draft", second.clone());
        assert_eq!(applied["type"], "Applied");
        assert_eq!(applied["command"]["state_seq"], 1);
        assert_eq!(
            post(&state, "/api/advisor_apply_draft", second),
            json!({"type":"Rejected","status":"applied"})
        );
        let frames = state.frames_after(0);
        assert_eq!(frames.len(), 1);
        assert_eq!((frames[0].hud.tax_r, frames[0].hud.budget_water), (11, 70));
        assert_eq!(
            state.service.lock().unwrap().engine().export_replay().len(),
            1
        );
    }

    #[test]
    fn finance_dispatch_matches_both_snapshots_and_the_polled_frames() {
        let mut service = SimService::new(DEFAULT_CITY_SEED, "http-finance").unwrap();
        let mut city = service.engine().state().clone();
        city.treasury_cents = -1_000_000;
        let payload = sim_core::save::encode_state_payload(&city).unwrap();
        service.load_payload(&payload).unwrap();
        service
            .advance_ticks(3 * sim_core::clock::TICKS_PER_MONTH)
            .unwrap();
        let state = ServerState {
            service: Mutex::new(service),
            frames: Mutex::new(VecDeque::new()),
        };
        let get = |path: &str| {
            let (status, body) = route(&state, "GET", path, &[]);
            assert_eq!(status, 200);
            body
        };
        let dispatch = |command: Value| {
            let request = serde_json::to_vec(&json!({ "command": command })).unwrap();
            let (status, response) = route(&state, "POST", "/api/sim_dispatch", &request);
            assert_eq!(status, 200);
            response
        };
        let initial = get("/api/snapshot");
        assert_eq!(initial["hud"]["emergency_aid_available"], true);
        assert_eq!(initial["hud"]["is_bankrupt"], true);
        assert_eq!(initial["hud"]["deficit_warning"], true);
        let mut seq = initial["state_seq"].as_u64().unwrap();
        for command in [
            json!({"type": "SetTaxRates", "r": 12, "c": 8, "i": 0}),
            json!({"type": "SetBudget", "power": 60, "water": 75}),
            json!({"type": "AcceptEmergencyAid"}),
        ] {
            let response = dispatch(command);
            let frame = &response["frame"];
            assert_eq!(response["result"]["ok"], true);
            assert_eq!(response["result"]["state_seq"], seq + 1);
            assert_eq!(frame["state_seq"], seq + 1);
            assert_eq!(frame["dirty_tiles"], json!([]));
            assert_eq!(frame["hud"]["speed"], "paused");
            assert_eq!(frame["hud"]["tick"], initial["hud"]["tick"]);
            let snapshot = get("/api/snapshot");
            assert_eq!(snapshot["state_seq"], frame["state_seq"]);
            assert_eq!(snapshot["hud"], frame["hud"]);
            let polled = get(&format!("/api/sim_frames?after_seq={seq}"));
            assert_eq!(polled["frames"], json!([frame]));
            seq += 1;
        }

        let (headers, body) = request(&state, "/api/sim_get_full_snapshot", b"{}");
        assert!(headers.starts_with("HTTP/1.1 200"));
        let full: Value = serde_json::from_slice(&body).unwrap();
        let hud = &full["hud"];
        assert_eq!(hud, &get("/api/snapshot")["hud"]);
        assert_eq!(hud["tax_r"], 12);
        assert_eq!(hud["tax_c"], 8);
        assert_eq!(hud["tax_i"], 0);
        assert_eq!(hud["budget_power"], 60);
        assert_eq!(hud["budget_water"], 75);
        assert_eq!(hud["treasury_cents"], 1_000_000);
        assert_eq!(hud["is_bankrupt"], false);
        assert_eq!(hud["deficit_warning"], false);
        assert_eq!(hud["emergency_aid_available"], false);
        assert_eq!(hud["emergency_aid_claimed"], true);
        assert_eq!(hud["monthly_records"], initial["hud"]["monthly_records"]);

        let frames = get("/api/sim_frames");
        let rejected = dispatch(json!({"type": "AcceptEmergencyAid"}));
        assert_eq!(rejected["result"]["ok"], false);
        assert_eq!(rejected["result"]["error"]["type"], "InvalidArgument");
        assert_eq!(rejected["result"]["state_seq"], seq);
        assert_eq!(rejected.get("frame"), Some(&Value::Null));
        assert_eq!(get("/api/sim_frames"), frames);
        assert_eq!(get("/api/snapshot")["hud"], *hud);
    }

    #[test]
    fn unchanged_and_rejected_finance_commands_preserve_the_poll_queue() {
        let state = ServerState {
            service: Mutex::new(SimService::new(DEFAULT_CITY_SEED, "queue").unwrap()),
            frames: Mutex::new(VecDeque::new()),
        };
        let dispatch = |command: Value| {
            let body = serde_json::to_vec(&json!({"command": command})).unwrap();
            let (headers, bytes) = request(&state, "/api/sim_dispatch", &body);
            assert!(headers.starts_with("HTTP/1.1 200"));
            serde_json::from_slice::<Value>(&bytes).unwrap()
        };
        let first = dispatch(json!({"type": "SetBudget", "power": 55}));
        let queue = || route(&state, "GET", "/api/sim_frames", &[]).1;
        let pending = queue();
        assert_eq!(pending["frames"], json!([first["frame"]]));
        for (command, ok) in [
            (json!({"type": "SetTaxRates", "r": 9}), true),
            (json!({"type": "SetBudget", "power": 55}), true),
            (json!({"type": "SetTaxRates", "r": 21}), false),
            (json!({"type": "SetBudget", "water": 101}), false),
            (json!({"type": "AcceptEmergencyAid"}), false),
        ] {
            let response = dispatch(command);
            assert_eq!(response["result"]["ok"], ok);
            assert_eq!(response["result"]["state_seq"], first["frame"]["state_seq"]);
            if !ok {
                assert_eq!(response["result"]["error"]["type"], "InvalidArgument");
            }
            assert_eq!(response.get("frame"), Some(&Value::Null));
            assert_eq!(queue(), pending);
        }
    }

    #[test]
    fn city_replacement_clears_queued_frames_only_on_success() {
        let state = ServerState {
            service: Mutex::new(SimService::new(DEFAULT_CITY_SEED, "replace").unwrap()),
            frames: Mutex::new(VecDeque::new()),
        };
        let snapshot = || route(&state, "GET", "/api/snapshot", &[]).1;
        let initial = snapshot();
        let change = br#"{"command":{"type":"SetTaxRates","c":15,"i":0}}"#;
        let saved = route(&state, "POST", "/api/sim_dispatch", change).1;
        assert_eq!(saved["frame"]["hud"]["tax_c"], 15);
        let payload = state.service.lock().unwrap().encode_payload().unwrap();
        assert!(state
            .replace_city(|service| service.load_payload(b"invalid"))
            .is_err());
        assert_eq!(state.frames_after(0).len(), 1);
        assert_eq!(snapshot()["hud"], saved["frame"]["hud"]);

        assert_eq!(route(&state, "POST", "/api/sim_reset", b"{}").0, 200);
        let fresh = snapshot();
        assert_eq!(fresh["hud"], initial["hud"]);
        assert_eq!(
            fresh["city_epoch"],
            initial["city_epoch"].as_u64().unwrap() + 1
        );
        assert_eq!(fresh["state_seq"], 0);
        assert!(state.frames_after(0).is_empty());

        let other = br#"{"command":{"type":"SetBudget","water":30}}"#;
        let updated = route(&state, "POST", "/api/sim_dispatch", other).1;
        assert_eq!(updated["frame"]["state_seq"], 1);
        assert_eq!(updated["frame"]["hud"]["budget_water"], 30);
        assert_eq!(state.frames_after(0).len(), 1);
        state
            .replace_city(|service| service.load_payload(&payload))
            .unwrap();
        let loaded = snapshot();
        assert_eq!(
            loaded["city_epoch"],
            fresh["city_epoch"].as_u64().unwrap() + 1
        );
        assert_eq!(loaded["state_seq"], 0);
        assert_eq!(loaded["hud"], saved["frame"]["hud"]);
        assert!(state.frames_after(0).is_empty());
    }

    #[test]
    fn existing_service_errors_keep_their_status() {
        let (status, body) = service_error(sim_protocol::types::IpcError {
            code: IpcErrorCode::InvalidArgument,
            message: "bad input".into(),
        });
        assert_eq!(status, 500);
        assert_eq!(body["code"], "invalid_argument");
    }

    #[test]
    fn new_city_routes_list_presets_and_validate_requests() {
        let state = ServerState {
            service: Mutex::new(SimService::new(DEFAULT_CITY_SEED, "http-new").unwrap()),
            frames: Mutex::new(VecDeque::new()),
        };
        let listed = route(&state, "GET", "/api/sim_list_map_presets", b"");
        assert_eq!(listed.0, 200);
        assert_eq!(listed.1[0]["id"], "plain");
        assert_eq!(listed.1[1]["id"], "coastal_plain");
        assert_eq!(listed.1[2]["id"], "river_valley");

        let created = route(
            &state,
            "POST",
            "/api/sim_new_city",
            &serde_json::to_vec(&json!({
                "city_name": "  滨海城  ",
                "map_id": "coastal_plain"
            }))
            .unwrap(),
        );
        assert_eq!(created.0, 200);
        assert_eq!(created.1["snapshot"]["city_name"], "滨海城");
        assert_eq!(created.1["snapshot"]["map_id"], "coastal_plain");
        assert_eq!(created.1["snapshot"]["state_seq"], 0);
        // 新城帧的 state_seq 为 0，`frames_after(0)` 按 `> after_seq` 过滤不到它；直接检查队列。
        {
            let frames = state.frames.lock().unwrap();
            assert_eq!(frames.len(), 1);
            assert_eq!(frames[0].state_seq, 0);
            assert_eq!(frames[0].dirty_tiles.len(), 4096);
            assert_eq!(
                frames[0].city_epoch,
                created.1["snapshot"]["city_epoch"].as_u64().unwrap() as u32
            );
        }

        for value in [
            json!({"city_name": "合法城", "map_id": "unknown"}),
            json!({"city_name": "state_seq", "map_id": "plain"}),
        ] {
            let body = serde_json::to_vec(&value).unwrap();
            let failed = route(&state, "POST", "/api/sim_new_city", &body);
            assert_eq!(failed.0, 400);
            assert_eq!(failed.1["code"], "invalid_argument");
        }
        for body in [b"{}".as_slice(), b"not-json".as_slice()] {
            assert!(route(&state, "POST", "/api/sim_new_city", body).0 >= 400);
        }
    }

    #[test]
    fn save_game_routes_use_slot_envelope_and_protect_failed_loads() {
        let root = std::env::temp_dir().join(format!(
            "gecheng-http-save-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let state = ServerState {
            service: Mutex::new(
                SimService::new_with_repository(
                    DEFAULT_CITY_SEED,
                    "http-save",
                    LocalSaveRepository::new(&root),
                )
                .unwrap(),
            ),
            frames: Mutex::new(VecDeque::new()),
        };

        let info = route(&state, "GET", "/api/sim_save_slot_info", b"");
        assert_eq!(info.0, 200);
        assert_eq!(info.1["status"], "empty");
        assert_eq!(info.1["exists"], false);

        build(
            &state,
            json!({
                "type": "PlaceRoadPath",
                "start": {"x": 4, "y": 4},
                "end": {"x": 4, "y": 4},
                "bend": "horizontal_first"
            }),
        );
        let saved = route(&state, "POST", "/api/sim_save_game", b"{}");
        assert_eq!(saved.0, 200);
        assert_eq!(saved.1["slot"], "slot-1");
        assert_eq!(saved.1["revision"], 1);
        let committed = std::fs::read(root.join("slot-1.simsave")).unwrap();

        let info = route(&state, "GET", "/api/sim_save_slot_info", b"");
        assert_eq!(info.1["status"], "ready");
        assert_eq!(info.1["exists"], true);
        assert_eq!(info.1["revision"], 1);

        build(
            &state,
            json!({
                "type": "PlaceRoadPath",
                "start": {"x": 5, "y": 4},
                "end": {"x": 5, "y": 4},
                "bend": "horizontal_first"
            }),
        );
        let before_failed_load = route(&state, "GET", "/api/snapshot", b"").1;
        std::fs::write(root.join("slot-1.simsave"), b"truncated").unwrap();
        let failed = route(&state, "POST", "/api/sim_load_game", b"{}");
        assert_eq!(failed.0, 422);
        assert_eq!(failed.1["code"], "save_corrupted");
        assert_eq!(
            route(&state, "GET", "/api/snapshot", b"").1,
            before_failed_load
        );

        std::fs::write(root.join("slot-1.simsave"), committed).unwrap();
        let loaded = route(&state, "POST", "/api/sim_load_game", b"{}");
        assert_eq!(loaded.0, 200);
        assert_eq!(loaded.1["revision"], 1);
        assert_eq!(loaded.1["snapshot"]["state_seq"], 0);
        assert_eq!(
            state
                .frames
                .lock()
                .unwrap()
                .back()
                .unwrap()
                .dirty_tiles
                .len(),
            4096
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn save_slot_routes_keep_three_manual_slots_independent() {
        let root = std::env::temp_dir().join(format!(
            "gecheng-http-slot-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let state = ServerState {
            service: Mutex::new(
                SimService::new_with_repository(
                    DEFAULT_CITY_SEED,
                    "http-slots",
                    LocalSaveRepository::new(&root),
                )
                .unwrap(),
            ),
            frames: Mutex::new(VecDeque::new()),
        };

        let mut saved = Vec::new();
        for (slot, x) in [("slot-1", 1), ("slot-2", 2), ("slot-3", 3)] {
            build(
                &state,
                json!({
                    "type": "PlaceRoadPath",
                    "start": {"x": x, "y": 1},
                    "end": {"x": x, "y": 1},
                    "bend": "horizontal_first"
                }),
            );
            let response = route(
                &state,
                "POST",
                "/api/sim_save_slot",
                &serde_json::to_vec(&json!({"slot": slot})).unwrap(),
            );
            assert_eq!(response.0, 200);
            assert_eq!(response.1["slot"], slot);
            saved.push((slot, route(&state, "GET", "/api/snapshot", b"").1));
        }

        let list = route(&state, "GET", "/api/sim_list_save_slots", b"");
        assert_eq!(list.0, 200);
        assert_eq!(list.1["manual_slots"].as_array().unwrap().len(), 3);
        assert!(list.1["autosaves"].is_array());
        assert!(!list.1["has_unsaved_progress"].as_bool().unwrap());

        for (slot, expected) in saved {
            let loaded = route(
                &state,
                "POST",
                "/api/sim_load_slot",
                &serde_json::to_vec(&json!({"slot": slot})).unwrap(),
            );
            assert_eq!(loaded.0, 200);
            assert_eq!(loaded.1["slot"], slot);
            assert_eq!(loaded.1["snapshot"]["hud"], expected["hud"]);
            assert_eq!(loaded.1["snapshot"]["tiles"], expected["tiles"]);
        }

        let saved = route(
            &state,
            "POST",
            "/api/sim_save_slot",
            br#"{"slot":"slot-1"}"#,
        );
        assert_eq!(saved.0, 200);
        assert!(!route(&state, "GET", "/api/sim_has_unsaved_progress", b"")
            .1
            .as_bool()
            .unwrap());
        build(
            &state,
            json!({
                "type": "PlaceRoadPath",
                "start": {"x": 8, "y": 1},
                "end": {"x": 8, "y": 1},
                "bend": "horizontal_first"
            }),
        );
        assert!(route(&state, "GET", "/api/sim_has_unsaved_progress", b"")
            .1
            .as_bool()
            .unwrap());

        let deleted = route(
            &state,
            "POST",
            "/api/sim_delete_save_slot",
            br#"{"slot":"slot-2"}"#,
        );
        assert_eq!(deleted, (200, json!({"slot": "slot-2", "deleted": true})));
        let invalid = route(
            &state,
            "POST",
            "/api/sim_delete_save_slot",
            br#"{"slot":"slot-9"}"#,
        );
        assert_eq!(invalid.0, 400);
        assert_eq!(invalid.1["code"], "invalid_argument");
        assert_eq!(route(&state, "POST", "/api/sim_save_slot", b"{}").0, 400);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_slot_load_returns_valid_fallback_and_preserves_city() {
        let root = std::env::temp_dir().join(format!(
            "gecheng-http-fallback-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let state = ServerState {
            service: Mutex::new(
                SimService::new_with_repository(
                    DEFAULT_CITY_SEED,
                    "http-fallback",
                    LocalSaveRepository::new(&root),
                )
                .unwrap(),
            ),
            frames: Mutex::new(VecDeque::new()),
        };
        build(
            &state,
            json!({
                "type": "PlaceRoadPath",
                "start": {"x": 4, "y": 4},
                "end": {"x": 4, "y": 4},
                "bend": "horizontal_first"
            }),
        );
        let saved = route(
            &state,
            "POST",
            "/api/sim_save_slot",
            br#"{"slot":"slot-1"}"#,
        );
        assert_eq!(saved.0, 200);
        let service = state.service.lock().unwrap();
        let mut repository = LocalSaveRepository::new(&root);
        repository
            .save(
                "auto-000001",
                service.engine(),
                &SaveMetadata {
                    city_name: "格城".into(),
                    updated_at: 1_800_000_000_000,
                    display_version: DISPLAY_VERSION.into(),
                    map_preset: "plain".into(),
                },
            )
            .unwrap();
        drop(service);

        let before = route(&state, "GET", "/api/snapshot", b"").1;
        std::fs::copy(
            root.join("auto-000001.simsave"),
            root.join("auto-000002.simsave"),
        )
        .unwrap();
        std::fs::write(root.join("auto-000002.simsave"), b"broken").unwrap();
        let failed = route(
            &state,
            "POST",
            "/api/sim_load_slot",
            br#"{"slot":"auto-000002"}"#,
        );
        assert_eq!(failed.0, 422);
        assert_eq!(failed.1["code"], "save_corrupted");
        assert!(failed.1["message"].is_string());
        assert_eq!(failed.1["fallback"]["slot"], "auto-000001");
        assert_eq!(route(&state, "GET", "/api/snapshot", b"").1, before);
        assert_eq!(route(&state, "POST", "/api/sim_load_slot", b"{}").0, 400);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn water_overlay_matches_the_desktop_service() {
        use sim_protocol::{BendDirection, TileCoord};

        let mut service = SimService::new(DEFAULT_CITY_SEED, "http-water").unwrap();
        let road = TileCoord { x: 0, y: 1 };
        for command in [
            SimCommand::PlaceRoadPath {
                start: road,
                end: road,
                bend: BendDirection::HorizontalFirst,
            },
            SimCommand::PlaceBuilding {
                def_id: "water_tower_s".into(),
                anchor: TileCoord { x: 0, y: 0 },
                rotation: 0,
            },
        ] {
            assert!(service.dispatch(command).unwrap().result.ok);
        }
        service.advance_ticks(1).unwrap();
        let expected = service.get_overlay(OverlayLayer::Water).unwrap();
        assert_eq!(expected[12], 255);
        let state = ServerState {
            service: Mutex::new(service),
            frames: Mutex::new(VecDeque::new()),
        };
        let (headers, body) = request(&state, "/api/sim_get_overlay", br#"{"layer":"water"}"#);
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert!(headers.contains("Content-Type: application/octet-stream"));
        assert!(headers.contains("Content-Length: 4108\r\n"));
        assert_eq!(body, expected);
        let (_, body) = request(&state, "/api/sim_inspect_tile", br#"{"index":0}"#);
        let tile: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(tile["water"]["supply"], 600);
        assert_eq!(tile["water"]["building"]["is_source"], true);
    }

    #[test]
    fn power_queries_preserve_json_and_binary_contracts() {
        let state = ServerState {
            service: Mutex::new(SimService::new(DEFAULT_CITY_SEED, "http-test").unwrap()),
            frames: Mutex::new(VecDeque::new()),
        };
        let inspect = "/api/sim_inspect_tile";
        let overlay = "/api/sim_get_overlay";
        let (headers, body) = request(&state, inspect, br#"{"index":4095}"#);
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert!(headers.contains("Content-Type: application/json"));
        let tile: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(tile["index"], 4095);
        assert_eq!(tile.get("power"), Some(&Value::Null));

        let (headers, body) = request(&state, overlay, br#"{"layer":"power"}"#);
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert!(headers.contains("Content-Type: application/octet-stream"));
        assert!(headers.contains("Content-Length: 4108\r\n"));
        assert!(headers.contains("Connection: close\r\n"));
        assert_eq!(body.len(), 4108);
        let with_query = request(
            &state,
            "/api/sim_get_overlay?rev=1",
            br#"{"layer":"power"}"#,
        );
        assert_eq!(with_query.0, headers);
        assert_eq!(with_query.1, body);
        assert_eq!(
            body,
            state
                .service
                .lock()
                .unwrap()
                .get_overlay(OverlayLayer::Power)
                .unwrap()
        );

        for (path, input, code) in [
            (inspect, r#"{"index":4096}"#, "invalid_argument"),
            (inspect, r#"{"index":0.5}"#, "BadRequest"),
            (overlay, "", "BadRequest"),
            (overlay, "{}", "BadRequest"),
            (overlay, r#"{"layer":null}"#, "BadRequest"),
            (overlay, r#"{"layer":"other"}"#, "BadRequest"),
        ] {
            let (headers, body) = request(&state, path, input.as_bytes());
            assert!(headers.starts_with("HTTP/1.1 400"));
            assert!(headers.contains("Content-Type: application/json"));
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap()["code"],
                code
            );
        }
        assert!(state.frames.lock().unwrap().is_empty());
    }
}
