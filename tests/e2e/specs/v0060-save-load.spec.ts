import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import { readdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { SimCommand } from "../../../packages/shared-protocol/src";
import { emitFrame, openApp } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const SAVE_DIR = process.env.SIMCITY_SAVE_DIR;

function savePath(): string | null {
  return SAVE_DIR ? join(SAVE_DIR, "slot-1.simsave") : null;
}

async function clearSaveFiles(): Promise<void> {
  if (!SAVE_DIR) return;
  let names: string[];
  try {
    names = await readdir(SAVE_DIR);
  } catch (error) {
    if (error && typeof error === "object" && "code" in error && error.code === "ENOENT") return;
    throw error;
  }
  await Promise.all(
    names
      .filter((name) =>
        name === "slot-1.simsave" ||
        (name.startsWith(".slot-1.simsave.") && name.endsWith(".tmp")),
      )
      .map((name) => rm(join(SAVE_DIR, name), { force: true })),
  );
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

async function openSelectedApp(page: Page): Promise<void> {
  if (RUN_REAL) await openRealApp(page);
  else await openApp(page);
}

async function getSnapshot(request: APIRequestContext): Promise<any> {
  const response = await request.get(`${KERNEL_API}/snapshot`);
  const body = await response.json();
  expect(response.ok(), JSON.stringify(body)).toBe(true);
  return body;
}

async function dispatchHttp(request: APIRequestContext, command: SimCommand): Promise<any> {
  const response = await request.post(`${KERNEL_API}/sim_dispatch`, { data: { command } });
  const body = await response.json();
  expect(response.ok(), JSON.stringify(body)).toBe(true);
  expect(body.result?.ok, JSON.stringify(body)).toBe(true);
  return body;
}

test.beforeEach(async ({ page, request }) => {
  if (RUN_REAL) {
    await clearSaveFiles();
    await resetCity(request);
  }
  await openSelectedApp(page);
});

test.afterEach(async ({ request }) => {
  if (RUN_REAL) await resetCity(request);
});

test("空槽显示暂无存档，保存后槽位可读取", async ({ page }) => {
  if (RUN_REAL && !SAVE_DIR) {
    test.skip(true, "未设置 SIMCITY_SAVE_DIR，无法保证磁盘槽位为空");
    return;
  }

  const summary = page.getByTestId("save-slot-summary");
  const load = page.getByTestId("btn-load-game");
  const save = page.getByTestId("btn-save-game");
  await expect(summary).toHaveText("暂无存档");
  await expect(load).toBeDisabled();
  await expect(save).toBeEnabled();

  await save.click();
  const feedback = page.getByTestId("save-feedback");
  await expect(feedback).toHaveAttribute("data-kind", "success");
  await expect(feedback).toContainText("保存成功");
  await expect(summary).not.toHaveText("暂无存档");
  await expect(load).toBeEnabled();

  const path = savePath();
  if (RUN_REAL && path) {
    const file = await readFile(path);
    expect(file.length).toBeGreaterThan(0);
  }
});

test("保存后修改城市，读取恢复并继续交互", async ({ page, request }) => {
  const save = page.getByTestId("btn-save-game");
  const load = page.getByTestId("btn-load-game");
  const treasury = page.getByTestId("hud-treasury");
  const date = page.getByTestId("hud-date");

  await expect(save).toBeEnabled();
  await save.click();
  await expect(page.getByTestId("save-feedback")).toContainText("保存成功");
  const savedTreasury = await treasury.innerText();
  const savedDate = await date.innerText();
  const savedSnapshot = RUN_REAL ? await getSnapshot(request) : null;

  if (RUN_REAL) {
    const changedIndex = 32 * 64 + 32;
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 32, y: 32 },
      end: { x: 32, y: 32 },
      bend: "horizontal_first",
    });
    await expect.poll(
      async () => (await getSnapshot(request)).tiles[changedIndex]?.occupancy,
      { timeout: 5_000 },
    ).toBe("road");
    const changedSnapshot = await getSnapshot(request);
    expect(changedSnapshot.hud.treasury_cents).not.toBe(savedSnapshot.hud.treasury_cents);
    expect(changedSnapshot.tiles[changedIndex]).not.toEqual(savedSnapshot.tiles[changedIndex]);
  } else {
    await emitFrame(page, {
      treasuryCents: 4_900_000,
      tick: 42,
      year: 2,
      month: 3,
      day: 4,
    });
    await expect(treasury).toHaveText("¥49,000");
    await expect(date).toHaveText("第 2 年 3 月 4 日");
  }

  await expect(treasury).not.toHaveText(savedTreasury);
  await expect(load).toBeEnabled();
  await load.click();
  const feedback = page.getByTestId("save-feedback");
  await expect(feedback).toHaveAttribute("data-kind", "success");
  await expect(feedback).toContainText("读取成功");
  await expect(treasury).toHaveText(savedTreasury);
  await expect(date).toHaveText(savedDate);

  if (RUN_REAL) {
    const loadedSnapshot = await getSnapshot(request);
    expect(loadedSnapshot.hud.treasury_cents).toBe(savedSnapshot.hud.treasury_cents);
    expect(loadedSnapshot.tiles[32 * 64 + 32]).toEqual(savedSnapshot.tiles[32 * 64 + 32]);
  }

  await page.getByTestId("speed-x1").click();
  await expect(page.getByTestId("speed-x1")).toHaveAttribute("data-active", "true");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("status-toast")).toHaveCount(0);
});

