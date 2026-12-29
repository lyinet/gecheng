import type {
  AdvisorDraftPreview,
  AdvisorDraftResult,
  AdvisorFreeQuestionRequest,
  AdvisorFreeQuestionResponse,
  AdvisorQueryKind,
  AiCityQuotaStatus,
  AiConfigUpdateRequest,
  AiConfigView,
  AiConnectionTestResult,
  AiUsageToday,
  AdvisorResponse,
  BuildingInspection,
  CommandErrorCode,
  CommandResult,
  DeleteSlotResponse,
  FallbackCandidate,
  FullSnapshot,
  HudSnapshot,
  IpcError,
  LoadGameResponse,
  MapPresetInfo,
  NewCityRequest,
  NewCityResponse,
  OverlayLayer,
  ProposalStatus,
  ReplayCommand,
  SaveGameResponse,
  SaveSlotList,
  SaveSlotInfo,
  SlotLoadError,
  TileInspection,
  SimCommand,
  SimSpeed,
  StateFrame,
} from "./generated";
import { MAX_SAFE_INT, MIN_SAFE_INT, OVERLAY_HEADER_BYTES, TILE_COUNT } from "./generated";

/**
 * 状态帧取消订阅函数
 */
export type Unsubscribe = () => void;

export type { ProposalStatus } from "./generated";

export function assertProposalVote(args: [number, "a" | "b"]): void {
  const [id, option] = args;
  if (
    args.length !== 2 || !Number.isSafeInteger(id) || id <= 0 ||
    (option !== "a" && option !== "b")
  ) {
    throw new TypeError("表决只能提交提案 ID 和选项 a 或 b");
  }
}

export type DiagExportResult =
  | { status: "saved"; bytes: number }
  | { status: "cancelled" };

/**
 * 模拟桥接同构接口（tech-architecture §2.3，D-T-01）
 * TauriBridge 与 MockSimBridge 均实现本接口；前端业务层严禁直接导入 @tauri-apps/api。
 */
export interface SimBridge {
  getFullSnapshot(): Promise<FullSnapshot>;
  inspectTile(index: number): Promise<TileInspection>;
  /** 点击任一占格均可查询。没有已落成建筑时返回 null。 */
  inspectBuilding(index: number): Promise<BuildingInspection | null>;
  getOverlay(layer: OverlayLayer): Promise<OverlaySnapshot>;
  dispatch(command: SimCommand): Promise<CommandResult>;
  proposalStatus(): Promise<ProposalStatus>;
  proposalResolve(proposalId: number, option: "a" | "b"): Promise<CommandResult>;
  advisorDiagnose(query: AdvisorQueryKind): Promise<AdvisorResponse>;
  advisorFreeQuestion(request: AdvisorFreeQuestionRequest): Promise<AdvisorFreeQuestionResponse>;
  diagExport(): Promise<DiagExportResult>;
  aiGetConfig(): Promise<AiConfigView>;
  aiSetConfig(request: AiConfigUpdateRequest): Promise<AiConfigView>;
  aiClearKey(): Promise<AiConfigView>;
  aiTestConnection(): Promise<AiConnectionTestResult>;
  aiUsageToday(): Promise<AiUsageToday>;
  aiCityQuotaStatus(): Promise<AiCityQuotaStatus>;
  advisorPreviewDraft(draftId: number): Promise<AdvisorDraftPreview>;
  advisorApplyDraft(draftId: number): Promise<AdvisorDraftResult>;
  advisorIgnoreDraft(draftId: number): Promise<AdvisorDraftResult>;
  setSpeed(speed: SimSpeed): Promise<StateFrame>;
  saveGame(): Promise<SaveGameResponse>;
  loadGame(): Promise<LoadGameResponse>;
  listMapPresets(): Promise<MapPresetInfo[]>;
  newCity(request: NewCityRequest): Promise<NewCityResponse>;
  getSaveSlotInfo(): Promise<SaveSlotInfo>;
  listSaveSlots(): Promise<SaveSlotList>;
  saveSlot(slot: string): Promise<SaveGameResponse>;
  loadSlot(slot: string): Promise<LoadGameResponse>;
  deleteSaveSlot(slot: string): Promise<DeleteSlotResponse>;
  hasUnsavedProgress(): Promise<boolean>;
  subscribeState(onFrame: (frame: StateFrame) => void): Promise<Unsubscribe>;
}

/**
 * AI 顾问桥接占位接口（0.0.0.1 仅预留接口定义，0.0.5.0+ 实现）
 */
export interface AiBridge {
  readonly enabled: boolean;
}

/**
 * 渲染帧率统计（供 window.__SIMCITY_DEBUG__.getFpsStats 暴露，tech §10.4）
 * v0.0.0.2 接口确认补齐 p95FrameMs / drawCalls / instanceCount：
 * §10.4 自 0.0.0.1 起要求可读到这三项，运行时（RendererFpsStats）原已返回，
 * 本次把共享类型 FpsStats 与运行时对齐，字段为可选增量、不破坏旧读法。
 */
