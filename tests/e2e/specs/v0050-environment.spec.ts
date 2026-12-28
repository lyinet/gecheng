import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import type {
  BuildingInspection,
  HudSnapshot,
  SimCommand,
  TileSnapshot,
} from "../../../packages/shared-protocol/src";
import { captureTileAt, canvasCenter, getIpcStats, openApp, tileIndex } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;

interface EnvironmentFrameOptions {
  hud?: Partial<HudSnapshot>;
  tiles?: TileSnapshot[];
  overlayRev?: number;
}

async function resetCity(request: APIRequestContext): Promise<void> {
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪：请先执行 pnpm dev:browser").toBe(true);
}

async function openRealApp(page: Page): Promise<void> {
  await page.goto("index.html?backend=http");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  await page.waitForFunction(() =>
    Boolean((window as unknown as Record<string, unknown>).__SIMCITY_DEBUG__),
  );
}

async function emitEnvironmentFrame(page: Page, options: EnvironmentFrameOptions = {}): Promise<void> {
  await page.evaluate((opts) => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    const stats = debug.getIpcStats();
    debug.mock.emitStateFrame({
      city_epoch: stats.lastCityEpoch || 1,
      state_seq: stats.lastStateSeq + 1,
      hud: {
        tick: 0,
        year: 1,
        month: 1,
        day: 1,
        speed: "paused",
        treasury_cents: 5_000_000,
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
        ...opts.hud,
      },
      dirty_tiles: opts.tiles ?? [],
      overlay_rev: opts.overlayRev ?? 0,
    });
  }, options);
}

async function presetParkCommand(page: Page): Promise<void> {
  await page.evaluate(() => {
    const w = window as Record<string, any>;
    const debug = w.__SIMCITY_DEBUG__;
    w.__capturedCommand = null;
    debug.mock.setNextCommandResult((command: SimCommand) => {
      w.__capturedCommand = command;
      const stats = debug.getIpcStats();
      const anchor = "anchor" in command ? command.anchor : { x: 0, y: 0 };
      return {
        ok: true,
        command_id: stats.dispatchCount,
        city_epoch: stats.lastCityEpoch,
        state_seq: stats.lastStateSeq,
        accepted_tiles: [anchor.y * 64 + anchor.x],
        rejected_tiles: [],
        total_cost_cents: 50_000,
        error: null,
      };
    });
  });
}

async function capturedCommand(page: Page): Promise<SimCommand | null> {
  return page.evaluate(() => (window as Record<string, any>).__capturedCommand);
}

async function dispatchHttp(request: APIRequestContext, command: SimCommand): Promise<any> {
  const response = await request.post(`${KERNEL_API}/sim_dispatch`, { data: { command } });
  const body = await response.json();
  expect(response.ok(), JSON.stringify(body)).toBe(true);
  expect(body.result?.ok, JSON.stringify(body)).toBe(true);
  return body;
}

async function placeParkInRealApp(page: Page): Promise<{
  center: { x: number; y: number };
  command: SimCommand;
  result: any;
}> {
  const center = await canvasCenter(page);
  await page.getByTestId("tool-park-small").click();
  const responsePromise = page.waitForResponse((response) =>
    response.url().includes("/api/sim_dispatch") && response.request().method() === "POST",
  );
  await page.mouse.click(center.x, center.y);
  const response = await responsePromise;
  const body = await response.json();
  return { center, command: response.request().postDataJSON().command, result: body.result };
}

