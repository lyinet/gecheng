import { expect, type Page } from "@playwright/test";
import type { HudSnapshot, MonthRecord, OverlayLayer, PowerInspection, WaterInspection } from "../../packages/shared-protocol/src";

/**
 * v0.0.0.2 浏览器用例共用工具。
 * 全部走 ?e2e=1 薄桩（D-T-16）：用例通过 setNextCommandResult 截获前端发出的指令，
 * 通过 emitStateFrame 注入快照；不在浏览器里验任何游戏规则。
 */

export interface CapturedCoord {
  x: number;
  y: number;
}

export interface IpcStats {
  mode: string;
  powerOverlayCount: number;
  waterOverlayCount: number;
  invokeCount: number;
  dispatchCount: number;
  fullSnapshotCount: number;
  stateFrameCount: number;
  resyncCount: number;
  lastStateSeq: number;
  lastCityEpoch: number;
}

/** 旧用例未提供 AI 附加税时，注入 HUD 前补零。 */
export type MonthRecordLike = Omit<MonthRecord, "ai_tax_cents"> & { ai_tax_cents?: number };

export interface TileLike {
  index: number;
  terrain: "plain" | "water" | "mountain";
  occupancy: "empty" | "road" | "power_line" | "zone" | "building";
  zone: "residential" | "commercial" | "industrial" | null;
  def_id: string | null;
  level: number;
  building_id: number | null;
  is_anchor: boolean;
  road_mask: number;
  flags: number;
  rotation: number;
}

export function plainTile(index: number): TileLike {
  return {
    index,
    terrain: "plain",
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

export function roadTile(index: number): TileLike {
  return {
    ...plainTile(index),
    occupancy: "road",
    def_id: "road_basic",
    level: 1,
    is_anchor: true,
  };
}

export function buildingTile(index: number, defId: string): TileLike {
  return {
    ...plainTile(index),
    occupancy: "building",
    def_id: defId,
    level: 1,
    is_anchor: true,
  };
}

/** 空区划格（v0.0.0.3 住宅；v0.0.1.0 起可指定商业/工业）。 */
export function zoneTile(
  index: number,
  flags = 0,
  zone: "residential" | "commercial" | "industrial" = "residential",
): TileLike {
  return {
    ...plainTile(index),
    occupancy: "zone",
    zone,
    flags,
  };
}

export function tileIndex(coord: CapturedCoord): number {
  return coord.y * 64 + coord.x;
}

export async function openApp(page: Page, query = "", expectedTreasury = "¥50,000"): Promise<void> {
  await page.goto(`index.html?e2e=1${query}`);
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("hud-treasury")).toHaveText(expectedTreasury);
  await page.waitForFunction(() =>
    Boolean((window as unknown as Record<string, unknown>).__SIMCITY_DEBUG__),
  );
}

export async function getIpcStats(page: Page): Promise<IpcStats> {
  return page.evaluate(() => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    return debug.getIpcStats();
  });
}

export async function canvasCenter(page: Page): Promise<CapturedCoord> {
  const box = await page.getByTestId("game-canvas").boundingBox();
  if (!box) throw new Error("画布不可见");
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** 点击一次并截获前端发出的指令（预置空结果，不改状态）。 */
export async function captureClickCommand(page: Page, x: number, y: number): Promise<any> {
  await page.evaluate(() => {
    const w = window as Record<string, any>;
    w.__capturedCommand = null;
    w.__SIMCITY_DEBUG__.mock.setNextCommandResult((cmd: any) => {
      w.__capturedCommand = cmd;
      return {
        ok: true,
        command_id: 1,
        city_epoch: 1,
        state_seq: 0,
        accepted_tiles: [],
        rejected_tiles: [],
        total_cost_cents: 0,
        error: null,
      };
    });
  });
  await page.mouse.click(x, y);
  await page.waitForFunction(() => Boolean((window as Record<string, any>).__capturedCommand));
  return page.evaluate(() => (window as Record<string, any>).__capturedCommand);
}

export async function captureTileAt(page: Page, x: number, y: number): Promise<CapturedCoord> {
  const cmd = await captureClickCommand(page, x, y);
  return { x: cmd.start.x, y: cmd.start.y };
}

/**
 * 按住左键从 from 拖到 to 再松手，截获前端发出的 1 条指令。
 * `during` 在松手前执行，用于断言预览与零 IPC。
 */
export async function dragAndCapture(
  page: Page,
  from: CapturedCoord,
  to: CapturedCoord,
  options: { pressTab?: boolean; during?: () => Promise<void> } = {},
): Promise<any> {
  await page.evaluate(() => {
    const w = window as Record<string, any>;
    w.__capturedCommand = null;
    w.__SIMCITY_DEBUG__.mock.setNextCommandResult((cmd: any) => {
      w.__capturedCommand = cmd;
      return {
        ok: true,
        command_id: 1,
        city_epoch: 1,
        state_seq: 0,
        accepted_tiles: [],
        rejected_tiles: [],
        total_cost_cents: 0,
        error: null,
      };
    });
  });
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 8 });
  if (options.pressTab) await page.keyboard.press("Tab");
  if (options.during) await options.during();
  await page.mouse.up();
  await page.waitForFunction(() => Boolean((window as Record<string, any>).__capturedCommand));
  return page.evaluate(() => (window as Record<string, any>).__capturedCommand);
}

