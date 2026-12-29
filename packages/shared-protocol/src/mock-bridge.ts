import { AI_PRESETS } from "./ai-presets";
import { assertProposalVote, type ProposalStatus } from "./bridge";
import type {
  AdvisorDraft,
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
  CommandResult,
  ConditionAlert,
  ConditionAlertKind,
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
  SaveGameResponse,
  SaveSlotList,
  SaveSlotInfo,
  SlotLoadError,
  TileInspection,
  SimCommand,
  SimSpeed,
  StateFrame,
  TileSnapshot,
} from "./generated";
import {
  ADVISOR_DRAFT_TICKS,
  MAP_HEIGHT,
  MAP_WIDTH,
  OVERLAY_HEADER_BYTES,
  TILE_COUNT,
  TILE_FLAG_ABANDONED,
  TILE_FLAG_CONSTRUCTING,
  TILE_FLAG_NO_POWER,
  TILE_FLAG_NO_WATER,
} from "./generated";
import {
  assertDraftId,
  assertOverlayLayer,
  assertPlayerCommand,
  assertSafeInteger,
  assertTileIndex,
  parseOverlay,
  validateAdvisorResponse,
  validateBuildingInspection,
  validateLoadGameResponseSafeIntegers,
  validateSaveGameResponseSafeIntegers,
  validateSaveSlotInfoSafeIntegers,
  validateSaveSlotListSafeIntegers,
  validateTileInspection,
  type MockSimBridgeController,
  type MockSaveSlotSeed,
  type OverlayBytes,
  type OverlaySnapshot,
  type SimBridge,
  type Unsubscribe,
} from "./bridge";
import { mockAdvisorItems, mockDraftChanges } from "./mock-advisor";

/** 默认开局国库：¥50,000（单位：分，仅用于场景初始快照注入） */
const DEFAULT_TREASURY_CENTS = 5_000_000;
const DEFAULT_SAVE_SLOT = "slot-1";

interface SavedMockGame {
  cityId: string;
  cityName: string;
  mapId: string;
  displayVersion: string;
  cityEpoch: number;
  stateSeq: number;
  commandSeq: number;
  hud: HudSnapshot;
  tiles: TileSnapshot[];
  overlays: Array<[OverlayLayer, OverlayBytes]>;
  revision: number;
  savedAtUnixMs: number;
}

interface CorruptedMockGame {
  kind: "corrupted";
  message: string;
}

type MockSavedSlot = SavedMockGame | CorruptedMockGame;

/** 兼容已有快照预置。写入小端头前防止 DataView 静默截断或回绕。 */
function mockOverlayPacket(epoch: number, seq: number, cells?: Uint8Array): Uint8Array {
  if (!Number.isInteger(epoch) || epoch < 0 || epoch > 0xffff_ffff) {
    throw new RangeError("OverlaySnapshot.city_epoch 必须是 u32");
  }
  assertSafeInteger(seq, "OverlaySnapshot.state_seq");
  if (seq < 0) throw new RangeError("OverlaySnapshot.state_seq 不能为负");
  const bytes = new Uint8Array(OVERLAY_HEADER_BYTES + TILE_COUNT);
  const header = new DataView(bytes.buffer);
  header.setUint32(0, epoch, true);
  header.setBigUint64(4, BigInt(seq), true);
  if (cells) bytes.set(cells, OVERLAY_HEADER_BYTES);
  return bytes;
}

export interface MockSimBridgeOptions {
  /** 预设场景名（可通过 URL 参数 ?e2e=1&scenario=low_funds 传入） */
  scenario?: "default" | "low_funds" | "empty_funds" | "advisor_highlights" | "pending_proposal";
  /** 显式覆盖初始国库（单位：分） */
  initialTreasuryCents?: number;
  /** 展示版本号（默认 0.0.0.1） */
  displayVersion?: string;
  /** 城市 ID（默认 e2e-city） */
  cityId?: string;
}

const MAP_PRESETS: MapPresetInfo[] = [
  { id: "plain", name: "平地" },
  { id: "coastal_plain", name: "滨海平原" },
  { id: "river_valley", name: "河谷盆地" },
];

function profile(y: number, points: readonly number[]): number {
  const i = Math.floor(y / 8);
  const offset = y % 8;
  return Math.floor((points[i]! * (8 - offset) + points[i + 1]! * offset) / 8);
}

function terrainAt(mapId: string, x: number, y: number): TileSnapshot["terrain"] {
  if (mapId === "plain") return "plain";
  if (mapId === "coastal_plain") {
    const coast = profile(y, [56, 53, 50, 51, 55, 57, 54, 51, 53]);
    if (x >= coast) return "water";
    if (
      (x - 10) ** 2 + (y - 12) ** 2 <= 25 ||
      (x - 15) ** 2 + (y - 15) ** 2 <= 16 ||
      (x - 8) ** 2 + (y - 52) ** 2 <= 16
    ) {
      return "mountain";
    }
    return "plain";
  }
  const river = profile(y, [9, 12, 8, 6, 9, 13, 10, 7, 9]);
  const west = profile(y, [3, 5, 3, 1, 3, 6, 4, 2, 4]);
  const east = profile(y, [5, 2, 1, 4, 6, 3, 1, 2, 5]);
  if (x >= river && x < river + 3) return "water";
  if (x < west || x >= MAP_WIDTH - east) return "mountain";
  return "plain";
}

