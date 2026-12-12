#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use sim_core::SimEngine;
use sim_protocol::types::{
    CommandResult, FullSnapshot, IpcError, IpcErrorCode, SimCommand, SimSpeed, StateFrame,
};
use tauri::ipc::Channel;
use tauri::State;

/// 构建期由 build.rs 从根 VERSION 注入的四段展示版本号（不入内核状态与哈希）
pub const DISPLAY_VERSION: &str = env!("SIMCITY_DISPLAY_VERSION");

/// 固定默认种子（0.0.0.1 最小垂直穿透用；后续版本支持新城市随机种子与读档）
const DEFAULT_CITY_SEED: [u8; 32] = [0x47; 32];

/// Tauri 托管的模拟状态与订阅通道表
pub struct ManagedSim {
    engine: Mutex<SimEngine>,
    subscribers: Mutex<BTreeMap<u64, Channel<StateFrame>>>,
    next_sub_id: AtomicU64,
}

impl ManagedSim {
    fn new() -> Result<Self, String> {
        let engine = SimEngine::new_with_seed(DEFAULT_CITY_SEED, "city-0001")?;
        Ok(Self {
            engine: Mutex::new(engine),
            subscribers: Mutex::new(BTreeMap::new()),
            next_sub_id: AtomicU64::new(1),
        })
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

/// 获取当前城市的全量快照（启动初始化与 state_seq 失步兜底调用）
#[tauri::command]
fn sim_get_full_snapshot(state: State<'_, ManagedSim>) -> Result<FullSnapshot, IpcError> {
    let engine = state.engine.lock().map_err(|_| IpcError {
        code: IpcErrorCode::SimThreadUnavailable,
        message: "模拟核心状态锁不可用".to_string(),
    })?;
    let snapshot = engine.full_snapshot(DISPLAY_VERSION);
    snapshot.validate_safe_integers()?;
    Ok(snapshot)
}

/// 分发玩家操作指令，执行后同步向已订阅的前端通道推送 StateFrame
#[tauri::command]
fn sim_dispatch(
    command: SimCommand,
    state: State<'_, ManagedSim>,
) -> Result<CommandResult, IpcError> {
    let (result, maybe_frame) = {
        let mut engine = state.engine.lock().map_err(|_| IpcError {
            code: IpcErrorCode::SimThreadUnavailable,
            message: "模拟核心状态锁不可用".to_string(),
        })?;
        let prev_seq = engine.state().state_seq;
        let (result, dirty_tiles) = engine.apply_command(command);
        let frame = if engine.state().state_seq > prev_seq {
            let f = engine.build_state_frame(dirty_tiles);
            f.validate_safe_integers()?;
            Some(f)
        } else {
            None
        };
        result.validate_safe_integers()?;
        (result, frame)
    };

    if let Some(frame) = maybe_frame {
        state.broadcast_frame(&frame);
    }
    Ok(result)
}

/// 切换模拟倍速（0.0.0.1 保留接口并推送 StateFrame，暂不推进游戏日期）
#[tauri::command]
fn sim_set_speed(speed: SimSpeed, state: State<'_, ManagedSim>) -> Result<StateFrame, IpcError> {
    let frame = {
        let mut engine = state.engine.lock().map_err(|_| IpcError {
            code: IpcErrorCode::SimThreadUnavailable,
            message: "模拟核心状态锁不可用".to_string(),
        })?;
        let frame = engine.set_speed(speed);
        frame.validate_safe_integers()?;
        frame
    };

    state.broadcast_frame(&frame);
    Ok(frame)
}

/// 注册增量状态帧推送通道，返回订阅 ID 供页面卸载时清理
#[tauri::command]
fn sim_subscribe_state(
    on_frame: Channel<StateFrame>,
    state: State<'_, ManagedSim>,
) -> Result<u64, IpcError> {
    let sub_id = state.next_sub_id.fetch_add(1, Ordering::Relaxed);
    let mut subs = state.subscribers.lock().map_err(|_| IpcError {
        code: IpcErrorCode::SimThreadUnavailable,
        message: "状态订阅表不可用".to_string(),
    })?;
    subs.insert(sub_id, on_frame);
    Ok(sub_id)
}

/// 取消增量状态帧订阅
#[tauri::command]
fn sim_unsubscribe_state(
    subscription_id: u64,
    state: State<'_, ManagedSim>,
) -> Result<(), IpcError> {
    let mut subs = state.subscribers.lock().map_err(|_| IpcError {
        code: IpcErrorCode::SimThreadUnavailable,
        message: "状态订阅表不可用".to_string(),
    })?;
    subs.remove(&subscription_id);
    Ok(())
}

/// 安装脱敏 panic hook，防止意外崩溃将敏感路径暴露到外部日志
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        eprintln!("[gecheng-desktop] 捕获未预期 panic: {info}");
    }));
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    install_panic_hook();

    let managed_sim = ManagedSim::new().expect("初始化格城模拟内核失败");

    tauri::Builder::default()
        .manage(managed_sim)
        .invoke_handler(tauri::generate_handler![
            sim_get_full_snapshot,
            sim_dispatch,
            sim_set_speed,
            sim_subscribe_state,
            sim_unsubscribe_state,
        ])
        .run(tauri::generate_context!())
        .expect("启动格城桌面应用失败");
}
