import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import { readdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { SimCommand } from "../../../packages/shared-protocol/src";
import { emitFrame, openApp, roadTile } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const SAVE_DIR = process.env.SIMCITY_SAVE_DIR;
const MANUAL_SLOTS = ["slot-1", "slot-2", "slot-3"] as const;

type ExpectedCity = {
  treasuryCents: number;
  tick: number;
  date: string;
  roadIndexes: number[];
};

function savePath(slot: string): string | null {
  return SAVE_DIR ? join(SAVE_DIR, `${slot}.simsave`) : null;
}

function yuan(cents: number): string {
  return `¥${(cents / 100).toLocaleString("zh-CN")}`;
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
      .filter((name) => {
        const isManualSlot = MANUAL_SLOTS.some((slot) => name === `${slot}.simsave`);
        const isAutosave = name.startsWith("auto-") && name.endsWith(".simsave");
        return isManualSlot || isAutosave || name.endsWith(".tmp");
      })
      .map((name) => rm(join(SAVE_DIR, name), { force: true })),
  );
}

async function resetCity(request: APIRequestContext): Promise<void> {
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪：请先执行 pnpm dev:browser").toBe(true);
}

async function openRealApp(page: Page, expectedTreasury = "¥50,000"): Promise<void> {
  await page.goto("index.html?backend=http");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("hud-treasury")).toHaveText(expectedTreasury);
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

async function openSlotsPanel(page: Page): Promise<void> {
  const panel = page.getByTestId("save-slots-panel");
  if (!(await panel.isVisible())) await page.getByTestId("btn-save-slots").click();
  await expect(panel).toBeVisible();
  await expect(page.getByTestId("manual-slot-slot-1")).toBeVisible();
}

async function refreshSlotsPanel(page: Page): Promise<void> {
  await page.getByTestId("btn-save-slots").click();
  await expect(page.getByTestId("save-slots-panel")).toHaveCount(0);
  await openSlotsPanel(page);
}

async function saveToEmptySlot(page: Page, slot: string): Promise<void> {
  await page.getByTestId(`btn-slot-save-${slot}`).click();
  await expect(page.getByTestId("save-slots-feedback")).toHaveAttribute("data-kind", "success");
  await expect(page.getByTestId("save-slots-feedback")).toContainText(`保存成功：${slot}`);
}

async function setMockCity(page: Page, city: ExpectedCity): Promise<void> {
  const [, year, month, day] = city.date.match(/第 (\d+) 年 (\d+) 月 (\d+) 日/) ?? [];
  await emitFrame(page, {
    treasuryCents: city.treasuryCents,
    tick: city.tick,
    year: Number(year),
    month: Number(month),
    day: Number(day),
    tiles: city.roadIndexes.map((index) => roadTile(index)),
  });
}

async function assertCity(page: Page, request: APIRequestContext, city: ExpectedCity): Promise<void> {
  await expect(page.getByTestId("hud-treasury")).toHaveText(yuan(city.treasuryCents));
  if (RUN_REAL) {
    const snapshot = await getSnapshot(request);
    expect(snapshot.hud.treasury_cents).toBe(city.treasuryCents);
    for (const index of city.roadIndexes) expect(snapshot.tiles[index]?.occupancy).toBe("road");
  } else {
    await expect(page.getByTestId("hud-date")).toHaveText(city.date);
  }
  await expect(page.getByTestId("game-canvas")).toBeVisible();
}

async function skipRealWithoutSaveDir(): Promise<boolean> {
  if (RUN_REAL && !SAVE_DIR) {
    test.skip(true, "真内核多槽位验收需要设置 SIMCITY_SAVE_DIR");
    return true;
  }
  return false;
}

async function truncateManualSlot(slot: string): Promise<void> {
  const path = savePath(slot);
  if (!path) throw new Error("真内核损坏用例缺少存档路径");
  const bytes = Buffer.from(await readFile(path));
  expect(bytes.length).toBeGreaterThan(0);
  await writeFile(path, bytes.subarray(0, Math.max(1, Math.floor(bytes.length / 2))));
}

async function setMockCorruptedSlot(page: Page, withFallback: boolean): Promise<void> {
  await page.evaluate(({ withFallback }) => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    if (withFallback) {
      debug.mock.setAutosave("auto-000001");
    }
    debug.mock.setCorruptedSaveSlot("slot-1");
  }, { withFallback });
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

