#![forbid(unsafe_code)]

//! Tauri 壳层：把 IPC 命令转给 [`service::SimService`]，负责状态帧广播。
//!
//! 业务与校验在 `service.rs`（可 `cargo test` 覆盖），这一层只做 Tauri 适配：
//! 命令注册、托管状态、Channel 广播。

use ai_advisor::AiAdvisor;

pub mod ai_advisor;
pub mod ai_buzz;
pub mod ai_gateway;
pub mod ai_quota;
pub mod ai_rewrite;
pub mod ai_secrets;
pub mod autosave;
pub mod diag_export;
pub mod playtest_metrics;
pub mod save_repository;
pub mod service;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use sim_protocol::types::{
    AdvisorDraftPreview, AdvisorDraftResult, AdvisorQueryKind, AdvisorResponse, BuildingInspection,
    CommandResult, DeleteSlotResponse, FullSnapshot, IpcError, IpcErrorCode, LoadGameResponse,
    MapPresetInfo, NewCityRequest, NewCityResponse, OverlayLayer, SaveGameResponse, SaveSlotInfo,
    SaveSlotList, SimCommand, SimSpeed, SlotLoadError, StateFrame, TileInspection,
};
use tauri::ipc::{Channel, Response};
use tauri::{Manager, State};

use save_repository::{LocalSaveRepository, DEFAULT_SAVE_SLOT};
use service::{unix_time_ms, SimService, DEFAULT_CITY_SEED};

/// 构建期由 build.rs 从根 VERSION 注入的四段展示版本号（不入内核状态与哈希）。
pub const DISPLAY_VERSION: &str = env!("SIMCITY_DISPLAY_VERSION");

/// `.manage()` 托管的实际类型。命令的 `State<'_, T>` 必须与它完全一致，
/// 否则 Tauri 运行时找不到状态，所有 IPC 都会失败（v0.0.0.4 点击无反应的根因）。
pub type SharedSim = std::sync::Arc<ManagedSim>;

/// Tauri 托管的模拟状态与订阅通道表。
pub struct ManagedSim {
    service: Mutex<SimService>,
    subscribers: Mutex<BTreeMap<u64, Channel<StateFrame>>>,
    next_sub_id: AtomicU64,
}

impl ManagedSim {
    fn new() -> Result<Self, String> {
        let service = SimService::new(DEFAULT_CITY_SEED, "city-0001").map_err(|e| e.message)?;
        Ok(Self {
            service: Mutex::new(service),
            subscribers: Mutex::new(BTreeMap::new()),
            next_sub_id: AtomicU64::new(1),
        })
    }

    /// 服务在同一把锁下推进到期 Tick 并检查自动存档，解锁后再广播。
    fn pump(&self) -> Option<StateFrame> {
        self.service.lock().ok()?.pump(DISPLAY_VERSION).ok()?
    }

    fn broadcast_frame(&self, frame: &StateFrame) {
        let mut stale_ids = Vec::new();
        if let Ok(mut subs) = self.subscribers.lock() {
            for (&id, channel) in subs.iter() {
                if channel.send(frame.clone()).is_err() {
                    stale_ids.push(id);
                }
            }
            for id in stale_ids {
                subs.remove(&id);
            }
        }
    }
}

fn lock_err(what: &str) -> IpcError {
    IpcError {
        code: IpcErrorCode::SimThreadUnavailable,
        message: format!("{what}锁不可用"),
    }
}

/// 获取全量快照（启动初始化与 `state_seq` 失步兜底）。
#[tauri::command]
fn sim_get_full_snapshot(state: State<'_, SharedSim>) -> Result<FullSnapshot, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.full_snapshot(DISPLAY_VERSION)
}

/// 与 HTTP 的 `GET /api/snapshot` 共用全量快照语义。
#[tauri::command]
fn sim_get_snapshot(state: State<'_, SharedSim>) -> Result<FullSnapshot, IpcError> {
    sim_get_full_snapshot(state)
}

/// 将当前城市原子保存到唯一手动槽位。
#[tauri::command]
fn sim_save_game(state: State<'_, SharedSim>) -> Result<SaveGameResponse, IpcError> {
    let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.save_game(DEFAULT_SAVE_SLOT, DISPLAY_VERSION, unix_time_ms()?)
}

