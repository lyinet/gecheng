import {
  MockSimBridge,
  assertOverlayLayer,
  assertTileIndex,
  type IpcStats,
  type DeleteSlotResponse,
  type LoadGameResponse,
  type MapPresetInfo,
  type NewCityRequest,
  type NewCityResponse,
  type MockSimBridgeController,
  type MockSimBridgeOptions,
  type OverlayLayer,
  type SimBridge,
  type StateFrame,
  type SaveGameResponse,
  type SaveSlotList,
  type SaveSlotInfo,
  type Unsubscribe,
  validateCommandResultSafeIntegers,
  validateFullSnapshotSafeIntegers,
  validateLoadGameResponseSafeIntegers,
  validateSaveGameResponseSafeIntegers,
  validateSaveSlotInfoSafeIntegers,
  validateSaveSlotListSafeIntegers,
  validateStateFrameSafeIntegers,
} from "@gecheng/shared-protocol";
import { validateAiConfigView, validateAiConnectionTest, validateFreeQuestion } from "./ai-validation";
import { HttpSimBridge } from "./http-bridge";
import { TauriSimBridge } from "./tauri-bridge";

const overlayCounters = {
  power: "powerOverlayCount",
  water: "waterOverlayCount",
  pollution: "pollutionOverlayCount",
  land_value: "landValueOverlayCount",
} as const satisfies Record<OverlayLayer, keyof IpcStats>;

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
    scenarioRaw === "low_funds" ||
    scenarioRaw === "empty_funds" ||
    (params.get("e2e") === "1" && (scenarioRaw === "advisor_highlights" || scenarioRaw === "pending_proposal"))
      ? scenarioRaw
      : "default";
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
 * 按运行环境选择桥接：Tauri 运行时走真实 TauriSimBridge；
 * 浏览器带 `?backend=http` 走 HttpSimBridge 调本机真内核服务（sim_http）；
 * 其余（`?e2e=1` 或普通浏览器预览）走 MockSimBridge。`?e2e=1` 优先，保证既有浏览器用例不变。
 */