function createInitialTiles(mapId = "plain"): TileSnapshot[] {
  const tiles: TileSnapshot[] = new Array<TileSnapshot>(TILE_COUNT);
  for (let i = 0; i < TILE_COUNT; i += 1) {
    const x = i % MAP_WIDTH;
    const y = Math.floor(i / MAP_WIDTH);
    tiles[i] = {
      index: i,
      terrain: terrainAt(mapId, x, y),
      occupancy: "empty",
      zone: null,
      def_id: null,
      level: 0,
      building_id: null,
      is_anchor: false,
      road_mask: 0,
      flags: 0,
      rotation: 0,
    };
  }
  return tiles;
}

function normalizeCityName(name: string): string {
  const normalized = name.trim() || "格城";
  if ([...normalized].length > 16) {
    throwIpcError({ code: "invalid_argument", message: "城市名不能超过 16 个字符" });
  }
  if (["api_key", "apiKey", "ai_secrets", "sk-", "quota", "city_epoch", "state_seq"].some(
    (forbidden) => normalized.includes(forbidden),
  )) {
    throwIpcError({ code: "invalid_argument", message: "城市名包含存档禁止的内容" });
  }
  return normalized;
}

function assertMapPreset(mapId: string): void {
  if (!MAP_PRESETS.some((preset) => preset.id === mapId)) {
    throwIpcError({ code: "invalid_argument", message: "未知地图预设" });
  }
}

function resolveScenarioTreasury(options: MockSimBridgeOptions): number {
  if (typeof options.initialTreasuryCents === "number") {
    return options.initialTreasuryCents;
  }
  if (options.scenario === "empty_funds") {
    return 0;
  }
  if (options.scenario === "low_funds") {
    return 5_000;
  }
  return DEFAULT_TREASURY_CENTS;
}

function createInitialHud(treasuryCents: number, speed: SimSpeed = "paused"): HudSnapshot {
  return {
    tick: 0,
    year: 1,
    month: 1,
    day: 1,
    speed,
    treasury_cents: treasuryCents,
    last_month_net_cents: 0,
    monthly_records: [],
    tax_r: 9,
    tax_c: 9,
    tax_i: 9,
    budget_power: 100,
    budget_water: 100,
    deficit_warning: false,
    is_bankrupt: false,
    emergency_aid_available: false,
    emergency_aid_claimed: false,
    population: 0,
    jobs_industrial_raw: 0,
    displaced_jobs: 0,
    jobs_ai: 0,
    effective_jobs: 0,
    unemployment_bp: 0,
    happiness_avg: null,
    demand_r: 0,
    demand_c: 0,
    demand_i: 0,
    power_supply: 0,
    power_demand: 0,
    power_outage: false,
    water_supply: 0,
    water_demand: 0,
    water_outage: false,
    alerts_count: 0,
    alerts: [],
    milestone_mask: 0,
    pending_proposals: 0,
    ai_mode: "local_rule",
  };
}

/** 只读取已注入的图层。损坏的预置仍由 getOverlay 在显式读取时报告。 */
function pollutionCells(packet: OverlayBytes | undefined, epoch: number): Uint8Array | undefined {
  if (!packet) return;
  try {
    const overlay = parseOverlay(packet);
    if (overlay.city_epoch === epoch) return overlay.cells;
  } catch {
    return;
  }
}

function conditionAlerts(
  hud: HudSnapshot,
  tiles: TileSnapshot[],
  pollution: Uint8Array | undefined,
): ConditionAlert[] {
  const samples = new Map<number, { sum: number; count: number }>();
  if (pollution) {
    for (const tile of tiles) {
      if (tile.building_id === null) continue;
      const sample = samples.get(tile.building_id) ?? { sum: 0, count: 0 };
      sample.sum += pollution[tile.index]!;
      sample.count += 1;
      samples.set(tile.building_id, sample);
    }
  }

  // 地块缓存按下标排列，过滤后首个锚点即最小定位下标。
  const anchors = tiles.filter((tile) => tile.is_anchor && tile.occupancy === "building");
  const alerts: ConditionAlert[] = [];
  function buildings(kind: ConditionAlertKind, affected: TileSnapshot[]) {
    const first = affected[0];
    if (first) alerts.push({ kind, affected_count: affected.length, target_index: first.index });
  }
  function citywide(kind: ConditionAlertKind, active: boolean) {
    if (active) alerts.push({ kind, affected_count: 0, target_index: null });
  }

  buildings("power_outage", anchors.filter((tile) => tile.flags & TILE_FLAG_NO_POWER));
  buildings("water_shortage", anchors.filter((tile) => tile.flags & TILE_FLAG_NO_WATER));
  citywide("fiscal_deficit", hud.deficit_warning);
  buildings("residential_pollution", anchors.filter((tile) => {
    if (!pollution) return false;
    if (tile.level === 0 || tile.flags & (TILE_FLAG_CONSTRUCTING | TILE_FLAG_ABANDONED)) return false;
    if (tile.zone !== "residential" && !tile.def_id?.startsWith("res_lv")) return false;
    const sample = tile.building_id === null ? undefined : samples.get(tile.building_id);
    const average = sample ? Math.floor(sample.sum / sample.count) : pollution[tile.index]!;
    return average > 50;
  }));
  citywide("high_unemployment", hud.unemployment_bp > 1_800);
  buildings("abandoned", anchors.filter((tile) => tile.flags & TILE_FLAG_ABANDONED));
  return alerts;
}

