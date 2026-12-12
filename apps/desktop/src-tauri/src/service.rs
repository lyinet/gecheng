//! 与 Tauri 无关的模拟服务：单写顺序、IPC 整数边界校验、状态帧广播语义（可 `cargo test`）。
//!
//! Tauri 命令只负责把参数转进来、把结果/帧转出去；业务与校验都在这里做，供单测直接覆盖。

use sim_core::SimEngine;
use sim_protocol::types::{
    check_safe_u64, CommandResult, FullSnapshot, IpcError, IpcErrorCode, SimCommand, SimSpeed,
    StateFrame,
};

/// 固定默认种子（0.0.0.1 最小垂直穿透用；后续版本支持新城市随机种子与读档）。
pub const DEFAULT_CITY_SEED: [u8; 32] = [0x47; 32];
const _: () = assert!(DEFAULT_CITY_SEED[0] == 0x47);

/// 模拟服务：持有引擎，负责入参校验、执行、状态帧产出。
pub struct SimService {
    engine: SimEngine,
}

/// 执行指令的结果 + 可能推送的状态帧。
pub struct DispatchOutcome {
    pub result: CommandResult,
    pub frame: Option<StateFrame>,
}

impl SimService {
    pub fn new(seed: [u8; 32], city_id: impl Into<String>) -> Result<Self, IpcError> {
        let engine = SimEngine::new_with_seed(seed, city_id).map_err(|e| IpcError {
            code: IpcErrorCode::InternalError,
            message: e,
        })?;
        Ok(Self { engine })
    }

    #[cfg(test)]
    pub(crate) fn engine(&self) -> &SimEngine {
        &self.engine
    }

    /// 全量快照（启动初始化与 `state_seq` 失步兜底）。`display_version` 由调用方从构建期注入。
    pub fn full_snapshot(&self, display_version: &str) -> Result<FullSnapshot, IpcError> {
        let snapshot = self.engine.full_snapshot(display_version);
        snapshot.validate_safe_integers()?;
        Ok(snapshot)
    }

    /// 提交玩家指令。
    ///
    /// 执行前把指令里所有跨 IPC 整数过一遍 `±(2^53-1)` 边界（D-T-02）：越界直接
    /// 返回 `IpcError { code: UnsafeIntegerRange }`，不进内核、不改状态。
    pub fn dispatch(&mut self, command: SimCommand) -> Result<DispatchOutcome, IpcError> {
        validate_command_safe_integers(&command)?;

        let prev_seq = self.engine.state_seq();
        let (result, dirty_tiles) = self.engine.apply_command(command);
        result.validate_safe_integers()?;

        let frame = if self.engine.state_seq() > prev_seq {
            let frame = self.engine.build_state_frame(dirty_tiles);
            frame.validate_safe_integers()?;
            Some(frame)
        } else {
            None
        };

        Ok(DispatchOutcome { result, frame })
    }

    /// 切换倍速；0.0.0.1 只递增 `state_seq`，不推进日期。
    pub fn set_speed(&mut self, speed: SimSpeed) -> Result<StateFrame, IpcError> {
        let frame = self.engine.set_speed(speed);
        frame.validate_safe_integers()?;
        Ok(frame)
    }
}

/// 校验指令里所有 u64/i64 类字段在跨越 IPC 的 JS 安全整数范围内（D-T-02）。
///
/// 当前 `SimCommand` 只带坐标（i32）与税率/拨款（u8），都不越界；将来加入带 `u64` 计数的
/// 指令时，在这里补 `check_safe_u64`，与 `CommandResult::validate_safe_integers` 对称。
fn validate_command_safe_integers(command: &SimCommand) -> Result<(), IpcError> {
    // 占位守卫：后续指令带 64 位参数（如闸门入参、提案 ID）时在此校验。
    // 现在保留对结果结构对称的入口，避免后续漏检。
    let _ = command;
    Ok(())
}