/// 仅在完整解码、校验与新引擎恢复成功后切换当前城市。
#[tauri::command]
fn sim_load_game(state: State<'_, SharedSim>) -> Result<LoadGameResponse, IpcError> {
    let (response, frame) = {
        let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
        let outcome = service.load_game(DEFAULT_SAVE_SLOT, DISPLAY_VERSION)?;
        (outcome.response, outcome.frame)
    };
    state.broadcast_frame(&frame);
    Ok(response)
}

/// 探测唯一手动槽位。错误作为状态返回，活跃城市保持不变。
#[tauri::command]
fn sim_get_save_slot_info(state: State<'_, SharedSim>) -> Result<SaveSlotInfo, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    Ok(service.save_slot_info(DEFAULT_SAVE_SLOT))
}

/// 列出三个手动槽位和全部自动存档。
#[tauri::command]
fn sim_list_save_slots(state: State<'_, SharedSim>) -> Result<SaveSlotList, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service::save_slot_list_to_protocol(service.list_save_slots()?)
}

/// 列出可用于新建城市的地图预设。
#[tauri::command]
fn sim_list_map_presets(state: State<'_, SharedSim>) -> Result<Vec<MapPresetInfo>, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    Ok(service.list_map_presets())
}

/// 按城市名和地图预设新建城市，并广播新城的全量状态帧。
#[tauri::command]
fn sim_new_city(
    request: NewCityRequest,
    state: State<'_, SharedSim>,
) -> Result<NewCityResponse, IpcError> {
    let (response, frame) = {
        let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
        let outcome = service.new_city(&request.city_name, &request.map_id, DISPLAY_VERSION)?;
        (outcome.response, outcome.frame)
    };
    state.broadcast_frame(&frame);
    Ok(response)
}

/// 保存到指定手动槽位。
#[tauri::command]
fn sim_save_slot(state: State<'_, SharedSim>, slot: String) -> Result<SaveGameResponse, IpcError> {
    let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.save_slot(&slot, DISPLAY_VERSION, unix_time_ms()?)
}

/// 加载指定槽位，失败时保留可选的自动存档回退候选。
#[tauri::command]
fn sim_load_slot(
    state: State<'_, SharedSim>,
    slot: String,
) -> Result<LoadGameResponse, SlotLoadError> {
    let (response, frame) = {
        let mut service = state.service.lock().map_err(|_| SlotLoadError {
            code: IpcErrorCode::SimThreadUnavailable,
            message: "模拟核心状态锁不可用".into(),
            fallback: None,
        })?;
        let outcome = service
            .load_slot(&slot, DISPLAY_VERSION)
            .map_err(service::slot_load_error_to_protocol)?;
        (outcome.response, outcome.frame)
    };
    state.broadcast_frame(&frame);
    Ok(response)
}

/// 删除指定手动槽位或自动存档。
#[tauri::command]
fn sim_delete_save_slot(
    state: State<'_, SharedSim>,
    slot: String,
) -> Result<DeleteSlotResponse, IpcError> {
    let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.delete_save_slot(&slot)
}

/// 查询当前城市是否有未保存进度。
#[tauri::command]
fn sim_has_unsaved_progress(state: State<'_, SharedSim>) -> Result<bool, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    Ok(service.has_unsaved_progress())
}

#[tauri::command]
fn sim_inspect_tile(index: i32, state: State<'_, SharedSim>) -> Result<TileInspection, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.inspect_tile(index)
}

#[tauri::command]
fn sim_inspect_building(
    index: i32,
    state: State<'_, SharedSim>,
) -> Result<Option<BuildingInspection>, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.inspect_building(index)
}

/// 直接返回 12 字节帧头和行主序图层，避免 JSON 数组。
#[tauri::command]
fn sim_get_overlay(layer: OverlayLayer, state: State<'_, SharedSim>) -> Result<Response, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.get_overlay(layer).map(Response::new)
}