async function setupRealResidentialBuilding(
  page: Page,
  request: APIRequestContext,
): Promise<{
  center: { x: number; y: number };
  index: number;
  inspection: BuildingInspection;
}> {
  const center = await canvasCenter(page);
  await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "true");
  const responsePromise = page.waitForResponse((response) =>
    response.url().includes("/api/sim_dispatch") && response.request().method() === "POST",
  );
  await page.mouse.click(center.x, center.y);
  const roadResponse = await responsePromise;
  const roadBody = await roadResponse.json();
  expect(roadBody.result.ok, JSON.stringify(roadBody)).toBe(true);
  const index = roadBody.result.accepted_tiles[0] as number;
  const target = { x: index % 64, y: Math.floor(index / 64) };

  await dispatchHttp(request, {
    type: "BulldozeRect",
    start: target,
    end: target,
  });
  await dispatchHttp(request, {
    type: "PlaceBuilding",
    def_id: "power_coal_s",
    anchor: { x: target.x - 2, y: target.y },
    rotation: 0,
  });
  await dispatchHttp(request, {
    type: "PlaceBuilding",
    def_id: "water_tower_s",
    anchor: { x: target.x + 2, y: target.y },
    rotation: 0,
  });
  await dispatchHttp(request, {
    type: "PlaceRoadPath",
    start: { x: target.x, y: target.y + 1 },
    end: { x: target.x + 2, y: target.y + 1 },
    bend: "horizontal_first",
  });
  await dispatchHttp(request, {
    type: "PlaceZoneRect",
    zone: "residential",
    start: target,
    end: target,
  });
  await request.post(`${KERNEL_API}/sim_set_speed`, { data: { speed: "x4" } });
  await expect.poll(async () => {
    const response = await request.get(`${KERNEL_API}/snapshot`);
    const snapshot = await response.json();
    return snapshot.hud.happiness_avg;
  }, { timeout: 15_000, intervals: [250, 500] }).not.toBeNull();
  await request.post(`${KERNEL_API}/sim_set_speed`, { data: { speed: "paused" } });

  const inspectionResponse = await request.post(`${KERNEL_API}/sim_inspect_building`, {
    data: { index },
  });
  const inspection = await inspectionResponse.json() as BuildingInspection;
  expect(inspectionResponse.ok(), JSON.stringify(inspection)).toBe(true);
  expect(inspection).not.toBeNull();
  return { center, index, inspection };
}

async function setMockBuildingInspection(page: Page, index: number): Promise<void> {
  await page.evaluate((buildingIndex) => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    const stats = debug.getIpcStats();
    debug.mock.setBuildingInspection({
      city_epoch: stats.lastCityEpoch,
      state_seq: stats.lastStateSeq,
      index: buildingIndex,
      building_id: 9001,
      anchor_index: buildingIndex,
      def_id: "res_lv1",
      level: 1,
      abandoned: false,
      residents: 8,
      resident_capacity: 10,
      jobs: 0,
      job_capacity: 0,
      powered: true,
      watered: true,
      land_value: 72,
      pollution: 13,
      good_days: 7,
      bad_days: 2,
      recover_days: 3,
      satisfaction: {
        tax: 11,
        utilities: 22,
        pollution: -3,
        employment: 44,
        park: 5,
        policy: 6,
        total: 85,
      },
    });
  }, index);
}

async function expectBuildingDetails(
  page: Page,
  inspection: BuildingInspection,
): Promise<void> {
  if (!inspection.satisfaction) throw new Error("建筑检查结果缺少满意度分解");
  const satisfaction = inspection.satisfaction;
  const inspector = page.getByTestId("building-inspector");
  await expect(inspector).toBeVisible();
  await expect(inspector.getByText(`Lv${inspection.level}`, { exact: true })).toBeVisible();
  await expect(inspector).toContainText(`地价${inspection.land_value}`);
  await expect(inspector).toContainText(`污染${inspection.pollution}`);
  await expect(inspector).toContainText(
    `连续达标 ${inspection.good_days} 天 · 不良 ${inspection.bad_days} 天 · 恢复 ${inspection.recover_days} 天`,
  );
  expect(await inspector.locator("dl.building-scores > div").evaluateAll((rows) =>
    rows.map((row) => [row.querySelector("dt")?.textContent, row.querySelector("dd")?.textContent]),
  )).toEqual([
    ["税率", satisfaction.tax > 0 ? `+${satisfaction.tax}` : String(satisfaction.tax)],
    ["水电", satisfaction.utilities > 0 ? `+${satisfaction.utilities}` : String(satisfaction.utilities)],
    ["污染", satisfaction.pollution > 0 ? `+${satisfaction.pollution}` : String(satisfaction.pollution)],
    ["就业", satisfaction.employment > 0 ? `+${satisfaction.employment}` : String(satisfaction.employment)],
    ["公园", satisfaction.park > 0 ? `+${satisfaction.park}` : String(satisfaction.park)],
    ["政策", satisfaction.policy > 0 ? `+${satisfaction.policy}` : String(satisfaction.policy)],
  ]);
  await expect(inspector.locator("h3")).toHaveText(
    `满意度 · 总分 ${satisfaction.total} / 100`,
  );
}

test.beforeEach(async ({ page, request }) => {
  if (RUN_REAL) {
    await resetCity(request);
    await openRealApp(page);
  } else {
    await openApp(page);
  }
});

test.afterEach(async ({ request }) => {
  if (RUN_REAL) await resetCity(request);
});