export function createSimBridge(): BridgeBundle {
  const params = new URLSearchParams(window.location.search);
  const forceE2e = params.get("e2e") === "1";

  if (!forceE2e && params.get("backend") === "http" && !isTauriRuntime()) {
    const httpBridge = new HttpSimBridge();
    return {
      bridge: httpBridge,
      getIpcStats: () => httpBridge.getStats(),
      recordResync: () => httpBridge.recordResync(),
    };
  }

  if (!forceE2e && isTauriRuntime()) {
    const tauriBridge = new TauriSimBridge();
    return {
      bridge: tauriBridge,
      getIpcStats: () => tauriBridge.getStats(),
      recordResync: () => tauriBridge.recordResync(),
    };
  }

  const mock = new MockSimBridge(parseMockOptionsFromUrl());
  const stats = {
    mode: "mock",
    powerOverlayCount: 0,
    waterOverlayCount: 0,
    pollutionOverlayCount: 0,
    landValueOverlayCount: 0,
    invokeCount: 0,
    dispatchCount: 0,
    fullSnapshotCount: 0,
    stateFrameCount: 0,
    resyncCount: 0,
    lastStateSeq: 0,
    lastCityEpoch: 0,
  } satisfies IpcStats;

  const trackedBridge: SimBridge = {
    async getFullSnapshot() {
      stats.invokeCount += 1;
      stats.fullSnapshotCount += 1;
      const snapshot = validateFullSnapshotSafeIntegers(await mock.getFullSnapshot());
      stats.lastCityEpoch = snapshot.city_epoch;
      stats.lastStateSeq = snapshot.state_seq;
      return snapshot;
    },
    async inspectTile(index) {
      assertTileIndex(index);
      stats.invokeCount += 1;
      return mock.inspectTile(index);
    },
    async inspectBuilding(index) {
      assertTileIndex(index);
      stats.invokeCount += 1;
      return mock.inspectBuilding(index);
    },
    async getOverlay(layer) {
      assertOverlayLayer(layer);
      stats.invokeCount += 1;
      stats[overlayCounters[layer]] += 1;
      return mock.getOverlay(layer);
    },
    async dispatch(command) {
      stats.invokeCount += 1;
      stats.dispatchCount += 1;
      return validateCommandResultSafeIntegers(await mock.dispatch(command));
    },
    async proposalStatus() {
      stats.invokeCount += 1;
      return mock.proposalStatus();
    },
    async proposalResolve(...args: [number, "a" | "b"]) {
      stats.invokeCount += 1;
      return validateCommandResultSafeIntegers(await mock.proposalResolve(...args));
    },
    async advisorDiagnose(query) {
      stats.invokeCount += 1;
      return mock.advisorDiagnose(query);
    },
    async advisorFreeQuestion(request) {
      stats.invokeCount += 1;
      return validateFreeQuestion(await mock.advisorFreeQuestion(request));
    },
    async diagExport() {
      stats.invokeCount += 1;
      return mock.diagExport();
    },
    async aiGetConfig() {
      stats.invokeCount += 1;
      return validateAiConfigView(await mock.aiGetConfig());
    },
    async aiSetConfig(request) {
      stats.invokeCount += 1;
      return validateAiConfigView(await mock.aiSetConfig(request));
    },
    async aiClearKey() {
      stats.invokeCount += 1;
      return validateAiConfigView(await mock.aiClearKey());
    },
    async aiTestConnection() {
      stats.invokeCount += 1;
      return validateAiConnectionTest(await mock.aiTestConnection());
    },
    async aiUsageToday() {
      stats.invokeCount += 1;
      return mock.aiUsageToday();
    },
    async aiCityQuotaStatus() {
      stats.invokeCount += 1;
      return mock.aiCityQuotaStatus();
    },
    async advisorPreviewDraft(draftId) {
      stats.invokeCount += 1;
      return mock.advisorPreviewDraft(draftId);
    },
    async advisorApplyDraft(draftId) {
      stats.invokeCount += 1;
      return mock.advisorApplyDraft(draftId);
    },
    async advisorIgnoreDraft(draftId) {
      stats.invokeCount += 1;
      return mock.advisorIgnoreDraft(draftId);
    },
    async setSpeed(speed) {
      stats.invokeCount += 1;
      const frame = validateStateFrameSafeIntegers(await mock.setSpeed(speed));
      stats.lastCityEpoch = frame.city_epoch;
      stats.lastStateSeq = frame.state_seq;
      return frame;
    },
    async saveGame(): Promise<SaveGameResponse> {
      stats.invokeCount += 1;
      const response = validateSaveGameResponseSafeIntegers(await mock.saveGame());
      stats.lastCityEpoch = response.city_epoch;
      stats.lastStateSeq = response.state_seq;
      return response;
    },
    async loadGame(): Promise<LoadGameResponse> {
      stats.invokeCount += 1;
      const response = validateLoadGameResponseSafeIntegers(await mock.loadGame());
      stats.lastCityEpoch = response.snapshot.city_epoch;
      stats.lastStateSeq = response.snapshot.state_seq;
      return response;
    },
    async listMapPresets(): Promise<MapPresetInfo[]> {
      stats.invokeCount += 1;
      return mock.listMapPresets();
    },
    async newCity(request: NewCityRequest): Promise<NewCityResponse> {
      stats.invokeCount += 1;
      const response = await mock.newCity(request);
      validateFullSnapshotSafeIntegers(response.snapshot);
      stats.lastCityEpoch = response.snapshot.city_epoch;
      stats.lastStateSeq = response.snapshot.state_seq;
      return response;
    },
    async getSaveSlotInfo(): Promise<SaveSlotInfo> {
      stats.invokeCount += 1;
      return validateSaveSlotInfoSafeIntegers(await mock.getSaveSlotInfo());
    },
    async listSaveSlots(): Promise<SaveSlotList> {
      stats.invokeCount += 1;
      return validateSaveSlotListSafeIntegers(await mock.listSaveSlots());
    },
    async saveSlot(slot: string): Promise<SaveGameResponse> {
      stats.invokeCount += 1;
      const response = validateSaveGameResponseSafeIntegers(await mock.saveSlot(slot));
      stats.lastCityEpoch = response.city_epoch;
      stats.lastStateSeq = response.state_seq;
      return response;
    },
    async loadSlot(slot: string): Promise<LoadGameResponse> {
      stats.invokeCount += 1;
      const response = validateLoadGameResponseSafeIntegers(await mock.loadSlot(slot));
      stats.lastCityEpoch = response.snapshot.city_epoch;
      stats.lastStateSeq = response.snapshot.state_seq;
      return response;
    },
    async deleteSaveSlot(slot: string): Promise<DeleteSlotResponse> {
      stats.invokeCount += 1;
      return mock.deleteSaveSlot(slot);
    },
    async hasUnsavedProgress(): Promise<boolean> {
      stats.invokeCount += 1;
      return mock.hasUnsavedProgress();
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
