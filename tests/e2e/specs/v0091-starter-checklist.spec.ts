import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import type { SimCommand } from "../../../packages/shared-protocol/src/generated";
import { buildingTile, emitFrame, getIpcStats, roadTile, zoneTile } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const APP_URL = RUN_REAL ? "index.html?backend=http" : "index.html?e2e=1";

async function resetCity(request: APIRequestContext) {
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪").toBe(true);
}

test.beforeEach(async ({ page, request }) => {
  if (RUN_REAL) await resetCity(request);
  // 每条用例有独立的页面会话。只在第一次导航时清理，刷新时保留玩家设置。
  await page.addInitScript(() => {
    if (sessionStorage.getItem("e2e.starterInitialized")) return;
    localStorage.removeItem("gecheng.starterChecklist.skipped");
    localStorage.removeItem("gecheng.starterChecklist.collapsed");
    sessionStorage.setItem("e2e.starterInitialized", "1");
  });
});

test.afterEach(async ({ request }) => {
  if (RUN_REAL) await resetCity(request);
});

async function openGame(page: Page) {
  await page.goto(APP_URL);
  await expect(page.getByTestId("starter-progress")).toHaveText("0/5");
}

async function createCity(page: Page, name: string) {
  await page.getByTestId("btn-lobby-new").click();
  await page.getByTestId("lobby-city-name").fill(name);
  await page.getByTestId("btn-lobby-create").click();
  await expect(page.getByTestId("launch-lobby")).toHaveCount(0);
  await expect(page.getByTestId("hud-city-name")).toHaveText(name);
}

async function visibleBox(page: Page, testId: string) {
  const locator = page.getByTestId(testId);
  await expect(locator).toBeVisible();
  const box = await locator.boundingBox();
  if (!box) throw new Error(`无法获取 ${testId} 的位置`);
  return box;
}

type Box = Awaited<ReturnType<typeof visibleBox>>;

function areDisjoint(a: Box, b: Box): boolean {
  return a.x + a.width <= b.x || b.x + b.width <= a.x
    || a.y + a.height <= b.y || b.y + b.height <= a.y;
}

test("大厅隐藏清单，新城从 0/5 开始，清单避开图层窄条与图例", async ({ page }) => {
  await page.goto(`${APP_URL}&lobby=1`);
  await expect(page.getByTestId("launch-lobby")).toBeVisible();
  await expect(page.getByTestId("btn-lobby-new")).toBeEnabled();
  await expect(page.getByTestId("starter-checklist")).toHaveCount(0);

  await createCity(page, "起步城");
  await expect(page.getByTestId("starter-progress")).toHaveText("0/5");
  for (let step = 1; step <= 5; step++) {
    const item = page.getByTestId(`starter-step-${step}`);
    await expect(item).toBeVisible();
    await expect(item).toHaveAttribute("data-done", "false");
  }

  const strip = await visibleBox(page, "overlay-strip");
  const initial = await visibleBox(page, "starter-checklist");
  expect(areDisjoint(initial, strip), "起步清单与图层窄条重叠").toBe(true);

  const power = page.getByTestId("toggle-power-overlay");
  await power.click();
  const legend = await visibleBox(page, "overlay-legend");
  const shifted = await visibleBox(page, "starter-checklist");
  expect(shifted.y).toBeGreaterThan(initial.y);
  expect(areDisjoint(shifted, legend), "起步清单与电力图例重叠").toBe(true);
  await power.click();
  await expect(page.getByTestId("overlay-legend")).toHaveCount(0);
  expect((await visibleBox(page, "starter-checklist")).y).toBe(initial.y);
});

test("收起和展开清单后刷新，列表与按钮状态保持一致", async ({ page }) => {
  await openGame(page);
  const toggle = page.getByTestId("starter-toggle");
  const checkCollapsed = async (collapsed: boolean) => {
    await expect(page.getByTestId("starter-checklist")).toHaveAttribute("data-collapsed", String(collapsed));
    await expect(toggle).toHaveAttribute("aria-expanded", String(!collapsed));
    await expect(page.locator("#starter-steps")).toBeVisible({ visible: !collapsed });
  };

  for (const collapsed of [true, false]) {
    await toggle.click();
    await checkCollapsed(collapsed);
    await page.reload();
    await checkCollapsed(collapsed);
  }
});