/// 提交玩家指令，状态变更时向已订阅通道推送一帧。
/// 前端传 `{ command: SimCommand }`（`docs/ipc-v0.0.0.1.md` §2.1）。
#[tauri::command]
fn sim_dispatch(
    command: SimCommand,
    state: State<'_, SharedSim>,
) -> Result<CommandResult, IpcError> {
    let (result, maybe_frame) = {
        let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
        let outcome = service.dispatch(command)?;
        (outcome.result, outcome.frame)
    };

    if let Some(frame) = maybe_frame {
        state.broadcast_frame(&frame);
    }
    Ok(result)
}

#[tauri::command]
fn advisor_diagnose(
    query: AdvisorQueryKind,
    state: State<'_, SharedSim>,
) -> Result<AdvisorResponse, IpcError> {
    let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.advisor_diagnose(query)
}

#[tauri::command]
async fn advisor_free_question(
    request: sim_protocol::types::AdvisorFreeQuestionRequest,
    state: State<'_, SharedSim>,
    ai: State<'_, AiAdvisor>,
) -> Result<sim_protocol::types::AdvisorFreeQuestionResponse, IpcError> {
    ai.free_question(&state.service, request).await
}

#[tauri::command]
fn ai_get_config(ai: State<'_, AiAdvisor>) -> Result<sim_protocol::types::AiConfigView, IpcError> {
    ai.config_view()
}

#[tauri::command]
fn ai_set_config(
    ai: State<'_, AiAdvisor>,
    request: sim_protocol::types::AiConfigUpdateRequest,
) -> Result<sim_protocol::types::AiConfigView, IpcError> {
    ai.save_config(request)
}

#[tauri::command]
fn ai_clear_key(ai: State<'_, AiAdvisor>) -> Result<sim_protocol::types::AiConfigView, IpcError> {
    ai.clear_key()
}

#[tauri::command]
async fn ai_test_connection(
    ai: State<'_, AiAdvisor>,
) -> Result<sim_protocol::types::AiConnectionTestResult, IpcError> {
    ai.test_connection().await
}

#[tauri::command]
fn ai_usage_today(ai: State<'_, AiAdvisor>) -> Result<sim_protocol::types::AiUsageToday, IpcError> {
    ai.usage_today()
}

#[tauri::command]
fn ai_city_quota_status(
    state: State<'_, SharedSim>,
    ai: State<'_, AiAdvisor>,
) -> Result<sim_protocol::types::AiCityQuotaStatus, IpcError> {
    ai.city_quota_status(&state.service)
}

#[tauri::command]
fn proposal_status(state: State<'_, SharedSim>) -> Result<sim_protocol::ProposalStatus, IpcError> {
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    Ok(service.proposal_status())
}

#[tauri::command]
fn proposal_resolve(
    request: tauri::ipc::Request<'_>,
    state: State<'_, SharedSim>,
) -> Result<CommandResult, IpcError> {
    let tauri::ipc::InvokeBody::Json(body) = request.body() else {
        return Err(IpcError {
            code: IpcErrorCode::InvalidArgument,
            message: "表决需要 JSON 请求体".into(),
        });
    };
    let (proposal_id, option) = service::parse_proposal_vote(body, "proposalId")?;
    let outcome = {
        let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
        service.proposal_resolve(proposal_id, option)?
    };
    if let Some(frame) = outcome.frame {
        state.broadcast_frame(&frame);
    }
    Ok(outcome.result)
}

/// Tauri 默认忽略未声明的顶层参数。与 HTTP 一样拒绝夹带效果的请求。
fn require_draft_id_only(request: tauri::ipc::Request<'_>) -> Result<(), IpcError> {
    match request.body() {
        tauri::ipc::InvokeBody::Json(serde_json::Value::Object(fields))
            if fields.len() == 1 && fields.contains_key("draftId") =>
        {
            Ok(())
        }
        _ => Err(IpcError {
            code: IpcErrorCode::InvalidArgument,
            message: "草案请求只能提交 draftId".into(),
        }),
    }
}

#[tauri::command]
fn advisor_preview_draft(
    draft_id: u64,
    request: tauri::ipc::Request<'_>,
    state: State<'_, SharedSim>,
) -> Result<AdvisorDraftPreview, IpcError> {
    require_draft_id_only(request)?;
    let service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.advisor_preview_draft(draft_id)
}