export interface FpsStats {
  currentFps: number;
  avgFps: number;
  frameCount: number;
  lastFrameMs: number;
  /** 窗口内帧时间的 p95（毫秒，tech §10.4/§10.5 门禁口径） */
  p95FrameMs: number;
  /** 最近一帧的 DrawCall 数（tech §8.1 预算 ≤25，以此为准） */
  drawCalls: number;
  /** 当前实例化网格的实例总数（道路等走实例化，不随实例数增长 DrawCall） */
  instanceCount: number;
}

/**
 * IPC 调用统计（供 window.__SIMCITY_DEBUG__.getIpcStats 暴露）
 */
export interface IpcStats {
  mode: "tauri" | "mock" | "http";
  invokeCount: number;
  /** mock 包装按图层记录只读查询次数。 */
  powerOverlayCount?: number;
  waterOverlayCount?: number;
  pollutionOverlayCount?: number;
  landValueOverlayCount?: number;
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
  /**
   * 读取渲染统计（tech §10.4）：windowSec 为采样窗口秒数，默认 60。
   * 浏览器用例可凭 drawCalls/instanceCount 验证道路走实例化、不随格数增长 DrawCall。
   */
  getFpsStats(options?: { windowSec?: number }): FpsStats;
  getIpcStats(): IpcStats;
  /** 返回当前生效的测试注入器（仅在 ?e2e=1 的 Mock 模式下存在） */
  mock?: MockSimBridgeController;
}

/**
 * MockSimBridge 测试注入控制器（供 Playwright / Vitest 按需注入预置返回或场景状态）
 */
export interface MockSimBridgeController {
  /** 读取当前场景的舆情，供测试在注入改写前记录原文。 */
  getProposalStatus(): Promise<ProposalStatus>;
  /** 覆写当前城市的后续舆情查询，传 null 清除覆写。 */
  setProposalStatusOverride(value: Partial<Pick<ProposalStatus, "pending" | "current_buzz">> | null): void;
  /** 覆写后续一次或多次 dispatch 的返回结果（传入 null 清除覆写） */
  setNextCommandResult(
    override:
      | CommandResult
      | ((command: SimCommand, current: FullSnapshot) => CommandResult)
      | null,
  ): void;
  /** 设置只读查询的预置结果，传 null 恢复空结果。 */
  setTileInspection(value: TileInspection | null): void;
  setBuildingInspection(value: BuildingInspection | null): void;
  /** 可直接注入原始响应，读取时与真实桥使用同一解码器。 */
  setPowerOverlay(value: PowerOverlay | OverlayBytes | null): void;
  setWaterOverlay(value: OverlaySnapshot | OverlayBytes | null): void;
  setPollutionOverlay(value: OverlaySnapshot | OverlayBytes | null): void;
  setLandValueOverlay(value: OverlaySnapshot | OverlayBytes | null): void;
  setSaveError(error: IpcError | null): void;
  setLoadError(error: IpcError | null): void;
  setDiagExportOutcome(outcome: "saved" | "cancelled" | "scan_aborted"): void;
  setSaveSlotInfo(info: SaveSlotInfo | null): void;
  clearSaveSlot(): void;
  setSaveSlot(slot: string, seed?: MockSaveSlotSeed | null): void;
  setAutosave(slot: string, seed?: MockSaveSlotSeed | null): void;
  setCorruptedSaveSlot(slot: string, message?: string): void;
  /** 手动推送一帧状态（用于验证 state_seq 跳号全量兜底或断流恢复） */
  emitStateFrame(frame: StateFrame): void;
  /** 重置 Mock 城市状态并可选指定初始国库（单位：分） */
  reset(options?: { treasuryCents?: number; cityEpoch?: number }): void;
}