/** 拖拽后不松手就取消，断言没有发出指令。 */
export async function dragAndCancel(
  page: Page,
  from: CapturedCoord,
  to: CapturedCoord,
  cancel: "escape" | "right-click",
): Promise<void> {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 8 });
  if (cancel === "escape") {
    await page.keyboard.press("Escape");
  } else {
    await page.mouse.down({ button: "right" });
    await page.mouse.up({ button: "right" });
  }
  await page.mouse.up();
}

async function setOverlay(page: Page, layer: OverlayLayer, entries: [number, number][]): Promise<void> {
  await page.evaluate(({ layer, entries }) => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    const { lastCityEpoch, lastStateSeq } = debug.getIpcStats();
    const cells = new Uint8Array(64 * 64);
    for (const [index, value] of entries) cells[index] = value;
    const snapshot = { city_epoch: lastCityEpoch, state_seq: lastStateSeq, cells };
    if (layer === "water") debug.mock.setWaterOverlay(snapshot);
    else debug.mock.setPowerOverlay(snapshot);
  }, { layer, entries });
}

export function setPowerOverlay(page: Page, entries: [number, number][]): Promise<void> {
  return setOverlay(page, "power", entries);
}

export function setWaterOverlay(page: Page, entries: [number, number][]): Promise<void> {
  return setOverlay(page, "water", entries);
}

export async function setTileInspection(
  page: Page, index: number, power: PowerInspection | null, water: WaterInspection | null = null,
): Promise<void> {
  await page.evaluate(({ index, power, water }) => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    const { lastCityEpoch, lastStateSeq } = debug.getIpcStats();
    debug.mock.setTileInspection({ city_epoch: lastCityEpoch, state_seq: lastStateSeq, index, power, water });
  }, { index, power, water });
}

const financeDefaults = {
  tax_r: 9,
  tax_c: 9,
  tax_i: 9,
  budget_power: 100,
  budget_water: 100,
  deficit_warning: false,
  is_bankrupt: false,
  emergency_aid_available: false,
  emergency_aid_claimed: false,
};

interface FrameOptions {
  cityEpoch?: number;
  milestoneMask?: number;
  treasuryCents?: number;
  tiles?: TileLike[];
  speed?: "paused" | "x1" | "x2" | "x4";
  population?: number;
  jobsIndustrialRaw?: number;
  displacedJobs?: number;
  jobsAi?: number;
  effectiveJobs?: number;
  tick?: number;
  year?: number;
  month?: number;
  day?: number;
  /** 顶栏「上月净收支」（分，v0.0.0.4）。 */
  lastMonthNetCents?: number;
  /** 财政抽屉的月度表（内核时间升序，v0.0.0.4）。 */
  monthlyRecords?: MonthRecordLike[];
  /** 顶栏失业率（万分比，v0.0.1.0）。 */
  unemploymentBp?: number;
  /** 顶栏 RCI 三项需求（−100..100，v0.0.1.0）。 */
  demandR?: number;
  demandC?: number;
  demandI?: number;
  powerSupply?: number;
  powerDemand?: number;
  powerOutage?: boolean;
  waterSupply?: number;
  waterDemand?: number;
  waterOutage?: boolean;
  overlayRev?: number;
  /** 按协议字段覆盖，薄桩不根据国库或月报推导预警和援助资格。 */
  finance?: Partial<typeof financeDefaults>;
}