#[tauri::command]
fn advisor_apply_draft(
    draft_id: u64,
    request: tauri::ipc::Request<'_>,
    state: State<'_, SharedSim>,
) -> Result<AdvisorDraftResult, IpcError> {
    require_draft_id_only(request)?;
    let outcome = {
        let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
        service.advisor_apply_draft(draft_id)?
    };
    if let Some(frame) = outcome.frame {
        state.broadcast_frame(&frame);
    }
    Ok(outcome.result)
}

#[tauri::command]
fn advisor_ignore_draft(
    draft_id: u64,
    request: tauri::ipc::Request<'_>,
    state: State<'_, SharedSim>,
) -> Result<AdvisorDraftResult, IpcError> {
    require_draft_id_only(request)?;
    let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
    service.advisor_ignore_draft(draft_id)
}

/// 切换倍速（0.0.0.1 保留入口并推帧，暂不推进游戏日期），同时向订阅者广播。
/// 前端传 `{ speed: SimSpeed }`（`docs/ipc-v0.0.0.1.md` §2.1）。
#[tauri::command]
fn sim_set_speed(speed: SimSpeed, state: State<'_, SharedSim>) -> Result<StateFrame, IpcError> {
    let frame = {
        let mut service = state.service.lock().map_err(|_| lock_err("模拟核心状态"))?;
        service.set_speed(speed)?
    };
    state.broadcast_frame(&frame);
    Ok(frame)
}

/// 注册增量状态帧推送通道，返回订阅 ID 供页面卸载时清理。
#[tauri::command]
fn sim_subscribe_state(
    on_frame: Channel<StateFrame>,
    state: State<'_, SharedSim>,
) -> Result<u64, IpcError> {
    let sub_id = state.next_sub_id.fetch_add(1, Ordering::Relaxed);
    let mut subs = state
        .subscribers
        .lock()
        .map_err(|_| lock_err("状态订阅表"))?;
    subs.insert(sub_id, on_frame);
    Ok(sub_id)
}

/// 取消增量状态帧订阅（订阅 ID 先过安全整数边界，D-T-02）。
/// 前端传 `{ subscriptionId: number }`（Tauri 2 自动将 camelCase 映射到 `subscription_id`）。
#[tauri::command]
fn sim_unsubscribe_state(
    subscription_id: u64,
    state: State<'_, SharedSim>,
) -> Result<(), IpcError> {
    service::validate_subscription_id(subscription_id)?;
    let mut subs = state
        .subscribers
        .lock()
        .map_err(|_| lock_err("状态订阅表"))?;
    subs.remove(&subscription_id);
    Ok(())
}

pub mod diagnostics;

#[tauri::command]
async fn diag_choose_export_path() -> Result<diagnostics::ExportChoice, IpcError> {
    tauri::async_runtime::spawn_blocking(diagnostics::choose_export_path)
        .await
        .unwrap_or(Err("系统保存对话框不可用"))
        .map_err(|message| IpcError {
            code: IpcErrorCode::InternalError,
            message: message.to_owned(),
        })
}

#[tauri::command]
fn diag_export(
    target_path: String,
    state: State<'_, SharedSim>,
    paths: State<'_, diag_export::ExportPaths>,
) -> Result<u64, IpcError> {
    // 快照命令返回时服务锁已释放。目录遍历、校验和归档均在锁外完成。
    let city = sim_get_full_snapshot(state)?.city_name;
    paths
        .export(std::path::Path::new(&target_path), &city)
        .map_err(|message| IpcError {
            code: IpcErrorCode::InternalError,
            message: if diagnostics::is_scan_category(message) {
                "诊断包扫描中止".to_owned()
            } else {
                message.to_owned()
            },
        })
}

/// 安装脱敏 panic hook，防止意外崩溃把敏感路径写进外部日志。
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        eprintln!("[gecheng-desktop] 捕获未预期 panic: {info}");
    }));
}