async function dispatch(request: APIRequestContext, command: SimCommand): Promise<number> {
  const response = await request.post(`${KERNEL_API}/sim_dispatch`, { data: { command } });
  expect(response.ok(), command.type).toBe(true);
  const { result } = await response.json();
  expect(result, command.type).toMatchObject({ ok: true, rejected_tiles: [] });
  return result.state_seq;
}

test("铺路、建水电和划区实时打勾，Mock 继续验证人口与月度盈利", async ({ page, request }) => {
  await openGame(page);
  const checkStep = async (step: number) => {
    await expect(page.getByTestId(`starter-step-${step}`)).toHaveAttribute("data-done", "true");
    await expect(page.getByTestId("starter-progress")).toHaveText(`${step}/5`);
  };

  if (RUN_REAL) {
    await dispatch(request, {
      type: "PlaceRoadPath", start: { x: 2, y: 1 }, end: { x: 14, y: 1 }, bend: "horizontal_first",
    });
  } else {
    await emitFrame(page, { tiles: [roadTile(66)] });
  }
  await checkStep(1);

  if (RUN_REAL) {
    await dispatch(request, {
      type: "PlaceBuilding", def_id: "power_coal_s", anchor: { x: 0, y: 0 }, rotation: 0,
    });
    await dispatch(request, {
      type: "PlaceBuilding", def_id: "water_tower_s", anchor: { x: 14, y: 0 }, rotation: 0,
    });
  } else {
    await emitFrame(page, { tiles: [buildingTile(0, "power_coal_s"), buildingTile(14, "water_tower_s")] });
  }
  await checkStep(2);

  // 三类区划均在道路北侧，避开电站和水塔的占地。
  const zones = ["residential", "commercial", "industrial"] as const;
  if (RUN_REAL) {
    for (const [offset, zone] of zones.entries()) {
      const tile = { x: 11 + offset, y: 0 };
      const seq = await dispatch(request, { type: "PlaceZoneRect", zone, start: tile, end: tile });
      if (offset < zones.length - 1) {
        // 等页面收到本次划区帧，避免用上一帧的 2/5 误判。
        await expect.poll(async () => (await getIpcStats(page)).lastStateSeq).toBe(seq);
        await expect(page.getByTestId("starter-step-3")).toHaveAttribute("data-done", "false");
        await expect(page.getByTestId("starter-progress")).toHaveText("2/5");
      }
    }
  } else {
    await emitFrame(page, { tiles: zones.map((zone, offset) => zoneTile(11 + offset, 0, zone)), population: 100 });
  }
  await checkStep(3);
  if (RUN_REAL) return;

  await expect(page.getByTestId("starter-step-4")).toHaveAttribute("data-done", "false");
  await emitFrame(page, { population: 101 });
  await checkStep(4);
  await expect(page.getByTestId("starter-done")).toHaveCount(0);
  await emitFrame(page, {
    population: 101,
    month: 2,
    monthlyRecords: [{
      year: 1, month: 1, residential_tax_cents: 200, commercial_tax_cents: 0,
      industrial_tax_cents: 0, road_upkeep_cents: 100, net_cents: 100,
    }],
  });
  await checkStep(5);
  await expect(page.getByTestId("starter-done")).toHaveText("起步完成");
});

test("跳过后清单立即消失，刷新并新建城市后仍保持隐藏", async ({ page }) => {
  await openGame(page);
  const checklist = page.getByTestId("starter-checklist");
  await page.getByTestId("starter-skip").click();
  await expect(checklist).toHaveCount(0);

  await page.reload();
  // 等首份城市快照渲染完再断言，避免在清单尚未挂载时误通过。
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  await expect(page.getByTestId("launch-lobby")).toHaveCount(0);
  await expect(checklist).toHaveCount(0);
  await page.getByTestId("btn-open-lobby").click();
  await createCity(page, "第二城");
  await expect(checklist).toHaveCount(0);
});