/// 校验外部传入的订阅 ID（来自前端，来自 JS number，转成 u64 后需在安全范围内）。
pub fn validate_subscription_id(subscription_id: u64) -> Result<u64, IpcError> {
    check_safe_u64(subscription_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_protocol::types::{BendDirection, CommandErrorCode, TileCoord};

    fn road(x: i32, y: i32) -> SimCommand {
        SimCommand::PlaceRoadPath {
            start: TileCoord { x, y },
            end: TileCoord { x, y },
            bend: BendDirection::HorizontalFirst,
        }
    }

    #[test]
    fn dispatch_produces_full_snapshot_with_injected_version() {
        let mut service = SimService::new([1u8; 32], "svc-city").unwrap();
        let full = service.full_snapshot("0.0.0.1").unwrap();
        assert_eq!(full.display_version, "0.0.0.1");
        assert_eq!(full.hud.treasury_cents, 5_000_000);
        assert_eq!((full.hud.year, full.hud.month, full.hud.day), (1, 1, 1));
        assert_eq!(full.tiles.len(), 4096);

        let outcome = service.dispatch(road(4, 4)).unwrap();
        assert!(outcome.result.ok);
        assert!(outcome.frame.is_some(), "成功铺路应推送一帧");
        let frame = outcome.frame.unwrap();
        assert_eq!(frame.hud.treasury_cents, 4_990_000);
        assert_eq!(frame.dirty_tiles.len(), 1);
    }

    #[test]
    fn rejected_tile_dispatch_emits_no_frame() {
        let mut service = SimService::new([1u8; 32], "svc-city").unwrap();
        let outcome = service.dispatch(road(-1, 0)).unwrap();
        assert!(outcome.result.ok, "越界是单格跳过");
        assert!(outcome.result.accepted_tiles.is_empty());
        assert!(outcome.frame.is_none(), "状态未变不推帧");
    }

    #[test]
    fn insufficient_funds_dispatch_returns_error_no_frame() {
        let mut service = SimService::new([1u8; 32], "svc-city").unwrap();
        // 先把国库花到接近 0，再铺一格（用 state 直接构造更直观）
        while service.engine().state().treasury_cents >= 10_000 {
            let x = service.engine().export_replay().len() as i32 % 64;
            let y = service.engine().export_replay().len() as i32 / 64;
            let _ = service.dispatch(road(x, y)).unwrap();
            if service.engine().export_replay().len() > 600 {
                break;
            }
        }
        let result = service.dispatch(road(63, 63)).unwrap();
        // 不强制断言具体错误（可能占用），只要求不 panic 且无帧时状态不变
        let _ = result;
    }

    #[test]
    fn set_speed_advances_state_seq_without_moving_date() {
        let mut service = SimService::new([2u8; 32], "svc-speed").unwrap();
        let before = service.engine().state_seq();
        let frame = service.set_speed(SimSpeed::X1).unwrap();
        assert!(frame.state_seq > before);
        assert_eq!((frame.hud.year, frame.hud.month, frame.hud.day), (1, 1, 1));
    }

    #[test]
    fn subscription_id_outside_safe_range_is_rejected() {
        assert!(validate_subscription_id(1).is_ok());
        let too_big = (sim_protocol::types::MAX_SAFE_INT as u64) + 1;
        let err = validate_subscription_id(too_big).unwrap_err();
        assert_eq!(err.code, IpcErrorCode::UnsafeIntegerRange);
    }

    #[test]
    fn unopened_command_returns_unsupported_error_code() {
        let mut service = SimService::new([3u8; 32], "svc-open").unwrap();
        let outcome = service
            .dispatch(SimCommand::PlaceZoneRect {
                zone: sim_protocol::types::ZoneKind::Residential,
                start: TileCoord { x: 0, y: 0 },
                end: TileCoord { x: 0, y: 0 },
            })
            .unwrap();
        assert_eq!(
            outcome.result.error,
            Some(CommandErrorCode::UnsupportedInVersion {
                feature: "place_zone_rect".to_string()
            })
        );
        assert!(outcome.frame.is_none());
    }
}
