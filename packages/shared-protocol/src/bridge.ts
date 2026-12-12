import type {
  CommandResult,
  FullSnapshot,
  SimCommand,
  SimSpeed,
  StateFrame,
} from "./generated";
import { MAX_SAFE_INT, MIN_SAFE_INT } from "./generated";

/**
 * 状态帧取消订阅函数
 */
export type Unsubscribe = () => void;

/**
 * 模拟桥接同构接口（tech-architecture §2.3，D-T-01）
 * TauriBridge 与 MockSimBridge 均实现本接口；前端业务层严禁直接导入 @tauri-apps/api。
 */
export interface SimBridge {
  getFullSnapshot(): Promise<FullSnapshot>;
  dispatch(command: SimCommand): Promise<CommandResult>;
  setSpeed(speed: SimSpeed): Promise<StateFrame>;
  subscribeState(onFrame: (frame: StateFrame) => void): Promise<Unsubscribe>;
}

/**
 * AI 顾问桥接占位接口（0.0.0.1 仅预留接口定义，0.0.5.0+ 实现）
 */
export interface AiBridge {
  readonly enabled: boolean;
}

/**
 * 渲染帧率统计（供 window.__SIMCITY_DEBUG__.getFpsStats 暴露）
 */
export interface FpsStats {
  currentFps: number;
  avgFps: number;
  frameCount: number;
  lastFrameMs: number;
}

/**
 * IPC 调用统计（供 window.__SIMCITY_DEBUG__.getIpcStats 暴露）
 */
export interface IpcStats {
  mode: "tauri" | "mock";
  invokeCount: number;
  dispatchCount: number;
  fullSnapshotCount: number;
  stateFrameCount: number;
  resyncCount: number;
  lastStateSeq: number;
  lastCityEpoch: number;
}

/**
 * 测试与调试统一观测接口（挂载于 window.__SIMCITY_DEBUG__）
 */
export interface SimcityDebugApi {
  getFpsStats(): FpsStats;
  getIpcStats(): IpcStats;
  /** 返回当前生效的测试注入器（仅在 ?e2e=1 的 Mock 模式下存在） */
  mock?: MockSimBridgeController;
}

/**
 * MockSimBridge 测试注入控制器（供 Playwright / Vitest 按需注入预置返回或场景状态）
 */
export interface MockSimBridgeController {
  /** 覆写后续一次或多次 dispatch 的返回结果（传入 null 清除覆写） */
  setNextCommandResult(
    override:
      | CommandResult
      | ((command: SimCommand, current: FullSnapshot) => CommandResult)
      | null,
  ): void;
  /** 手动推送一帧状态（用于验证 state_seq 跳号全量兜底或断流恢复） */
  emitStateFrame(frame: StateFrame): void;
  /** 重置 Mock 城市状态并可选指定初始国库（单位：分） */
  reset(options?: { treasuryCents?: number; cityEpoch?: number }): void;
}

/**
 * 前端跨 IPC 安全整数复核（D-T-02）
 */
export function assertSafeInteger(value: number, fieldName: string): number {
  if (!Number.isSafeInteger(value) || value < MIN_SAFE_INT || value > MAX_SAFE_INT) {
    throw new RangeError(`字段 ${fieldName} 的值 ${String(value)} 超出安全整数范围`);
  }
  return value;
}

/**
 * 复核 FullSnapshot 内所有 64 位整数字段
 */
export function validateFullSnapshotSafeIntegers(snapshot: FullSnapshot): FullSnapshot {
  assertSafeInteger(snapshot.state_seq, "FullSnapshot.state_seq");
  assertSafeInteger(snapshot.hud.tick, "HudSnapshot.tick");
  assertSafeInteger(snapshot.hud.treasury_cents, "HudSnapshot.treasury_cents");
  assertSafeInteger(snapshot.hud.last_month_net_cents, "HudSnapshot.last_month_net_cents");
  for (const tile of snapshot.tiles) {
    if (tile.building_id !== null) {
      assertSafeInteger(tile.building_id, `TileSnapshot[${tile.index}].building_id`);
    }
  }
  return snapshot;
}

/**
 * 复核 StateFrame 内所有 64 位整数字段
 */
export function validateStateFrameSafeIntegers(frame: StateFrame): StateFrame {
  assertSafeInteger(frame.state_seq, "StateFrame.state_seq");
  assertSafeInteger(frame.hud.tick, "HudSnapshot.tick");
  assertSafeInteger(frame.hud.treasury_cents, "HudSnapshot.treasury_cents");
  assertSafeInteger(frame.hud.last_month_net_cents, "HudSnapshot.last_month_net_cents");
  for (const tile of frame.dirty_tiles) {
    if (tile.building_id !== null) {
      assertSafeInteger(tile.building_id, `TileSnapshot[${tile.index}].building_id`);
    }
  }
  return frame;
}

/**
 * 复核 CommandResult 内所有 64 位整数字段
 */
export function validateCommandResultSafeIntegers(result: CommandResult): CommandResult {
  assertSafeInteger(result.command_id, "CommandResult.command_id");
  assertSafeInteger(result.state_seq, "CommandResult.state_seq");
  assertSafeInteger(result.total_cost_cents, "CommandResult.total_cost_cents");
  if (result.error && result.error.type === "InsufficientFunds") {
    assertSafeInteger(result.error.needed_cents, "CommandErrorCode.needed_cents");
    assertSafeInteger(result.error.available_cents, "CommandErrorCode.available_cents");
  }
  return result;
}