function mockHud(opts: FrameOptions): HudSnapshot {
  return {
    ...financeDefaults,
    ...opts.finance,
    tick: opts.tick ?? 0,
    year: opts.year ?? 1,
    month: opts.month ?? 1,
    day: opts.day ?? 1,
    speed: opts.speed ?? "paused",
    treasury_cents: opts.treasuryCents ?? 5_000_000,
    last_month_net_cents: opts.lastMonthNetCents ?? 0,
    monthly_records: (opts.monthlyRecords ?? []).map((record) => ({ ai_tax_cents: 0, ...record })),
    population: opts.population ?? 0,
    jobs_industrial_raw: opts.jobsIndustrialRaw ?? 0,
    displaced_jobs: opts.displacedJobs ?? 0,
    jobs_ai: opts.jobsAi ?? 0,
    effective_jobs: opts.effectiveJobs ?? 0,
    unemployment_bp: opts.unemploymentBp ?? 0,
    happiness_avg: null,
    demand_r: opts.demandR ?? 0,
    demand_c: opts.demandC ?? 0,
    demand_i: opts.demandI ?? 0,
    power_supply: opts.powerSupply ?? 0,
    power_demand: opts.powerDemand ?? 0,
    power_outage: opts.powerOutage ?? false,
    water_supply: opts.waterSupply ?? 0,
    water_demand: opts.waterDemand ?? 0,
    water_outage: opts.waterOutage ?? false,
    alerts_count: 0,
    alerts: [],
    milestone_mask: opts.milestoneMask ?? 0,
    pending_proposals: 0,
    ai_mode: "local_rule",
  };
}

/** 注入一帧：国库、地块、人口、日期与倍速都可按需指定（v0.0.0.3 起）。 */
export async function emitFrame(page: Page, options: FrameOptions = {}): Promise<void> {
  await page.evaluate(({ hud, tiles, overlayRev, cityEpoch }) => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    const stats = debug.getIpcStats();
    debug.mock.emitStateFrame({
      city_epoch: cityEpoch ?? (stats.lastCityEpoch || 1),
      state_seq: stats.lastStateSeq + 1,
      hud,
      dirty_tiles: tiles ?? [],
      overlay_rev: overlayRev ?? 0,
    });
  }, { hud: mockHud(options), tiles: options.tiles, overlayRev: options.overlayRev, cityEpoch: options.cityEpoch });
}

/** 注入一帧拆除结果：国库、清空的地块、并让下一次 dispatch 返回预置返还结果。 */
export async function presetRefundOnNextDispatch(
  page: Page,
  options: {
    treasuryCents: number;
    refundCents: number;
    clearedTiles: TileLike[];
    finance?: FrameOptions["finance"];
  },
): Promise<void> {
  await page.evaluate((opts) => {
    const w = window as Record<string, any>;
    const debug = w.__SIMCITY_DEBUG__;
    debug.mock.setNextCommandResult((cmd: any) => {
      w.__capturedCommand = cmd;
      const stats = debug.getIpcStats();
      debug.mock.emitStateFrame({
        city_epoch: stats.lastCityEpoch || 1,
        state_seq: stats.lastStateSeq + 1,
        hud: opts.hud,
        dirty_tiles: opts.clearedTiles,
        overlay_rev: 0,
      });
      return {
        ok: true,
        command_id: 1,
        city_epoch: stats.lastCityEpoch || 1,
        state_seq: stats.lastStateSeq + 1,
        accepted_tiles: opts.clearedTiles.map((tile) => tile.index),
        rejected_tiles: [],
        total_cost_cents: -opts.refundCents,
        error: null,
      };
    });
  }, { hud: mockHud(options), refundCents: options.refundCents, clearedTiles: options.clearedTiles });
}