test("三个手动槽独立保存、覆盖确认、读取和删除确认", async ({ page, request }) => {
  if (await skipRealWithoutSaveDir()) return;
  await openSlotsPanel(page);

  const first: ExpectedCity = {
    treasuryCents: 4_990_000,
    tick: 11,
    date: "第 1 年 1 月 12 日",
    roadIndexes: [10 * 64 + 10],
  };
  const second: ExpectedCity = {
    treasuryCents: 4_970_000,
    tick: 22,
    date: "第 1 年 1 月 23 日",
    roadIndexes: [10 * 64 + 10, 20 * 64 + 20],
  };
  const third: ExpectedCity = {
    treasuryCents: 4_940_000,
    tick: 33,
    date: "第 1 年 2 月 4 日",
    roadIndexes: [10 * 64 + 10, 20 * 64 + 20, 30 * 64 + 30],
  };
  const overwritten: ExpectedCity = {
    treasuryCents: 4_900_000,
    tick: 44,
    date: "第 1 年 2 月 15 日",
    roadIndexes: [10 * 64 + 10, 20 * 64 + 20, 30 * 64 + 30, 40 * 64 + 40],
  };

  if (RUN_REAL) {
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 10, y: 10 },
      end: { x: 10, y: 10 },
      bend: "horizontal_first",
    });
    const snapshot = await getSnapshot(request);
    first.treasuryCents = snapshot.hud.treasury_cents;
    first.tick = snapshot.hud.tick;
  } else {
    await setMockCity(page, first);
  }
  await saveToEmptySlot(page, "slot-1");

  if (RUN_REAL) {
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 20, y: 20 },
      end: { x: 20, y: 20 },
      bend: "horizontal_first",
    });
    const snapshot = await getSnapshot(request);
    second.treasuryCents = snapshot.hud.treasury_cents;
    second.tick = snapshot.hud.tick;
  } else {
    await setMockCity(page, second);
  }
  await saveToEmptySlot(page, "slot-2");

  if (RUN_REAL) {
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 30, y: 30 },
      end: { x: 30, y: 30 },
      bend: "horizontal_first",
    });
    const snapshot = await getSnapshot(request);
    third.treasuryCents = snapshot.hud.treasury_cents;
    third.tick = snapshot.hud.tick;
  } else {
    await setMockCity(page, third);
  }
  await saveToEmptySlot(page, "slot-3");

  if (RUN_REAL) {
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 40, y: 40 },
      end: { x: 40, y: 40 },
      bend: "horizontal_first",
    });
    const snapshot = await getSnapshot(request);
    overwritten.treasuryCents = snapshot.hud.treasury_cents;
    overwritten.tick = snapshot.hud.tick;
  } else {
    await setMockCity(page, overwritten);
  }
  await page.getByTestId("btn-slot-save-slot-1").click();
  await expect(page.getByTestId("btn-slot-cancel")).toBeVisible();
  await page.getByTestId("btn-slot-cancel").click();
  await expect(page.getByTestId("btn-slot-confirm")).toHaveCount(0);
  await page.getByTestId("btn-slot-save-slot-1").click();
  await page.getByTestId("btn-slot-confirm").click();
  await expect(page.getByTestId("save-slots-feedback")).toContainText("保存成功：slot-1");

  for (const city of [overwritten, second, third]) {
    const slot = city === overwritten ? "slot-1" : city === second ? "slot-2" : "slot-3";
    await page.getByTestId(`btn-slot-load-${slot}`).click();
    await expect(page.getByTestId("save-slots-feedback")).toContainText(`读取成功：${slot}`);
    await assertCity(page, request, city);
  }

  await page.getByTestId("btn-slot-delete-slot-2").click();
  await expect(page.getByTestId("btn-slot-cancel")).toBeVisible();
  await page.getByTestId("btn-slot-cancel").click();
  await expect(page.getByTestId("btn-slot-delete-slot-2")).toBeEnabled();
  await page.getByTestId("btn-slot-delete-slot-2").click();
  await page.getByTestId("btn-slot-confirm").click();
  await expect(page.getByTestId("save-slots-feedback")).toContainText("删除成功：slot-2");
  await expect(page.getByTestId("manual-slot-slot-2")).toContainText("空");
  await expect(page.getByTestId("manual-slot-slot-1")).toContainText("已保存");
  await expect(page.getByTestId("manual-slot-slot-3")).toContainText("已保存");
});

