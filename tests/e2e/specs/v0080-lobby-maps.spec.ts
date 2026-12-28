import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import { readdir, rm } from "node:fs/promises";
import { join } from "node:path";
import { canvasCenter, emitFrame } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const SAVE_DIR = process.env.SIMCITY_SAVE_DIR;

async function clearSaveFiles(dir: string): Promise<void> {
  let names: string[];
  try {
    names = await readdir(dir);
  } catch (error) {
    if (error && typeof error === "object" && "code" in error && error.code === "ENOENT") return;
    throw error;
  }
  for (const name of names) {
    if (/^(slot-[123]|auto-.*)\.simsave$/.test(name) || name.endsWith(".tmp")) {
      await rm(join(dir, name), { force: true });
    }
  }
}

async function resetRealCity(request: APIRequestContext): Promise<void> {
  if (!RUN_REAL || !SAVE_DIR) return;
  await clearSaveFiles(SAVE_DIR);
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪").toBe(true);
}

test.skip(RUN_REAL && !SAVE_DIR, "真内核大厅验收需要设置 SIMCITY_SAVE_DIR");

test.beforeEach(async ({ page, request }) => {
  await resetRealCity(request);
  await page.goto(RUN_REAL ? "index.html?backend=http&lobby=1" : "index.html?e2e=1&lobby=1");
  await expect(page.getByTestId("launch-lobby")).toBeVisible();
  // 等待存档列表加载完成，避免把加载期间的整组禁用误判为无存档。
  await expect(page.getByTestId("btn-lobby-new")).toBeEnabled();
});

test.afterEach(async ({ request }) => {
  await resetRealCity(request);
});

async function createCity(page: Page, name: string, mapId: "coastal_plain" | "river_valley") {
  await page.getByTestId("btn-lobby-new").click();
  await page.getByTestId("lobby-city-name").fill(name);
  const card = page.getByTestId(`lobby-map-${mapId}`);
  await card.click();
  await expect(card).toHaveAttribute("aria-pressed", "true");

  await page.getByTestId("btn-lobby-create").click();
  await expect(page.getByTestId("launch-lobby")).toBeHidden({ timeout: 1_000 });
  await expect(page.getByTestId("hud-city-name")).toHaveText(name);
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  await expect(page.getByTestId("hud-date")).toHaveText("第 1 年 1 月 1 日");
}

async function selectRoad(page: Page) {
  const road = page.getByTestId("tool-road");
  if ((await road.getAttribute("data-active")) !== "true") await road.click();
  await expect(road).toHaveAttribute("data-active", "true");
}

async function zoomOut(page: Page) {
  const center = await canvasCenter(page);
  await page.mouse.move(center.x, center.y);
  await page.mouse.wheel(0, 800);
  // HTTP 模式下镜头平滑缩放，等视野稳定后再记录屏幕位置。
  await page.waitForTimeout(500);
}

async function locateTerrain(page: Page, terrain: "水域" | "山地") {
  await selectRoad(page);
  await zoomOut(page);
  const box = await page.getByTestId("game-canvas").boundingBox();
  if (!box) throw new Error("画布不可见");
  const step = box.height / 40;
  const center = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  // 等距视角下，横穿画布的扫描线可以同时经过地图的东西两侧。
  for (const row of [0, -4, 4]) {
    const y = center.y + row * step;
    for (let offset = step; offset < box.width / 2; offset += step) {
      for (const x of [center.x - offset, center.x + offset]) {
        await page.mouse.move(x, y);
        // 地图外没有提示，逐帧读取，避免等待不存在的元素。
        const summary = await page.evaluate(() => new Promise<string>((resolve) => {
          requestAnimationFrame(() => resolve(document.querySelector(".hover-pill")?.textContent ?? ""));
        }));
        if (summary.includes(`${terrain}不可建造`)) {
          const coord = /^\((\d+), (\d+)\)/.exec(summary);
          if (!coord) throw new Error(`地形提示缺少地块坐标：${summary}`);
          return { x, y, tileX: Number(coord[1]), summary };
        }
      }
    }
  }
  throw new Error(`缩小视野后未找到${terrain}地块`);
}

async function returnWithoutConfirmation(page: Page) {
  await page.getByTestId("btn-open-lobby").click();
  await expect(page.getByTestId("launch-lobby")).toBeVisible();
  await expect(page.getByTestId("lobby-return-confirm")).toBeHidden();
}