/// 壳层节拍循环：每 50 ms 轮询一次，`TickScheduler` 决定到期 Tick 数（暂停时恒为 0），
/// 到期就交引擎推进（日结、成长）并广播状态帧。倍速与节拍不写回放流（tech §5.3）。
fn spawn_tick_loop(managed: SharedSim, mut buzz: ai_buzz::BuzzScheduler) {
    std::thread::spawn(move || loop {
        if let Some(frame) = managed.pump() {
            managed.broadcast_frame(&frame);
        }
        buzz.dispatch(&managed, |state| &state.service);
        std::thread::sleep(std::time::Duration::from_millis(50));
    });
}

/// 在任意 Runtime 的 Builder 上挂好托管状态、节拍循环与 IPC 命令。
/// 正式启动与壳层 IPC 用例共用这一处，保证测的就是打包进去的注册方式。
pub fn build_app<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    let managed_sim: SharedSim =
        std::sync::Arc::new(ManagedSim::new().expect("初始化格城模拟内核失败"));
    let loop_sim = std::sync::Arc::clone(&managed_sim);

    builder
        .manage(managed_sim)
        .setup(move |app| {
            let ai_dir = app
                .path()
                .app_data_dir()
                .ok()
                .filter(|dir| std::fs::create_dir_all(dir).is_ok())
                .unwrap_or_else(|| {
                    std::env::temp_dir().join(format!("gecheng-ai-{}", std::process::id()))
                });
            let advisor = AiAdvisor::new(ai_dir.clone());
            let recorder = advisor.playtest_recorder(ai_dir.clone());
            let buzz = advisor.buzz_scheduler();
            app.manage(advisor);
            let preferred = app
                .path()
                .app_data_dir()
                .ok()
                .map(|path| path.join("saves"));
            let root = preferred
                .filter(|path| std::fs::create_dir_all(path).is_ok())
                .unwrap_or_else(|| {
                    let fallback = std::env::temp_dir().join(format!(
                        "gecheng-desktop-saves-{}-{}",
                        std::process::id(),
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|duration| duration.as_nanos())
                            .unwrap_or_default()
                    ));
                    let _ = std::fs::create_dir_all(&fallback);
                    fallback
                });
            app.manage(diag_export::ExportPaths {
                data: ai_dir,
                saves: root.clone(),
                logs: app.path().app_log_dir().ok(),
            });
            let repository = LocalSaveRepository::new(root);
            let managed = app.state::<SharedSim>();
            if let Ok(mut service) = managed.service.lock() {
                service.set_save_repository(Box::new(repository));
                service.set_playtest_recorder(recorder);
            } else {
                eprintln!("[gecheng] 模拟核心状态锁不可用，无法配置存档目录");
            }
            spawn_tick_loop(loop_sim, buzz);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            sim_get_full_snapshot,
            sim_get_snapshot,
            diag_choose_export_path,
            diag_export,
            sim_save_game,
            sim_load_game,
            sim_get_save_slot_info,
            sim_list_save_slots,
            sim_list_map_presets,
            sim_new_city,
            sim_save_slot,
            sim_load_slot,
            sim_delete_save_slot,
            sim_has_unsaved_progress,
            sim_inspect_tile,
            sim_inspect_building,
            sim_get_overlay,
            sim_dispatch,
            proposal_status,
            proposal_resolve,
            advisor_diagnose,
            advisor_free_question,
            ai_get_config,
            ai_set_config,
            ai_clear_key,
            ai_test_connection,
            ai_usage_today,
            ai_city_quota_status,
            advisor_preview_draft,
            advisor_apply_draft,
            advisor_ignore_draft,
            sim_set_speed,
            sim_subscribe_state,
            sim_unsubscribe_state,
        ])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    install_panic_hook();

    build_app(tauri::Builder::default())
        .run(tauri::generate_context!())
        .expect("启动格城桌面应用失败");
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use tauri::webview::InvokeRequest;
    use tauri::{Manager, WebviewWindowBuilder};

    fn paused_finance_app() -> (
        tauri::App<tauri::test::MockRuntime>,
        tauri::WebviewWindow<tauri::test::MockRuntime>,
        std::sync::mpsc::Receiver<Value>,
    ) {
        let app = build_app(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let state = app.state::<SharedSim>();
        {
            let mut service = state.service.lock().unwrap();
            let mut city = service.engine().state().clone();
            city.treasury_cents = -1_500_000;
            let payload = sim_core::save::encode_state_payload(&city).unwrap();
            service.load_payload(&payload).unwrap();
            service
                .advance_ticks(3 * sim_core::clock::TICKS_PER_MONTH)
                .unwrap();
        }
        let (tx, frames) = std::sync::mpsc::channel();
        let channel = Channel::new(move |body| {
            tx.send(body.deserialize::<Value>().unwrap()).unwrap();
            Ok(())
        });
        sim_subscribe_state(channel, state).unwrap();
        (app, webview, frames)
    }

    fn invoke_json(
        webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
        cmd: &str,
        body: Value,
    ) -> Result<Value, Value> {
        get_ipc_response(
            webview,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .map(|response| response.deserialize::<Value>().unwrap())
    }

    #[test]
    fn advisor_ipc_uses_draft_id_and_broadcasts_only_once() {
        let (_app, webview, frames) = paused_finance_app();
        let invoke = |cmd, body| invoke_json(&webview, cmd, body).unwrap();
        let ask = || {
            let response = invoke("advisor_diagnose", json!({"query":"optimize_finances"}));
            json!({"draftId":response["drafts"][0]["draft_id"]})
        };
        let first = ask();
        let second = ask();
        assert_eq!(invoke("advisor_ignore_draft", first)["type"], "Ignored");
        assert_eq!(
            invoke("advisor_preview_draft", second.clone())["status"],
            "pending"
        );
        let forged = json!({"command":{
            "type":"ApplyAdvisorDraft", "draft_id":second["draftId"],
            "actions":{"budget":{"power":0}}
        }});
        assert_eq!(
            invoke_json(&webview, "sim_dispatch", forged).unwrap_err()["code"],
            "invalid_argument"
        );
        let extra = json!({"draftId":second["draftId"], "actions":{"budget":{"power":0}}});
        assert_eq!(
            invoke_json(&webview, "advisor_apply_draft", extra).unwrap_err()["code"],
            "invalid_argument"
        );
        assert!(frames.try_recv().is_err());
        let applied = invoke("advisor_apply_draft", second.clone());
        assert_eq!(applied["type"], "Applied");
        let frame = frames.try_recv().unwrap();
        assert_eq!(frame["state_seq"], applied["command"]["state_seq"]);
        assert_eq!(frame["hud"]["tax_r"], 11);
        assert_eq!(frame["hud"]["budget_power"], 70);
        assert_eq!(invoke("advisor_apply_draft", second)["type"], "Rejected");
        assert!(frames.try_recv().is_err());
    }

    #[test]
    fn paused_finance_ipc_broadcasts_only_accepted_changes() {
        let (_app, webview, frames) = paused_finance_app();
        let invoke = |cmd, body| invoke_json(&webview, cmd, body).unwrap();
        for command in [
            json!({"type": "SetTaxRates", "r": 12, "c": null, "i": 6}),
            json!({"type": "SetBudget", "power": 60, "water": null}),
            json!({"type": "AcceptEmergencyAid"}),
        ] {
            let result = invoke("sim_dispatch", json!({"command": command}));
            assert_eq!(result["ok"], true);
            let frame = frames.try_recv().unwrap();
            assert_eq!(frame["state_seq"], result["state_seq"]);
            assert_eq!(frame["dirty_tiles"], json!([]));
            assert_eq!(frame["hud"]["speed"], "paused");
            assert_eq!(frame["hud"], invoke("sim_get_snapshot", json!({}))["hud"]);
        }
        let rejected = invoke(
            "sim_dispatch",
            json!({"command": {"type": "AcceptEmergencyAid"}}),
        );
        assert_eq!(rejected["error"]["type"], "InvalidArgument");
        assert_eq!(frames.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        let snapshot = invoke("sim_get_full_snapshot", json!({}));
        assert_eq!(snapshot["hud"]["treasury_cents"], 500_000);
        assert_eq!(snapshot["hud"]["emergency_aid_claimed"], true);
        assert_eq!(
            snapshot["hud"],
            invoke("sim_get_snapshot", json!({}))["hud"]
        );
    }
}
