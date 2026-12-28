import { expect, test, type APIRequestContext } from "@playwright/test";
import type { BuildingInspection, SimCommand } from "../../../packages/shared-protocol/src/generated";
import {
  buildingTile, canvasCenter, captureTileAt, emitFrame, getIpcStats, openApp, roadTile, tileIndex, zoneTile,
} from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const CENTER = "tool-ai-compute-center";
const FACTORY = "tool-ai-auto-factory";

async function resetCity(request: APIRequestContext) {
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪").toBe(true);
}

function monthRecord(month: number, ai_tax_cents: number) {
  return {
    year: 1, month, residential_tax_cents: 200, commercial_tax_cents: 0,
    industrial_tax_cents: 0, ai_tax_cents, road_upkeep_cents: 100, net_cents: 100 + ai_tax_cents,
  };
}

test.describe("新城与状态帧", () => {
  test.afterEach(async ({ request }) => {
    if (RUN_REAL) await resetCity(request);
  });

  test("未解锁条件直接可见，财政已有 AI 列，铺路帧无需额外查询", async ({ page, request }) => {
    if (RUN_REAL) {
      await resetCity(request);
      await page.goto("index.html?backend=http");
      await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
    } else {
      await openApp(page);
    }
    await expect(page.getByTestId("hud-population")).toHaveText("0");
    await expect(page.getByTestId("milestone-banner")).toHaveCount(0);
    for (const [id, population] of [[CENTER, 300], [FACTORY, 800]] as const) {
      const tool = page.getByTestId(id);
      await expect(tool).toBeDisabled();
      await expect(tool.getByText(`人口达到 ${population} 解锁`)).toBeVisible();
    }
    await page.getByTestId("finance-entry").click();
    await expect(page.getByTestId("finance-col-ai-tax")).toHaveText("AI 附加税");
    await page.getByTestId("finance-close").click();

    const before = await getIpcStats(page);
    expect(before.mode).toBe(RUN_REAL ? "http" : "mock");
    if (RUN_REAL) {
      const command: SimCommand = {
        type: "PlaceRoadPath", start: { x: 2, y: 1 }, end: { x: 2, y: 1 }, bend: "horizontal_first",
      };
      const response = await request.post(`${KERNEL_API}/sim_dispatch`, { data: { command } });
      expect(response.ok()).toBe(true);
      expect((await response.json()).result).toMatchObject({ ok: true, accepted_tiles: [66], rejected_tiles: [] });
    } else {
      await emitFrame(page, { tiles: [roadTile(66)] });
    }
    await expect(page.getByTestId("starter-step-1")).toHaveAttribute("data-done", "true");
    const after = await getIpcStats(page);
    expect(after.stateFrameCount).toBeGreaterThan(before.stateFrameCount);
    expect(after.invokeCount).toBe(before.invokeCount);
    expect(after.fullSnapshotCount).toBe(before.fullSnapshotCount);
    await expect(page.getByTestId(CENTER)).toBeDisabled();
    await expect(page.getByTestId(FACTORY)).toBeDisabled();
    await expect(page.getByTestId("milestone-banner")).toHaveCount(0);
  });
});