export interface MockSaveSlotSeed {
  status?: "ready" | "corrupted";
  cityId?: string;
  displayVersion?: string;
  revision?: number;
  savedAtUnixMs?: number;
  message?: string;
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

export function assertPlayerCommand(command: ReplayCommand): void {
  if (command.type === "ApplyAdvisorDraft") {
    throw new TypeError("顾问草案只能通过草案 ID 确认");
  }
  if (command.type === "ResolveProposal") {
    throw new TypeError("提案只能通过提案 ID 和选项确认");
  }
}

export function assertDraftId(draftId: number): void {
  assertSafeInteger(draftId, "AdvisorDraft.draft_id");
  if (draftId < 0) throw new RangeError("草案 ID 不能为负");
}

export function validateAdvisorResponse(response: AdvisorResponse): AdvisorResponse {
  assertSafeInteger(response.diagnosis.state_tick, "AdvisorDiagnosis.state_tick");
  for (const draft of response.drafts) {
    assertDraftId(draft.draft_id);
    assertSafeInteger(draft.created_tick, "AdvisorDraft.created_tick");
    assertSafeInteger(draft.expires_at_tick, "AdvisorDraft.expires_at_tick");
  }
  return response;
}

export function validateAdvisorPreview(preview: AdvisorDraftPreview): AdvisorDraftPreview {
  assertDraftId(preview.draft_id);
  return preview;
}

export function validateAdvisorResult(result: AdvisorDraftResult): AdvisorDraftResult {
  if (result.type === "Applied") validateCommandResultSafeIntegers(result.command);
  if (result.type === "CommandRejected") validateCommandErrorSafeIntegers(result.error);
  return result;
}

export function validateSaveSlotInfoSafeIntegers(info: SaveSlotInfo): SaveSlotInfo {
  if (info.revision !== null) assertSafeInteger(info.revision, "SaveSlotInfo.revision");
  if (info.tick !== null) assertSafeInteger(info.tick, "SaveSlotInfo.tick");
  if (info.saved_at_unix_ms !== null) {
    assertSafeInteger(info.saved_at_unix_ms, "SaveSlotInfo.saved_at_unix_ms");
  }
  return info;
}

export function validateFallbackCandidateSafeIntegers(
  candidate: FallbackCandidate,
): FallbackCandidate {
  assertSafeInteger(candidate.saved_at_unix_ms, "FallbackCandidate.saved_at_unix_ms");
  assertSafeInteger(candidate.tick, "FallbackCandidate.tick");
  if (candidate.month !== null) assertSafeInteger(candidate.month, "FallbackCandidate.month");
  return candidate;
}

export function validateSaveSlotListSafeIntegers(list: SaveSlotList): SaveSlotList {
  for (const slot of [...list.manual_slots, ...list.autosaves]) {
    validateSaveSlotInfoSafeIntegers(slot);
  }
  if (list.fallback !== null) validateFallbackCandidateSafeIntegers(list.fallback);
  return list;
}

export function validateSlotLoadErrorSafeIntegers(error: SlotLoadError): SlotLoadError {
  if (error.fallback !== null) validateFallbackCandidateSafeIntegers(error.fallback);
  return error;
}

function validateHudSafeIntegers(hud: HudSnapshot): HudSnapshot {
  assertSafeInteger(hud.tick, "HudSnapshot.tick");
  assertSafeInteger(hud.treasury_cents, "HudSnapshot.treasury_cents");
  assertSafeInteger(hud.last_month_net_cents, "HudSnapshot.last_month_net_cents");
  assertSafeInteger(hud.jobs_industrial_raw, "HudSnapshot.jobs_industrial_raw");
  assertSafeInteger(hud.displaced_jobs, "HudSnapshot.displaced_jobs");
  assertSafeInteger(hud.jobs_ai, "HudSnapshot.jobs_ai");
  assertSafeInteger(hud.effective_jobs, "HudSnapshot.effective_jobs");
  for (const record of hud.monthly_records ?? []) {
    assertSafeInteger(record.residential_tax_cents, "MonthRecord.residential_tax_cents");
    assertSafeInteger(record.commercial_tax_cents, "MonthRecord.commercial_tax_cents");
    assertSafeInteger(record.industrial_tax_cents, "MonthRecord.industrial_tax_cents");
    assertSafeInteger(record.ai_tax_cents, "MonthRecord.ai_tax_cents");
    assertSafeInteger(record.road_upkeep_cents, "MonthRecord.road_upkeep_cents");
    if (record.one_time_cents !== undefined) {
      assertSafeInteger(record.one_time_cents, "MonthRecord.one_time_cents");
    }
    assertSafeInteger(record.net_cents, "MonthRecord.net_cents");
  }
  return hud;
}

export function validateSaveGameResponseSafeIntegers(
  response: SaveGameResponse,
): SaveGameResponse {
  assertSafeInteger(response.revision, "SaveGameResponse.revision");
  assertSafeInteger(response.tick, "SaveGameResponse.tick");
  assertSafeInteger(response.saved_at_unix_ms, "SaveGameResponse.saved_at_unix_ms");
  assertSafeInteger(response.city_epoch, "SaveGameResponse.city_epoch");
  assertSafeInteger(response.state_seq, "SaveGameResponse.state_seq");
  validateHudSafeIntegers(response.hud);
  return response;
}

export function validateLoadGameResponseSafeIntegers(
  response: LoadGameResponse,
): LoadGameResponse {
  assertSafeInteger(response.revision, "LoadGameResponse.revision");
  assertSafeInteger(response.tick, "LoadGameResponse.tick");
  assertSafeInteger(response.saved_at_unix_ms, "LoadGameResponse.saved_at_unix_ms");
  validateFullSnapshotSafeIntegers(response.snapshot);
  return response;
}

export interface OverlaySnapshot {
  city_epoch: number;
  state_seq: number;
  cells: Uint8Array;
}

export type PowerOverlay = OverlaySnapshot;

export function assertTileIndex(index: number): void {
  if (!Number.isInteger(index) || index < 0 || index >= TILE_COUNT) {
    throw new RangeError(`地块 index 必须是 0..${TILE_COUNT - 1} 的整数`);
  }
}

export function assertOverlayLayer(layer: OverlayLayer): void {
  if (layer !== "power" && layer !== "water" && layer !== "pollution" && layer !== "land_value") {
    throw new RangeError('图层 layer 只支持 "power" 或 "water"（水电）、"pollution" 或 "land_value"（环境）');
  }
}

export function validateTileInspection(value: TileInspection): TileInspection {
  assertSafeInteger(value.state_seq, "TileInspection.state_seq");
  if (value.power?.building) {
    assertSafeInteger(value.power.building.building_id, "BuildingPowerInspection.building_id");
  }
  if (value.water?.building) {
    assertSafeInteger(value.water.building.building_id, "BuildingWaterInspection.building_id");
  }
  return value;
}

export function validateBuildingInspection(value: BuildingInspection | null): BuildingInspection | null {
  if (value === null) return null;
  assertSafeInteger(value.state_seq, "BuildingInspection.state_seq");
  assertSafeInteger(value.building_id, "BuildingInspection.building_id");
  assertTileIndex(value.index);
  assertTileIndex(value.anchor_index);
  return value;
}

export type OverlayBytes = ArrayBuffer | Uint8Array | number[];

/** 保留视图偏移，按小端读取头部。城市纪元由使用结果的调用方核对。 */
export function parseOverlay(raw: OverlayBytes): OverlaySnapshot {
  if (!(raw instanceof ArrayBuffer) && !(raw instanceof Uint8Array) && !Array.isArray(raw)) {
    throw new TypeError("图层必须是 ArrayBuffer、Uint8Array 或字节数组");
  }
  const expected = OVERLAY_HEADER_BYTES + TILE_COUNT;
  const length = Array.isArray(raw) ? raw.length : raw.byteLength;
  if (length !== expected) {
    throw new RangeError(`图层长度应为 ${expected} 字节，收到 ${length} 字节`);
  }
  // Uint8Array 构造器会静默截断小数、回绕越界值并把空槽填零。
  if (Array.isArray(raw)) {
    for (const byte of raw) {
      if (!Number.isInteger(byte) || byte < 0 || byte > 255) {
        throw new TypeError("图层数组包含无效字节");
      }
    }
  }
  const bytes = raw instanceof Uint8Array ? raw : new Uint8Array(raw);
  const header = new DataView(bytes.buffer, bytes.byteOffset, OVERLAY_HEADER_BYTES);
  return {
    city_epoch: header.getUint32(0, true),
    state_seq: assertSafeInteger(Number(header.getBigUint64(4, true)), "OverlaySnapshot.state_seq"),
    cells: bytes.subarray(OVERLAY_HEADER_BYTES),
  };
}

export { parseOverlay as parsePowerOverlay };

/**
 * 复核 FullSnapshot 内所有 64 位整数字段
 */
export function validateFullSnapshotSafeIntegers(snapshot: FullSnapshot): FullSnapshot {
  assertSafeInteger(snapshot.city_epoch, "FullSnapshot.city_epoch");
  assertSafeInteger(snapshot.state_seq, "FullSnapshot.state_seq");
  validateHudSafeIntegers(snapshot.hud);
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
  assertSafeInteger(frame.city_epoch, "StateFrame.city_epoch");
  assertSafeInteger(frame.state_seq, "StateFrame.state_seq");
  validateHudSafeIntegers(frame.hud);
  for (const tile of frame.dirty_tiles) {
    if (tile.building_id !== null) {
      assertSafeInteger(tile.building_id, `TileSnapshot[${tile.index}].building_id`);
    }
  }
  return frame;
}

function validateCommandErrorSafeIntegers(error: CommandErrorCode | null): void {
  if (error?.type === "InsufficientFunds") {
    assertSafeInteger(error.needed_cents, "CommandErrorCode.needed_cents");
    assertSafeInteger(error.available_cents, "CommandErrorCode.available_cents");
  }
}

/** 复核 CommandResult 内所有 64 位整数字段 */
export function validateCommandResultSafeIntegers(result: CommandResult): CommandResult {
  assertSafeInteger(result.command_id, "CommandResult.command_id");
  assertSafeInteger(result.state_seq, "CommandResult.state_seq");
  assertSafeInteger(result.total_cost_cents, "CommandResult.total_cost_cents");
  validateCommandErrorSafeIntegers(result.error);
  return result;
}