function throwIpcError(error: IpcError): never {
  throw structuredClone(error);
}

/**
 * 薄桩内存模拟桥接（D-T-16、tech-architecture §10.2）：
 * 注入初始场景、预设地图地形、透传测试预置的 CommandResult，按已发布的地块和指标汇总预警；
 * 不在 TypeScript 侧复写城市经营规则（不扣款、不校验占用/余额、不计算道路掩码）。
 */
export class MockSimBridge implements SimBridge {
  public async advisorFreeQuestion(
    request: AdvisorFreeQuestionRequest,
  ): Promise<AdvisorFreeQuestionResponse> {
    return {
      city_epoch: request.city_epoch,
      mode: "local_rules",
      answer: "建议先检查供电和供水，再根据财政结余安排扩建。",
      fallback_reason: "not_configured",
    };
  }

  private aiConfig: AiConfigView["config"] = {
    enabled: false,
    preset: "deepseek",
    base_url: AI_PRESETS.deepseek.base_url,
    model: AI_PRESETS.deepseek.model,
    daily_limit: 50,
  };
  private aiKeyConfigured = false;
  private aiProbes = { date: "", used_today: 0 };
  private diagExportOutcome: "saved" | "cancelled" | "scan_aborted" = "saved";

  public setDiagExportOutcome(outcome: "saved" | "cancelled" | "scan_aborted"): void {
    this.diagExportOutcome = outcome;
  }

  public async diagExport(): Promise<import("./bridge").DiagExportResult> {
    if (this.diagExportOutcome === "scan_aborted") {
      throw Object.assign(new Error("诊断包扫描中止"), { code: "diag_scan_aborted" });
    }
    if (this.diagExportOutcome === "cancelled") return { status: "cancelled" };
    return { status: "saved", bytes: 1024 };
  }

  public async aiGetConfig(): Promise<AiConfigView> {
    return { config: { ...this.aiConfig }, key_configured: this.aiKeyConfigured };
  }

  public async aiSetConfig(request: AiConfigUpdateRequest): Promise<AiConfigView> {
    const { enabled, preset, base_url, model, daily_limit } = request.config;
    if (!Number.isInteger(daily_limit) || daily_limit < 0 || daily_limit > 200) {
      throw new Error("每日限额应在 0–200 之间");
    }
    if (request.api_key !== undefined) {
      if (!request.api_key.trim()) throw new Error("API Key 不能为空或全为空白");
      this.aiKeyConfigured = true;
    }
    this.aiConfig = { enabled, preset, base_url, model, daily_limit };
    return this.aiGetConfig();
  }

  public async aiClearKey(): Promise<AiConfigView> {
    this.aiKeyConfigured = false;
    return this.aiGetConfig();
  }

  public async aiTestConnection(): Promise<AiConnectionTestResult> {
    if (!this.aiConfig.enabled || !this.aiKeyConfigured) {
      return { ok: false, reason: "not_configured" };
    }
    this.todayAiProbes().used_today += 1;
    return { ok: true, latency_ms: 12 };
  }

  private todayAiProbes() {
    const now = new Date();
    const month = String(now.getMonth() + 1).padStart(2, "0");
    const day = String(now.getDate()).padStart(2, "0");
    const date = `${now.getFullYear()}-${month}-${day}`;
    if (this.aiProbes.date !== date) this.aiProbes = { date, used_today: 0 };
    return this.aiProbes;
  }

  public async aiUsageToday(): Promise<AiUsageToday> {
    return {
      ...this.todayAiProbes(),
      daily_limit: this.aiConfig.daily_limit,
    };
  }

  public async aiCityQuotaStatus(): Promise<AiCityQuotaStatus> {
    return {
      city_id: this.cityId,
      tokens_used: 0,
      token_limit: 200_000,
      exhausted: false,
    };
  }