test.describe("Mock 里程碑与 AI 经营", () => {
  test.skip(RUN_REAL, "以下场景需要 Mock 注入指定的月结与就业数据");
  test.beforeEach(async ({ page }) => {
    await openApp(page);
  });

  test("同月跨档列出各档补贴，横幅不阻塞建造，关闭后同掩码不重弹", async ({ page }) => {
    const banner = page.getByTestId("milestone-banner");
    await emitFrame(page, { population: 300, milestoneMask: 3 });
    await expect(banner.getByRole("status")).toContainText("人口里程碑晋级");
    await expect(page.getByTestId("milestone-ms1")).toHaveText("MS1 · 人口 100 · 解锁「AI 市政顾问入口」 · 补贴 ¥1,000");
    await expect(page.getByTestId("milestone-ms2")).toHaveText("MS2 · 人口 300 · 解锁「算力中心」 · 补贴 ¥3,000");
    await expect(page.getByTestId(FACTORY)).toBeDisabled();
    await page.getByTestId(CENTER).click();
    await expect(page.getByTestId(CENTER)).toHaveAttribute("data-active", "true");
    await expect(banner).toBeVisible();
    await emitFrame(page, { population: 800, milestoneMask: 7 });
    await expect(page.getByTestId("milestone-ms3")).toHaveText("MS3 · 人口 800 · 解锁「AI 自动化工厂」 · 补贴 ¥5,000");
    await expect(page.getByTestId(FACTORY)).toBeEnabled();
    await emitFrame(page, { population: 1500, milestoneMask: 15 });
    await expect(page.getByTestId("milestone-ms4")).toHaveText("MS4 · 人口 1,500 · 城市称号「算力都市」 · 补贴 ¥10,000");
    await expect(banner.locator("p")).toHaveCount(4);
    await page.getByTestId("milestone-close").click();
    await expect(banner).toHaveCount(0);
    await emitFrame(page, { population: 299, milestoneMask: 15 });
    await expect(page.getByTestId("hud-population")).toHaveText("299");
    await expect(page.getByTestId(FACTORY)).toBeEnabled();
    await expect(banner).toHaveCount(0);
  });

  test("新城首份非零快照和读档只建立基线，后续仅提示新档位", async ({ page }) => {
    const before = await getIpcStats(page);
    const banner = page.getByTestId("milestone-banner");
    await emitFrame(page, { cityEpoch: before.lastCityEpoch + 1, population: 310, milestoneMask: 3 });
    await expect(page.getByTestId(CENTER)).toBeEnabled();
    expect((await getIpcStats(page)).fullSnapshotCount).toBeGreaterThan(before.fullSnapshotCount);
    await expect(banner).toHaveCount(0);
    await page.getByTestId("btn-save-game").click();
    await expect(page.getByTestId("save-feedback")).toContainText("保存成功");
    await emitFrame(page, { population: 800, milestoneMask: 7 });
    await expect(page.getByTestId("milestone-ms3")).toBeVisible();
    await page.getByTestId("btn-load-game").click();
    await expect(page.getByTestId("save-feedback")).toContainText("读取成功");
    await expect(page.getByTestId("hud-population")).toHaveText("310");
    await expect(page.getByTestId(FACTORY)).toBeDisabled();
    await expect(banner).toHaveCount(0);
    await emitFrame(page, { population: 801, milestoneMask: 7 });
    await expect(page.getByTestId("milestone-ms3")).toBeVisible();
    await expect(banner.locator("p")).toHaveCount(1);
  });

  test("月报按时间倒序显示满额、递减与停产的 AI 附加税", async ({ page }) => {
    await emitFrame(page, {
      month: 4,
      monthlyRecords: [monthRecord(1, 0), monthRecord(2, 105_000), monthRecord(3, 150_000)],
    });
    await page.getByTestId("finance-entry").click();
    const rows = page.getByTestId("finance-row");
    await expect(rows.getByTestId("finance-ai-tax")).toHaveText(["¥1,500", "¥1,050", "¥0"]);
  });

  test("同一检查器随就业帧更新，岗位富余时只提示替代压力", async ({ page }) => {
    const center = await canvasCenter(page);
    const index = tileIndex(await captureTileAt(page, center.x, center.y));
    await page.getByTestId("tool-inspect").click();
    const factory = { population: 1000, milestoneMask: 7, displacedJobs: 60, jobsAi: 10 };
    const tiles = [0, 1, 64, 65].map((offset) => ({
      ...buildingTile(index + offset, "ai_auto_factory"), building_id: 4097, is_anchor: offset === 0,
    }));
    // A 商业 200 + 工业 400 − 替代 60 + AI 10，劳动力 600。
    await emitFrame(page, { ...factory, tiles, jobsIndustrialRaw: 400, effectiveJobs: 550, unemploymentBp: 833 });
    await page.getByTestId("milestone-close").click();
    const stats = await getIpcStats(page);
    const building: BuildingInspection = {
      city_epoch: stats.lastCityEpoch, state_seq: stats.lastStateSeq, index, anchor_index: index,
      building_id: 4097, def_id: "ai_auto_factory", level: 1, abandoned: false,
      residents: 0, resident_capacity: 0, jobs: 10, job_capacity: 10, powered: true, watered: true,
      land_value: 50, pollution: 30, good_days: 0, bad_days: 0, recover_days: 0, satisfaction: null,
    };
    await page.evaluate((inspection) => {
      (window as Record<string, any>).__SIMCITY_DEBUG__.mock.setBuildingInspection(inspection);
    }, building);
    await page.mouse.click(center.x, center.y);
    const panel = page.getByTestId("building-inspector").getByTestId("inspector-employment");
    await expect(panel).toContainText("AI 岗位 10");
    await expect(panel).toContainText("原始 400 / 被替代 60 / 有效 550");
    await expect(panel).toContainText("失业率 8.3% · 替代压力 60");
    await expect(page.getByTestId("hud-unemployment")).toHaveText("8.3%");
    const before = await getIpcStats(page);

    // B 商业 300 + 工业 600 − 替代 60 + AI 10，仍有富余。
    await emitFrame(page, { ...factory, jobsIndustrialRaw: 600, effectiveJobs: 850, unemploymentBp: 0 });
    await expect(panel).toContainText("原始 600 / 被替代 60 / 有效 850");
    await expect(panel).toContainText("失业率 0.0% · 仅替代压力 60");
    await expect(page.getByTestId("hud-unemployment")).toHaveText("0.0%");
    expect((await getIpcStats(page)).invokeCount).toBe(before.invokeCount);
  });

  test("起步 5/5 后按已领取的里程碑展示下一个人口目标", async ({ page }) => {
    await emitFrame(page, {
      population: 210, milestoneMask: 1, month: 2, monthlyRecords: [monthRecord(1, 0)],
      tiles: [
        roadTile(66), buildingTile(0, "power_coal_s"), buildingTile(14, "water_tower_s"),
        zoneTile(11), zoneTile(12, 0, "commercial"), zoneTile(13, 0, "industrial"),
      ],
    });
    await expect(page.getByTestId("starter-progress")).toHaveText("5/5");
    await expect(page.getByTestId("starter-done")).toHaveText("起步完成");
    const target = page.getByTestId("starter-milestone");
    await expect(target).toContainText("下一里程碑 MS2 · 人口 300");
    await expect(target).toContainText("还差 90");
    await expect(target).toContainText("解锁「算力中心」");
    await emitFrame(page, { population: 300, milestoneMask: 1 });
    await expect(target).toContainText("等待月结");
    await emitFrame(page, { population: 300, milestoneMask: 3 });
    await expect(target).toContainText("下一里程碑 MS3 · 人口 800");
  });
});