test("首次启动无存档，继续按钮禁用且只展示两张预设地图", async ({ page }) => {
  await expect(page.getByTestId("btn-lobby-continue")).toBeDisabled();
  await page.getByTestId("btn-lobby-new").click();
  await expect(page.getByTestId(/^lobby-map-/)).toHaveCount(2);
  await expect(page.getByTestId("lobby-map-coastal_plain")).toBeVisible();
  await expect(page.getByTestId("lobby-map-coastal_plain")).toHaveText("滨海平原");
  await expect(page.getByTestId("lobby-map-river_valley")).toBeVisible();
  await expect(page.getByTestId("lobby-map-river_valley")).toHaveText("河谷盆地");
  await expect(page.getByTestId("lobby-map-plain")).toHaveCount(0);
});

// 每种地形独立建城，确保真内核的拒绝提示来自本次点击。
for (const terrain of ["水域", "山地"] as const) {
  test(`河谷盆地一秒内建城，${terrain}不可铺路`, async ({ page }) => {
    await createCity(page, "海风城", "river_valley");
    const tile = await locateTerrain(page, terrain);
    if (!RUN_REAL) {
      await expect(page.locator(".hover-pill")).toContainText(`${terrain}不可建造`);
      return;
    }
    await page.mouse.click(tile.x, tile.y);
    await expect(page.getByTestId("status-toast")).toContainText("该地形不可铺设道路");
    await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  });
}

test("滨海平原建城后可见东侧水域", async ({ page }) => {
  await createCity(page, "滨海城", "coastal_plain");
  const water = await locateTerrain(page, "水域");
  expect(water.tileX).toBeGreaterThanOrEqual(50);
});

test("保存到 slot-1 后直接返回大厅，读档恢复城名与原地块地形", async ({ page }) => {
  await createCity(page, "溪谷城", "river_valley");
  const water = await locateTerrain(page, "水域");
  expect(water.tileX).toBeLessThan(16);
  await page.getByTestId("btn-save-slots").click();
  await page.getByTestId("btn-slot-save-slot-1").click();
  const feedback = page.getByTestId("save-slots-feedback");
  await expect(feedback).toHaveAttribute("data-kind", "success");
  await expect(feedback).toContainText("保存成功：slot-1");
  await returnWithoutConfirmation(page);

  // 切换到不同的地图，确保读档确实替换了当前城市。
  await createCity(page, "临海城", "coastal_plain");
  await returnWithoutConfirmation(page);
  await page.getByTestId("btn-lobby-slots").click();
  await page.getByTestId("btn-lobby-load-slot-1").click();
  await expect(page.getByTestId("launch-lobby")).toBeHidden();
  await expect(page.getByTestId("hud-city-name")).toHaveText("溪谷城");
  await selectRoad(page);
  await zoomOut(page);
  await page.mouse.move(water.x, water.y);
  await expect(page.locator(".hover-pill")).toHaveText(water.summary);
});

test("有未保存进度时返回大厅需确认，取消留在城市，确认进入大厅", async ({ page }) => {
  await createCity(page, "新路城", "coastal_plain");
  if (RUN_REAL) {
    await selectRoad(page);
    const center = await canvasCenter(page);
    await page.mouse.click(center.x, center.y);
    await expect(page.getByTestId("status-toast")).toContainText("已铺设道路");
    await expect(page.getByTestId("hud-treasury")).not.toHaveText("¥50,000");
  } else {
    // Mock 默认派发道路命令不会推进状态，注入一帧使 state_seq 超过新城基线。
    await emitFrame(page, { treasuryCents: 4_990_000, tick: 1 });
    await expect(page.getByTestId("hud-treasury")).toHaveText("¥49,900");
  }

  const open = page.getByTestId("btn-open-lobby");
  const confirm = page.getByTestId("lobby-return-confirm");
  await open.click();
  await expect(confirm).toBeVisible();
  await page.getByTestId("btn-lobby-return-cancel").click();
  await expect(confirm).toBeHidden();
  await expect(page.getByTestId("launch-lobby")).toBeHidden();
  await expect(page.getByTestId("hud-city-name")).toHaveText("新路城");

  await open.click();
  await expect(confirm).toBeVisible();
  await page.getByTestId("btn-lobby-return-confirm").click();
  await expect(page.getByTestId("launch-lobby")).toBeVisible();
  await expect(confirm).toBeHidden();
});