  private cityId: string;
  private cityName = "格城";
  private mapId = "plain";
  private displayVersion: string;
  private cityEpoch = 1;
  private stateSeq = 0;
  private commandSeq = 0;
  private proposalState: "pending" | "resolved" | "empty" = "empty";
  private proposalStatusOverride: {
    epoch: number;
    value: Partial<Pick<ProposalStatus, "pending" | "current_buzz">>;
  } | null = null;
  private readonly festivalBonuses = {
    a: { type: "HappinessTempBonus", delta: 6, months: 3 },
    b: { type: "HappinessTempBonus", delta: -2, months: 2 },
  } as const;
  private festivalPolicy: ProposalStatus["active_policies"][number] = {
    group: "happiness", value: 3, start_tick: 0, expires_at_tick: 1200, proposal_id: 2,
  };
  private readonly advisorDrafts = new Map<number, AdvisorDraft>();
  private readonly advisorHighlights: boolean;
  private lastDraftId = 0;
  private overlayRev = 0;
  private speed: SimSpeed = "paused";
  private hud: HudSnapshot;
  private tiles: TileSnapshot[];
  private listeners = new Set<(frame: StateFrame) => void>();
  private inspection: TileInspection | null = null;
  private buildingInspection: BuildingInspection | null = null;
  private overlays = new Map<OverlayLayer, OverlayBytes>();
  private nextOverride:
    | CommandResult
    | ((command: SimCommand, current: FullSnapshot) => CommandResult)
    | null = null;
  private saveSlots = new Map<string, MockSavedSlot>();
  private savedStateSeq = 0;
  private saveError: IpcError | null = null;
  private loadError: IpcError | null = null;
  private saveSlotInfoOverrides = new Map<string, SaveSlotInfo>();

  public readonly controller: MockSimBridgeController;

  constructor(options: MockSimBridgeOptions = {}) {
    if (options.scenario === "pending_proposal") this.proposalState = "pending";
    this.advisorHighlights = options.scenario === "advisor_highlights";
    this.cityId = options.cityId ?? "e2e-city";
    this.displayVersion = options.displayVersion ?? "0.0.0.1";
    this.hud = createInitialHud(resolveScenarioTreasury(options));
    if (this.proposalState === "pending") this.hud.tick = 300;
    this.tiles = createInitialTiles();

    this.controller = {
      getProposalStatus: () => this.proposalStatus(),
      setProposalStatusOverride: (value) => {
        this.proposalStatusOverride = value && { epoch: this.cityEpoch, value: structuredClone(value) };
      },
      setNextCommandResult: (override) => {
        this.nextOverride = override;
      },
      setTileInspection: (value) => {
        this.inspection = structuredClone(value);
      },
      setBuildingInspection: (value) => {
        this.buildingInspection = structuredClone(value);
      },
      setPowerOverlay: (value) => this.setOverlay("power", value),
      setWaterOverlay: (value) => this.setOverlay("water", value),
      setPollutionOverlay: (value) => this.setOverlay("pollution", value),
      setLandValueOverlay: (value) => this.setOverlay("land_value", value),
      setSaveError: (error) => {
        this.saveError = structuredClone(error);
      },
      setLoadError: (error) => {
        this.loadError = structuredClone(error);
      },
      setDiagExportOutcome: (outcome) => {
        this.setDiagExportOutcome(outcome);
      },
      setSaveSlotInfo: (info) => {
        if (info === null) this.saveSlotInfoOverrides.delete(DEFAULT_SAVE_SLOT);
        else this.saveSlotInfoOverrides.set(info.slot, structuredClone(info));
      },
      clearSaveSlot: () => {
        this.saveSlots.delete(DEFAULT_SAVE_SLOT);
        this.saveSlotInfoOverrides.delete(DEFAULT_SAVE_SLOT);
      },
      setSaveSlot: (slot, seed) => {
        this.injectSaveSlot(slot, seed, false);
      },
      setAutosave: (slot, seed) => {
        this.injectSaveSlot(slot, seed, true);
      },
      setCorruptedSaveSlot: (slot, message) => {
        this.assertSlot(slot, true);
        this.saveSlots.set(slot, {
          kind: "corrupted",
          message: message ?? "存档已损坏，无法读取",
        });
      },
      emitStateFrame: (frame) => {
        this.emitFrame(frame);
      },
      reset: (resetOpts) => {
        this.cityName = "格城";
        this.mapId = "plain";
        this.cityEpoch = resetOpts?.cityEpoch ?? this.cityEpoch + 1;
        this.proposalState = "empty";
        this.proposalStatusOverride = null;
        this.advisorDrafts.clear();
        this.stateSeq = 0;
        this.commandSeq = 0;
        this.overlayRev = 0;
        this.speed = "paused";
        this.hud = createInitialHud(resetOpts?.treasuryCents ?? DEFAULT_TREASURY_CENTS);
        this.tiles = createInitialTiles();
        this.nextOverride = null;
        this.inspection = null;
        this.buildingInspection = null;
        this.overlays.clear();
        this.saveError = null;
        this.loadError = null;
        this.saveSlots.clear();
        this.saveSlotInfoOverrides.clear();
        this.savedStateSeq = 0;
      },
    };
  }

  private buildHud(): HudSnapshot {
    const hud = structuredClone(this.hud);
    hud.alerts_count = Number(hud.power_outage) + Number(hud.water_outage);
    hud.alerts = conditionAlerts(hud, this.tiles, pollutionCells(this.overlays.get("pollution"), this.cityEpoch));
    return hud;
  }

  private buildFullSnapshotSync(): FullSnapshot {
    return {
      city_id: this.cityId,
      city_name: this.cityName,
      map_id: this.mapId,
      city_epoch: this.cityEpoch,
      state_seq: this.stateSeq,
      overlay_rev: this.overlayRev,
      display_version: this.displayVersion,
      map_width: MAP_WIDTH,
      map_height: MAP_HEIGHT,
      hud: this.buildHud(),
      tiles: this.tiles.map((t) => ({ ...t })),
    };
  }