test("街心小公园工具发送 park_small 放置指令", async ({ page }) => {
  if (RUN_REAL) {
    const { command, result } = await placeParkInRealApp(page);
    expect(command).toEqual({
      type: "PlaceBuilding",
      def_id: "park_small",
      anchor: expect.objectContaining({ x: expect.any(Number), y: expect.any(Number) }),
      rotation: 0,
    });
    expect(result).toMatchObject({ ok: true, accepted_tiles: [expect.any(Number)] });
    await expect(page.getByTestId("status-toast")).toContainText("街心公园");
    return;
  }

  await page.getByTestId("tool-park-small").click();
  await expect(page.getByTestId("tool-park-small")).toHaveAttribute("data-active", "true");
  await presetParkCommand(page);
  const center = await canvasCenter(page);
  await page.mouse.click(center.x, center.y);
  await page.waitForFunction(() => Boolean((window as Record<string, any>).__capturedCommand));
  expect(await capturedCommand(page)).toEqual({
    type: "PlaceBuilding",
    def_id: "park_small",
    anchor: expect.objectContaining({ x: expect.any(Number), y: expect.any(Number) }),
    rotation: 0,
  });
});

test("污染与地价图层切换后显示对应图例", async ({ page }) => {
  const pollution = page.getByTestId("toggle-pollution-overlay");
  const landValue = page.getByTestId("toggle-land-value-overlay");
  const legend = page.getByTestId("overlay-legend");

  await pollution.click();
  await expect(pollution).toHaveAttribute("aria-pressed", "true");
  await expect(legend).toBeVisible();
  await expect(legend).toHaveAttribute("data-layer", "pollution");
  await landValue.click();
  await expect(landValue).toHaveAttribute("aria-pressed", "true");
  await expect(pollution).toHaveAttribute("aria-pressed", "false");
  await expect(legend).toBeVisible();
  await expect(legend).toHaveAttribute("data-layer", "land_value");
  await expect(legend).toContainText("地价低 0");
  await expect(legend).toContainText("100 地价高");
  if (!RUN_REAL) {
    await expect.poll(async () => (await getIpcStats(page) as any).pollutionOverlayCount).toBe(1);
    await expect.poll(async () => (await getIpcStats(page) as any).landValueOverlayCount).toBe(1);
  }
});

test("建筑检查器显示等级、环境、转换计数和六项满意度分解", async ({ page, request }) => {
  if (RUN_REAL) {
    const setup = await setupRealResidentialBuilding(page, request);
    await page.getByTestId("tool-inspect").click();
    await page.mouse.click(setup.center.x, setup.center.y);
    await expectBuildingDetails(page, setup.inspection);
    return;
  }

  await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "true");
  const center = await canvasCenter(page);
  const coord = await captureTileAt(page, center.x, center.y);
  await page.getByTestId("tool-inspect").click();
  const index = tileIndex(coord);
  const tile: TileSnapshot = {
    index,
    terrain: "plain",
    occupancy: "building",
    zone: "residential",
    def_id: "res_lv1",
    level: 1,
    building_id: 9001,
    is_anchor: true,
    road_mask: 0,
    flags: 0,
    rotation: 0,
  };
  await emitEnvironmentFrame(page, { tiles: [tile] });
  await setMockBuildingInspection(page, index);
  await page.mouse.click(center.x, center.y);
  await expectBuildingDetails(page, {
    city_epoch: 1,
    state_seq: 1,
    index,
    building_id: 9001,
    anchor_index: index,
    def_id: "res_lv1",
    level: 1,
    abandoned: false,
    residents: 8,
    resident_capacity: 10,
    jobs: 0,
    job_capacity: 0,
    powered: true,
    watered: true,
    land_value: 72,
    pollution: 13,
    good_days: 7,
    bad_days: 2,
    recover_days: 3,
    satisfaction: { tax: 11, utilities: 22, pollution: -3, employment: 44, park: 5, policy: 6, total: 85 },
  });
});

test("顶栏满意度在空城显示暂无居民，有居民时显示数值", async ({ page, request }) => {
  const happiness = page.getByTestId("hud-happiness");
  await expect(happiness).toHaveText("暂无居民");

  if (RUN_REAL) {
    const setup = await setupRealResidentialBuilding(page, request);
    const snapshotResponse = await request.get(`${KERNEL_API}/snapshot`);
    const snapshot = await snapshotResponse.json();
    expect(snapshot.hud.happiness_avg).toEqual(expect.any(Number));
    await expect(happiness).toHaveText(`${snapshot.hud.happiness_avg} / 100`);
    expect(setup.inspection.residents).toBeGreaterThan(0);
    return;
  }

  await emitEnvironmentFrame(page, { hud: { population: 8, happiness_avg: 73 } });
  await expect(happiness).toHaveText("73 / 100");
});