test("损坏手动槽提供显式最近自动存档回退且恢复后仍可继续运行", async ({ page, request }) => {
  if (await skipRealWithoutSaveDir()) return;
  const fallback: ExpectedCity = {
    treasuryCents: 4_980_000,
    tick: 18,
    date: "第 1 年 1 月 19 日",
    roadIndexes: [12 * 64 + 12],
  };
  const active: ExpectedCity = {
    treasuryCents: 4_960_000,
    tick: 27,
    date: "第 1 年 1 月 28 日",
    roadIndexes: [12 * 64 + 12, 13 * 64 + 13],
  };

  if (RUN_REAL) {
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 12, y: 12 },
      end: { x: 12, y: 12 },
      bend: "horizontal_first",
    });
    const fallbackSnapshot = await getSnapshot(request);
    fallback.treasuryCents = fallbackSnapshot.hud.treasury_cents;
    fallback.tick = fallbackSnapshot.hud.tick;
    const saved = await request.post(`${KERNEL_API}/sim_save_slot`, { data: { slot: "slot-2" } });
    expect(saved.ok(), await saved.text()).toBe(true);
    const slotTwo = savePath("slot-2");
    const auto = savePath("auto-000001");
    if (!slotTwo || !auto) throw new Error("真内核回退用例缺少存档路径");
    await writeFile(auto, await readFile(slotTwo));

    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 13, y: 13 },
      end: { x: 13, y: 13 },
      bend: "horizontal_first",
    });
    const activeSnapshot = await getSnapshot(request);
    active.treasuryCents = activeSnapshot.hud.treasury_cents;
    active.tick = activeSnapshot.hud.tick;
    const savedActive = await request.post(`${KERNEL_API}/sim_save_slot`, { data: { slot: "slot-1" } });
    expect(savedActive.ok(), await savedActive.text()).toBe(true);
    await truncateManualSlot("slot-1");
    await openRealApp(page, yuan(active.treasuryCents));
  } else {
    await setMockCity(page, fallback);
    await setMockCorruptedSlot(page, true);
    await setMockCity(page, active);
  }

  await openSlotsPanel(page);
  if (!RUN_REAL) await refreshSlotsPanel(page);
  const beforeFailure = await page.getByTestId("hud-treasury").innerText();
  await page.getByTestId("btn-slot-load-slot-1").click();
  await expect(page.getByTestId("save-slots-feedback")).toHaveAttribute("data-kind", "error");
  await expect(page.getByTestId("save-slots-feedback")).toContainText("读取失败");
  await expect(page.getByTestId("save-slots-feedback")).toContainText("存档已损坏");
  await expect(page.getByTestId("hud-treasury")).toHaveText(beforeFailure);
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("btn-restore-fallback")).toBeVisible();
  await page.getByTestId("btn-restore-fallback").click();
  await expect(page.getByTestId("save-slots-feedback")).toContainText("读取成功：auto-000001");
  await assertCity(page, request, fallback);
  await expect(page.getByTestId("btn-restore-fallback")).toHaveCount(0);

  if (RUN_REAL) {
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 14, y: 14 },
      end: { x: 14, y: 14 },
      bend: "horizontal_first",
    });
    const continued = await getSnapshot(request);
    expect(continued.tiles[14 * 64 + 14]?.occupancy).toBe("road");
  } else {
    await page.getByTestId("speed-x1").click();
    await expect(page.getByTestId("speed-x1")).toHaveAttribute("data-active", "true");
  }
});

test("没有有效自动存档时损坏槽只显示错误且不显示回退", async ({ page, request }) => {
  if (await skipRealWithoutSaveDir()) return;
  const active: ExpectedCity = {
    treasuryCents: 4_990_000,
    tick: 7,
    date: "第 1 年 1 月 8 日",
    roadIndexes: [7 * 64 + 7],
  };
  if (RUN_REAL) {
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 7, y: 7 },
      end: { x: 7, y: 7 },
      bend: "horizontal_first",
    });
    const snapshot = await getSnapshot(request);
    active.treasuryCents = snapshot.hud.treasury_cents;
    active.tick = snapshot.hud.tick;
    const saved = await request.post(`${KERNEL_API}/sim_save_slot`, { data: { slot: "slot-1" } });
    expect(saved.ok(), await saved.text()).toBe(true);
    await truncateManualSlot("slot-1");
    await openRealApp(page, yuan(active.treasuryCents));
  } else {
    await setMockCity(page, active);
    await setMockCorruptedSlot(page, false);
  }

  await openSlotsPanel(page);
  if (!RUN_REAL) await refreshSlotsPanel(page);
  const beforeFailure = await page.getByTestId("hud-treasury").innerText();
  await page.getByTestId("btn-slot-load-slot-1").click();
  await expect(page.getByTestId("save-slots-feedback")).toHaveAttribute("data-kind", "error");
  await expect(page.getByTestId("save-slots-feedback")).toContainText("读取失败");
  await expect(page.getByTestId("save-slots-feedback")).toContainText("存档已损坏");
  await expect(page.getByTestId("hud-treasury")).toHaveText(beforeFailure);
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("btn-restore-fallback")).toHaveCount(0);
});

test("未保存进度显示关窗保护，保存后清除", async ({ page, request }) => {
  if (await skipRealWithoutSaveDir()) return;
  await openSlotsPanel(page);
  await expect(page.getByTestId("unsaved-progress-indicator")).toHaveCount(0);
  expect(await page.evaluate(() => {
    const event = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  })).toBe(false);

  if (RUN_REAL) {
    await dispatchHttp(request, {
      type: "PlaceRoadPath",
      start: { x: 5, y: 5 },
      end: { x: 5, y: 5 },
      bend: "horizontal_first",
    });
  } else {
    await emitFrame(page, {
      treasuryCents: 4_990_000,
      tick: 1,
      year: 1,
      month: 1,
      day: 2,
    });
  }
  await expect.poll(async () =>
    page.evaluate(() => (window as Record<string, any>).__SIMCITY_DEBUG__.getIpcStats().lastStateSeq),
  ).toBeGreaterThan(0);
  await refreshSlotsPanel(page);
  await expect(page.getByTestId("unsaved-progress-indicator")).toBeVisible();
  expect(await page.evaluate(() => {
    const event = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  })).toBe(true);

  await saveToEmptySlot(page, "slot-1");
  await expect(page.getByTestId("unsaved-progress-indicator")).toHaveCount(0);
  expect(await page.evaluate(() => {
    const event = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  })).toBe(false);
});