  private emitFrame(frame: StateFrame): StateFrame {
    if (frame.city_epoch !== this.cityEpoch) {
      this.advisorDrafts.clear();
      this.proposalState = "empty";
    }
    this.cityEpoch = frame.city_epoch;
    this.stateSeq = frame.state_seq;
    this.overlayRev = frame.overlay_rev;
    this.hud = structuredClone(frame.hud);
    for (const tile of frame.dirty_tiles) {
      this.tiles[tile.index] = structuredClone(tile);
    }
    const published = {
      ...(this.proposalState === "pending" ? { council_pending_id: 1 } : {}),
      ...frame,
      hud: this.buildHud(),
    };
    for (const listener of this.listeners) {
      listener(published);
    }
    return published;
  }

  async getFullSnapshot(): Promise<FullSnapshot> {
    return this.buildFullSnapshotSync();
  }

  async listMapPresets(): Promise<MapPresetInfo[]> {
    return structuredClone(MAP_PRESETS);
  }

  async newCity(request: NewCityRequest): Promise<NewCityResponse> {
    const cityName = normalizeCityName(request.city_name);
    assertMapPreset(request.map_id);
    this.cityName = cityName;
    this.mapId = request.map_id;
    this.cityEpoch = assertSafeInteger(this.cityEpoch + 1, "NewCityResponse.snapshot.city_epoch");
    this.proposalState = "empty";
    this.advisorDrafts.clear();
    this.stateSeq = 0;
    this.commandSeq = 0;
    this.overlayRev = 0;
    this.speed = "paused";
    this.hud = createInitialHud(DEFAULT_TREASURY_CENTS);
    this.tiles = createInitialTiles(this.mapId);
    this.nextOverride = null;
    this.inspection = null;
    this.buildingInspection = null;
    this.overlays.clear();
    this.savedStateSeq = 0;
    const snapshot = this.buildFullSnapshotSync();
    const frame: StateFrame = {
      city_epoch: snapshot.city_epoch,
      state_seq: 0,
      hud: structuredClone(snapshot.hud),
      dirty_tiles: structuredClone(snapshot.tiles),
      overlay_rev: 0,
    };
    this.emitFrame(frame);
    return { snapshot };
  }

  async inspectTile(index: number): Promise<TileInspection> {
    assertTileIndex(index);
    if (this.inspection?.index === index) return structuredClone(validateTileInspection(this.inspection));
    return { city_epoch: this.cityEpoch, state_seq: this.stateSeq, index, power: null, water: null };
  }

  async inspectBuilding(index: number): Promise<BuildingInspection | null> {
    assertTileIndex(index);
    if (this.buildingInspection?.index !== index) return null;
    return structuredClone(validateBuildingInspection(this.buildingInspection));
  }

  private setOverlay(layer: OverlayLayer, value: OverlaySnapshot | OverlayBytes | null): void {
    if (value === null) {
      this.overlays.delete(layer);
      return;
    }
    if (value instanceof ArrayBuffer || value instanceof Uint8Array || Array.isArray(value)) {
      this.overlays.set(layer, structuredClone(value));
      return;
    }
    if (!(value.cells instanceof Uint8Array)) throw new TypeError("图层 cells 必须是 Uint8Array");
    if (value.cells.length !== TILE_COUNT) throw new RangeError(`图层需要 ${TILE_COUNT} 格`);
    this.overlays.set(layer, mockOverlayPacket(value.city_epoch, value.state_seq, value.cells));
  }

  async getOverlay(layer: OverlayLayer): Promise<OverlaySnapshot> {
    assertOverlayLayer(layer);
    const packet = this.overlays.get(layer);
    return parseOverlay(packet === undefined
      ? mockOverlayPacket(this.cityEpoch, this.stateSeq)
      : structuredClone(packet));
  }

  async setSpeed(speed: SimSpeed): Promise<StateFrame> {
    this.speed = speed;
    this.hud.speed = speed;
    this.stateSeq += 1;
    return this.emitFrame({
      city_epoch: this.cityEpoch,
      state_seq: this.stateSeq,
      hud: this.hud,
      dirty_tiles: [],
      overlay_rev: this.overlayRev,
    });
  }

  private assertSlot(slot: string, allowAutosave: boolean): void {
    const manual = /^slot-[1-3]$/.test(slot);
    const autosave = /^auto-\d{6}$/.test(slot);
    if (!manual && !(allowAutosave && autosave)) {
      throwIpcError({ code: "invalid_argument", message: "存档槽位名称无效" });
    }
  }

  private buildSavedMockGame(seed: MockSaveSlotSeed = {}): SavedMockGame {
    const savedAtUnixMs = seed.savedAtUnixMs ?? Date.now();
    const revision = seed.revision ?? 1;
    assertSafeInteger(savedAtUnixMs, "SaveGameResponse.saved_at_unix_ms");
    assertSafeInteger(revision, "SaveGameResponse.revision");
    return {
      cityId: seed.cityId ?? this.cityId,
      cityName: this.cityName,
      mapId: this.mapId,
      displayVersion: seed.displayVersion ?? this.displayVersion,
      cityEpoch: this.cityEpoch,
      stateSeq: this.stateSeq,
      commandSeq: this.commandSeq,
      hud: this.buildHud(),
      tiles: structuredClone(this.tiles),
      overlays: [...this.overlays.entries()].map(([layer, value]) => [layer, structuredClone(value)]),
      revision,
      savedAtUnixMs,
    };
  }