test("读取损坏存档显示错误且城市仍可保存", async ({ page }) => {
  if (RUN_REAL && !SAVE_DIR) {
    test.skip(true, "未设置 SIMCITY_SAVE_DIR，无法稳定制造并清理损坏磁盘槽位");
    return;
  }

  const save = page.getByTestId("btn-save-game");
  const load = page.getByTestId("btn-load-game");
  await save.click();
  await expect(page.getByTestId("save-feedback")).toContainText("保存成功");
  const treasuryBeforeFailure = await page.getByTestId("hud-treasury").innerText();

  if (RUN_REAL) {
    const path = savePath();
    if (!path) throw new Error("真内核损坏用例缺少存档路径");
    const bytes = Buffer.from(await readFile(path));
    expect(bytes.length).toBeGreaterThan(0);
    bytes[0] ^= 0xff;
    await writeFile(path, bytes);

    await page.reload();
    await expect(page.getByTestId("game-canvas")).toBeVisible();
    await expect(page.getByTestId("save-slot-summary")).toContainText("存档损坏");
  } else {
    await page.evaluate(() => {
      const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
      debug.mock.setSaveSlotInfo({
        slot: "slot-1",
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
        message: "存档已损坏，无法读取",
      });
      debug.mock.setLoadError({ code: "save_corrupted", message: "存档已损坏，无法读取" });
    });
    await save.click();
    await expect(page.getByTestId("save-feedback")).toContainText("保存成功");
    await expect(page.getByTestId("save-slot-summary")).toContainText("存档损坏");
  }

  await expect(load).toBeEnabled();
  await load.click();
  const feedback = page.getByTestId("save-feedback");
  await expect(feedback).toHaveAttribute("data-kind", "error");
  await expect(feedback).toContainText("读取失败");
  await expect(feedback).toContainText("存档已损坏");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("hud-treasury")).toHaveText(treasuryBeforeFailure);

  if (RUN_REAL) {
    const path = savePath();
    if (!path) throw new Error("真内核损坏用例缺少存档路径");
    const corruptedBytes = Buffer.from(await readFile(path));
    await save.click();
    await expect(feedback).toHaveAttribute("data-kind", "error");
    await expect(feedback).toContainText("保存失败");
    await expect(page.getByTestId("game-canvas")).toBeVisible();
    await expect(page.getByTestId("hud-treasury")).toHaveText(treasuryBeforeFailure);
    expect(await readFile(path)).toEqual(corruptedBytes);
    await rm(path, { force: true });
  } else {
    await page.evaluate(() => {
      const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
      debug.mock.setSaveError({ code: "save_corrupted", message: "存档已损坏，无法读取" });
    });
    await save.click();
    await expect(feedback).toHaveAttribute("data-kind", "error");
    await expect(feedback).toContainText("保存失败");
    await expect(page.getByTestId("game-canvas")).toBeVisible();
    await expect(page.getByTestId("hud-treasury")).toHaveText(treasuryBeforeFailure);
    await page.evaluate(() => {
      const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
      debug.mock.setSaveError(null);
      debug.mock.setSaveSlotInfo(null);
      debug.mock.setLoadError(null);
    });
  }
  await save.click();
  await expect(feedback).toHaveAttribute("data-kind", "success");
  await expect(feedback).toContainText("保存成功");
});

test("Mock 保存失败显示错误且城市不变", async ({ page }) => {
  test.skip(RUN_REAL, "保存失败注入仅由 MockSimBridge 提供");
  const save = page.getByTestId("btn-save-game");
  const before = await page.getByTestId("hud-treasury").innerText();
  await page.evaluate(() => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    debug.mock.setSaveError({ code: "save_io_error", message: "保存失败，请检查磁盘空间和文件权限" });
  });
  await save.click();
  const feedback = page.getByTestId("save-feedback");
  await expect(feedback).toHaveAttribute("data-kind", "error");
  await expect(feedback).toContainText("保存失败");
  await expect(page.getByTestId("hud-treasury")).toHaveText(before);
  await expect(save).toBeEnabled();
});
