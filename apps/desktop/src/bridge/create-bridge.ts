import {
  MockSimBridge,
  type IpcStats,
  type MockSimBridgeController,
  type MockSimBridgeOptions,
  type SimBridge,
  type StateFrame,
  type Unsubscribe,
  validateCommandResultSafeIntegers,
  validateFullSnapshotSafeIntegers,
  validateStateFrameSafeIntegers,
} from "@gecheng/shared-protocol";
import { TauriSimBridge } from "./tauri-bridge";

export interface BridgeBundle {
  bridge: SimBridge;
  getIpcStats: () => IpcStats;
  recordResync: () => void;
  mockController?: MockSimBridgeController;
}

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function parseMockOptionsFromUrl(): MockSimBridgeOptions {
  const params = new URLSearchParams(window.location.search);
  const scenarioRaw = params.get("scenario");
  const scenario =
    scenarioRaw === "low_funds" || scenarioRaw === "empty_funds" ? scenarioRaw : "default";
  const treasuryRaw = params.get("treasury_cents");
  const parsedTreasury =
    treasuryRaw !== null && /^-?\d+$/.test(treasuryRaw) ? Number(treasuryRaw) : undefined;

  return {
    scenario,
    initialTreasuryCents: parsedTreasury,
    displayVersion: __SIMCITY_DISPLAY_VERSION__,
  };
}

/**
 * 按运行环境选择真实 TauriSimBridge 或 MockSimBridge（?e2e=1 或非 Tauri 浏览器预览默认切 Mock）
 */
export function createSimBridge(): BridgeBundle {
  const params = new URLSearchParams(window.location.search);
  const forceE2e = params.get("e2e") === "1";

  if (!forceE2e && isTauriRuntime()) {
    const tauriBridge = new TauriSimBridge();
    return {
      bridge: tauriBridge,
      getIpcStats: () => tauriBridge.getStats(),
      recordResync: () => tauriBridge.recordResync(),
    };
  }

  const mock = new MockSimBridge(parseMockOptionsFromUrl());
  const stats: IpcStats = {
    mode: "mock",
    invokeCount: 0,
    dispatchCount: 0,
    fullSnapshotCount: 0,
    stateFrameCount: 0,
    resyncCount: 0,
    lastStateSeq: 0,
    lastCityEpoch: 0,
  };

  const trackedBridge: SimBridge = {
    async getFullSnapshot() {
      stats.invokeCount += 1;
      stats.fullSnapshotCount += 1;
      const snapshot = validateFullSnapshotSafeIntegers(await mock.getFullSnapshot());
      stats.lastCityEpoch = snapshot.city_epoch;
      stats.lastStateSeq = snapshot.state_seq;
      return snapshot;
    },
    async dispatch(command) {
      stats.invokeCount += 1;
      stats.dispatchCount += 1;
      return validateCommandResultSafeIntegers(await mock.dispatch(command));
    },
    async setSpeed(speed) {
      stats.invokeCount += 1;
      const frame = validateStateFrameSafeIntegers(await mock.setSpeed(speed));
      stats.lastCityEpoch = frame.city_epoch;
      stats.lastStateSeq = frame.state_seq;
      return frame;
    },
    async subscribeState(onFrame: (frame: StateFrame) => void): Promise<Unsubscribe> {
      stats.invokeCount += 1;
      return mock.subscribeState((frame) => {
        validateStateFrameSafeIntegers(frame);
        stats.stateFrameCount += 1;
        stats.lastCityEpoch = frame.city_epoch;
        stats.lastStateSeq = frame.state_seq;
        onFrame(frame);
      });
    },
  };

  return {
    bridge: trackedBridge,
    getIpcStats: () => ({ ...stats }),
    recordResync: () => {
      stats.resyncCount += 1;
    },
    mockController: mock.controller,
  };
}