  private injectSaveSlot(
    slot: string,
    seed: MockSaveSlotSeed | null | undefined,
    autosave: boolean,
  ): void {
    this.assertSlot(slot, true);
    if (autosave && !slot.startsWith("auto-")) {
      throwIpcError({ code: "invalid_argument", message: "自动存档槽位名称无效" });
    }
    if (seed === null) {
      this.saveSlots.delete(slot);
      return;
    }
    if (seed?.status === "corrupted") {
      this.saveSlots.set(slot, {
        kind: "corrupted",
        message: seed.message ?? "存档已损坏，无法读取",
      });
      return;
    }
    this.saveSlots.set(slot, this.buildSavedMockGame(seed));
  }

  private fallbackFor(excludeSlot: string): FallbackCandidate | null {
    const candidates = [...this.saveSlots.entries()]
      .filter(
        ([slot, value]) =>
          slot.startsWith("auto-") && slot !== excludeSlot && "savedAtUnixMs" in value,
      )
      .sort(([, left], [, right]) => {
        if (!("savedAtUnixMs" in left) || !("savedAtUnixMs" in right)) return 0;
        return right.savedAtUnixMs - left.savedAtUnixMs;
      });
    const [slot, value] = candidates[0] ?? [];
    if (!slot || !value || !("savedAtUnixMs" in value)) return null;
    return {
      slot,
      saved_at_unix_ms: value.savedAtUnixMs,
      tick: value.hud.tick,
      month: value.hud.month,
    };
  }

  private throwSlotLoadError(slot: string, error: IpcError): never {
    const payload: SlotLoadError = {
      code: error.code,
      message: error.message,
      fallback: this.fallbackFor(slot),
    };
    throw structuredClone(payload);
  }

  private async restoreSavedGame(slot: string, saved: SavedMockGame): Promise<LoadGameResponse> {
    this.cityId = saved.cityId;
    this.cityName = saved.cityName;
    this.mapId = saved.mapId;
    this.displayVersion = saved.displayVersion;
    this.cityEpoch = assertSafeInteger(this.cityEpoch + 1, "LoadGameResponse.snapshot.city_epoch");
    this.proposalState = "empty";
    this.advisorDrafts.clear();
    this.stateSeq = 0;
    this.commandSeq = saved.commandSeq;
    this.overlayRev = 0;
    this.hud = saved.hud;
    this.speed = this.hud.speed;
    this.tiles = saved.tiles;
    this.overlays = new Map(
      saved.overlays.map(([layer, value]) => {
        try {
          const parsed = parseOverlay(value);
          return [layer, mockOverlayPacket(this.cityEpoch, 0, parsed.cells)] as [
            OverlayLayer,
            OverlayBytes,
          ];
        } catch {
          return [layer, structuredClone(value)] as [OverlayLayer, OverlayBytes];
        }
      }),
    );
    this.inspection = null;
    this.buildingInspection = null;
    const snapshot = this.buildFullSnapshotSync();
    const frame: StateFrame = {
      city_epoch: this.cityEpoch,
      state_seq: 0,
      hud: structuredClone(snapshot.hud),
      dirty_tiles: structuredClone(snapshot.tiles),
      overlay_rev: 0,
    };
    this.emitFrame(frame);
    this.savedStateSeq = this.stateSeq;
    const response: LoadGameResponse = {
      slot,
      city_id: snapshot.city_id,
      revision: saved.revision,
      tick: snapshot.hud.tick,
      saved_at_unix_ms: saved.savedAtUnixMs,
      snapshot,
    };
    return validateLoadGameResponseSafeIntegers(response);
  }

  async saveGame(): Promise<SaveGameResponse> {
    return this.saveSlot(DEFAULT_SAVE_SLOT);
  }

  async saveSlot(slot: string): Promise<SaveGameResponse> {
    this.assertSlot(slot, false);
    if (this.saveError) throwIpcError(this.saveError);
    const savedAtUnixMs = Date.now();
    assertSafeInteger(savedAtUnixMs, "SaveGameResponse.saved_at_unix_ms");
    const previous = this.saveSlots.get(slot);
    const revision = previous && "revision" in previous ? previous.revision + 1 : 1;
    const saved = this.buildSavedMockGame({ revision, savedAtUnixMs });
    this.saveSlots.set(slot, saved);
    this.savedStateSeq = this.stateSeq;
    const response: SaveGameResponse = {
      slot,
      city_id: saved.cityId,
      revision,
      tick: saved.hud.tick,
      saved_at_unix_ms: savedAtUnixMs,
      city_epoch: saved.cityEpoch,
      state_seq: saved.stateSeq,
      hud: structuredClone(saved.hud),
    };
    return validateSaveGameResponseSafeIntegers(response);
  }

  async loadGame(): Promise<LoadGameResponse> {
    if (this.loadError) throwIpcError(this.loadError);
    return this.loadSlot(DEFAULT_SAVE_SLOT);
  }

  async loadSlot(slot: string): Promise<LoadGameResponse> {
    this.assertSlot(slot, true);
    if (this.loadError) this.throwSlotLoadError(slot, this.loadError);
    const entry = this.saveSlots.get(slot);
    if (!entry) {
      this.throwSlotLoadError(slot, { code: "save_not_found", message: "此槽位暂无存档" });
    }
    if (!("revision" in entry)) {
      this.throwSlotLoadError(slot, { code: "save_corrupted", message: entry.message });
    }
    return this.restoreSavedGame(slot, structuredClone(entry));
  }

  private emptySaveSlotInfo(slot: string): SaveSlotInfo {
    return {
      slot,
      status: "empty",
      exists: false,
      city_id: null,
      revision: null,
      tick: null,
      saved_at_unix_ms: null,
      schema_version: null,
      engine_rules_version: null,
      game_data_hash: null,
      error_code: null,
      message: null,
    };
  }

  private saveSlotInfo(slot: string): SaveSlotInfo {
    const override = this.saveSlotInfoOverrides.get(slot);
    if (override) return validateSaveSlotInfoSafeIntegers(structuredClone(override));
    const entry = this.saveSlots.get(slot);
    if (!entry) {
      return this.emptySaveSlotInfo(slot);
    }
    if (!("revision" in entry)) {
      return {
        slot,
        status: "corrupted",
        exists: true,
        city_id: null,
        revision: null,
        tick: null,
        saved_at_unix_ms: null,
        schema_version: null,
        engine_rules_version: null,
        game_data_hash: null,
        error_code: "save_corrupted",
        message: entry.message,
      };
    }
    const saved = entry;
    return {
      slot,
      status: "ready",
      exists: true,
      city_id: saved.cityId,
      revision: saved.revision,
      tick: saved.hud.tick,
      saved_at_unix_ms: saved.savedAtUnixMs,
      schema_version: 2,
      engine_rules_version: 5,
      game_data_hash: null,
      error_code: null,
      message: null,
    };
  }

  async getSaveSlotInfo(): Promise<SaveSlotInfo> {
    return validateSaveSlotInfoSafeIntegers(this.saveSlotInfo(DEFAULT_SAVE_SLOT));
  }

  async listSaveSlots(): Promise<SaveSlotList> {
    const autosaves = [...new Set([
      ...[...this.saveSlots.keys()].filter((slot) => slot.startsWith("auto-")),
      ...[...this.saveSlotInfoOverrides.keys()].filter((slot) => slot.startsWith("auto-")),
    ])].sort().reverse();
    const list: SaveSlotList = {
      manual_slots: ["slot-1", "slot-2", "slot-3"].map((slot) => this.saveSlotInfo(slot)),
      autosaves: autosaves.map((slot) => this.saveSlotInfo(slot)),
      has_unsaved_progress: await this.hasUnsavedProgress(),
      fallback: this.fallbackFor(""),
    };
    return validateSaveSlotListSafeIntegers(list);
  }

  async deleteSaveSlot(slot: string): Promise<DeleteSlotResponse> {
    this.assertSlot(slot, true);
    const deleted = this.saveSlots.delete(slot) || this.saveSlotInfoOverrides.delete(slot);
    return { slot, deleted };
  }

  async hasUnsavedProgress(): Promise<boolean> {
    return this.stateSeq !== this.savedStateSeq;
  }

  async subscribeState(onFrame: (frame: StateFrame) => void): Promise<Unsubscribe> {
    this.listeners.add(onFrame);
    return () => {
      this.listeners.delete(onFrame);
    };
  }

  async proposalStatus(): Promise<ProposalStatus> {
    const hasOpinion = this.proposalState !== "empty";
    const status: ProposalStatus = {
      city_epoch: this.cityEpoch,
      pending: this.proposalState === "pending" ? {
        proposal_id: 1, arrived_tick: 0, template_id: "city_festival",
        topic: "城市庆典", option_a: "举办全城庆典", option_b: "节省庆典开支",
        effects_a: [{ ...this.festivalBonuses.a }, { type: "TreasuryDelta", amount_yuan: -5000 }],
        effects_b: [{ type: "TreasuryDelta", amount_yuan: 3000 }, { ...this.festivalBonuses.b }],
      } : null,
      active_policies: hasOpinion && this.hud.tick < this.festivalPolicy.expires_at_tick
        ? [{ ...this.festivalPolicy }] : [],
      current_buzz: hasOpinion ? {
        tick: 300, headlines: [`${this.cityName}要办庆典了？`, "市民热议庆典预算"],
      } : null,
      buzz_history: hasOpinion ? [{
        tick: 0, headlines: ["新公园开门迎客", "居民盼增设夜间公交"],
      }] : [],
    };
    if (this.proposalStatusOverride?.epoch === this.cityEpoch) {
      const { pending, current_buzz } = this.proposalStatusOverride.value;
      if (pending !== undefined) status.pending = structuredClone(pending);
      if (current_buzz !== undefined) status.current_buzz = structuredClone(current_buzz);
    }
    return status;
  }

  async proposalResolve(...args: [number, "a" | "b"]): Promise<CommandResult> {
    assertProposalVote(args);
    if (this.proposalState !== "pending" || args[0] !== 1) {
      throw new RangeError("提案不存在或已处理");
    }
    const commandId = assertSafeInteger(this.commandSeq + 1, "CommandResult.command_id");
    const bonus = this.festivalBonuses[args[1]];
    this.festivalPolicy = {
      group: "happiness", value: bonus.delta, start_tick: this.hud.tick,
      expires_at_tick: this.hud.tick + bonus.months * 300, proposal_id: args[0],
    };
    this.proposalState = "resolved";
    if (this.proposalStatusOverride) delete this.proposalStatusOverride.value.pending;
    this.commandSeq = commandId;
    return {
      ok: true, command_id: commandId, city_epoch: this.cityEpoch, state_seq: this.stateSeq,
      accepted_tiles: [], rejected_tiles: [], total_cost_cents: 0, error: null,
    };
  }

  async advisorDiagnose(query: AdvisorQueryKind): Promise<AdvisorResponse> {
    const items = mockAdvisorItems(this.hud, this.advisorHighlights);
    const drafts: AdvisorDraft[] = [];
    const tick = this.hud.tick;
    for (const { action, rule_id } of items) {
      if (action?.patch.type !== "AdjustFinances") continue;
      const { taxes, budget } = action.patch;
      drafts.push({
        draft_id: this.lastDraftId + drafts.length + 1,
        city_epoch: this.cityEpoch,
        created_tick: tick,
        expires_at_tick: tick + ADVISOR_DRAFT_TICKS,
        rule_id,
        label: action.label,
        actions: { ...(taxes && { taxes }), ...(budget && { budget }) },
        status: "pending",
      });
    }
    const response = validateAdvisorResponse({
      city_epoch: this.cityEpoch,
      diagnosis: {
        mode: "local_rules", query, state_tick: tick, items,
        summary: items.map((item) => item.summary).join("。"),
      },
      drafts,
    });
    // 与 IPC 一样隔离返回值，调用方修改卡片不能改写已登记的目标。
    for (const draft of drafts) this.advisorDrafts.set(draft.draft_id, structuredClone(draft));
    this.lastDraftId += drafts.length;
    return response;
  }

  private draftPreview(draftId: number): AdvisorDraftPreview {
    assertDraftId(draftId);
    const draft = this.advisorDrafts.get(draftId);
    if (!draft || draft.city_epoch !== this.cityEpoch) {
      return { draft_id: draftId, status: "invalid", changes: [] };
    }
    if (draft.status === "pending" && this.hud.tick >= draft.expires_at_tick) {
      draft.status = "expired";
    }
    return {
      draft_id: draftId,
      status: draft.status,
      changes: mockDraftChanges(draft.actions, this.hud),
    };
  }

  async advisorPreviewDraft(draftId: number): Promise<AdvisorDraftPreview> {
    return this.draftPreview(draftId);
  }

  async advisorApplyDraft(draftId: number): Promise<AdvisorDraftResult> {
    const { status, changes } = this.draftPreview(draftId);
    if (status !== "pending") return { type: "Rejected", status };
    const changed = changes.some(({ before, after }) => before !== after);
    const commandId = assertSafeInteger(this.commandSeq + 1, "CommandResult.command_id");
    const seq = assertSafeInteger(this.stateSeq + Number(changed), "CommandResult.state_seq");
    // 检查和消费之间不 await，订阅者收到帧时草案也已消费。
    this.advisorDrafts.get(draftId)!.status = "applied";
    this.commandSeq = commandId;
    const command: CommandResult = {
      ok: true, command_id: commandId, city_epoch: this.cityEpoch, state_seq: seq,
      accepted_tiles: [], rejected_tiles: [], total_cost_cents: 0, error: null,
    };
    if (changed) {
      const hud = { ...this.hud };
      for (const { field, after } of changes) hud[field] = after;
      this.emitFrame({
        city_epoch: this.cityEpoch, state_seq: seq, hud, dirty_tiles: [], overlay_rev: this.overlayRev,
      });
    }
    return { type: "Applied", command };
  }

  async advisorIgnoreDraft(draftId: number): Promise<AdvisorDraftResult> {
    const { status } = this.draftPreview(draftId);
    if (status !== "pending") return { type: "Rejected", status };
    this.advisorDrafts.get(draftId)!.status = "ignored";
    return { type: "Ignored" };
  }

  async dispatch(command: SimCommand): Promise<CommandResult> {
    assertPlayerCommand(command);
    if (this.nextOverride !== null) {
      const override = this.nextOverride;
      this.nextOverride = null;
      return typeof override === "function"
        ? override(command, this.buildFullSnapshotSync())
        : override;
    }

    // 薄桩默认返回空预置结果，不计算扣款、不改地块、不推进状态帧
    this.commandSeq += 1;
    return {
      ok: true,
      command_id: this.commandSeq,
      city_epoch: this.cityEpoch,
      state_seq: this.stateSeq,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: null,
    };
  }
}
