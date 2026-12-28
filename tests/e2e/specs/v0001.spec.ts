import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";

/** 当前版本的展示号，随 VERSION 自动更新，避免每版手改用例。 */
const DISPLAY_VERSION = readFileSync(new URL("../../../VERSION", import.meta.url), "utf8").trim();

/**
 * 格城 v0.0.0.1 浏览器 E2E（产品验收单 §2.3 第 1–4、6 条）。
 *
 * 全部用例走 ?e2e=1 + MockSimBridge（接口文档 §3.6）：
 * - Mock 只注入场景与预置返回，真实规则由 cargo test 与真包冒烟覆盖；
 * - 第 2 条的“前端不自行扣款”用注入状态帧证明顶栏原样显示内核给出的国库值；
 * - 第 3 条用 getIpcStats() 证明 mousemove 零 IPC，拾取换算由 vitest 覆盖；
 * - 第 4 条用“屏幕点 → 实际下发的地块坐标”验证平移 / 缩放 / H 回正。
 */

const TREASURY_HUD = "hud-treasury";

interface CapturedCoord {
  x: number;
  y: number;
}

interface IpcStats {
  mode: string;
  invokeCount: number;
  dispatchCount: number;
  fullSnapshotCount: number;
  stateFrameCount: number;
  resyncCount: number;
  lastStateSeq: number;
  lastCityEpoch: number;
}

async function openApp(page: Page): Promise<void> {
  // 相对路径同时兼容 Vite 开发服务器与静态构建（沙箱内无本地端口时用 file:// 验证）。
  await page.goto("index.html?e2e=1");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId(TREASURY_HUD)).toHaveText("¥50,000");
  await page.waitForFunction(() =>
    Boolean((window as unknown as Record<string, unknown>).__SIMCITY_DEBUG__),
  );
}

async function getIpcStats(page: Page): Promise<IpcStats> {
  return page.evaluate(() => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    return debug.getIpcStats();
  });
}

async function canvasCenter(page: Page): Promise<CapturedCoord> {
  const box = await page.getByTestId("game-canvas").boundingBox();
  if (!box) throw new Error("画布不可见");
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** 用一次预置返回截获「这个屏幕点实际换算出的地块坐标」，不改游戏状态。 */
async function clickAndCaptureTile(page: Page, clientX: number, clientY: number): Promise<CapturedCoord> {
  await page.evaluate(() => {
    const w = window as Record<string, any>;
    w.__capturedCommand = null;
    w.__SIMCITY_DEBUG__.mock.setNextCommandResult((cmd: any) => {
      w.__capturedCommand = cmd;
      return {
        ok: true,
        command_id: 999,
        city_epoch: 1,
        state_seq: 0,
        accepted_tiles: [],
        rejected_tiles: [],
        total_cost_cents: 0,
        error: null,
      };
    });
  });
  await page.mouse.click(clientX, clientY);
  await page.waitForFunction(() => Boolean((window as Record<string, any>).__capturedCommand?.start));
  return page.evaluate(() => {
    const command = (window as Record<string, any>).__capturedCommand;
    return { x: command.start.x, y: command.start.y } as CapturedCoord;
  });
}

test.describe("首屏与 HUD（验收 1）", () => {
  test("标题、地图、国库、日期、版本号", async ({ page }) => {
    await openApp(page);
    await expect(page).toHaveTitle(/格城/);
    await expect(page.getByTestId("app-root")).toBeVisible();
    await expect(page.getByTestId(TREASURY_HUD)).toHaveText("¥50,000");
    await expect(page.getByTestId("hud-date")).toHaveText("第 1 年 1 月 1 日");
    await expect(page.getByTestId("hud-version")).toHaveText(`v${DISPLAY_VERSION}`);
    await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "true");

    const canvas = await page.getByTestId("game-canvas").boundingBox();
    expect(canvas).not.toBeNull();
    expect(canvas?.width ?? 0).toBeGreaterThan(0);
    expect(canvas?.height ?? 0).toBeGreaterThan(0);
  });
});

test.describe("单格铺路与实时扣款（验收 2）", () => {
  test("顶栏原样显示注入的国库 ¥49,900，无新帧时保持不变", async ({ page }) => {
    // 薄桩口径（D-T-16、§10.2）：扣款规则由 cargo 的 v0001_acceptance.rs 覆盖；
    // E2E 只验证前端把注入的状态帧原样显示，不自行计算。
    await openApp(page);
    await page.evaluate(() => {
      const w = window as Record<string, any>;
      w.__SIMCITY_DEBUG__.mock.setNextCommandResult((_cmd: any, current: any) => {
        w.__SIMCITY_DEBUG__.mock.emitStateFrame({
          city_epoch: current.city_epoch,
          state_seq: current.state_seq + 1,
          hud: { ...current.hud, treasury_cents: 4_990_000 },
          dirty_tiles: [],
          overlay_rev: current.overlay_rev,
        });
        return {
          ok: true,
          command_id: 1,
          city_epoch: current.city_epoch,
          state_seq: current.state_seq + 1,
          accepted_tiles: [0],
          rejected_tiles: [],
          total_cost_cents: 10_000,
          error: null,
        };
      });
    });

    const center = await canvasCenter(page);
    await page.mouse.click(center.x, center.y);
    await expect(page.getByTestId(TREASURY_HUD)).toHaveText("¥49,900");

    // 覆写已消费：第二次点击只得到薄桩默认空结果，不推新帧，顶栏不得自行变化。
    const statsAfterFirst = await getIpcStats(page);
    await page.mouse.click(center.x, center.y);
    await page.waitForTimeout(200);
    await expect(page.getByTestId(TREASURY_HUD)).toHaveText("¥49,900");
    const statsAfterSecond = await getIpcStats(page);
    expect(statsAfterSecond.dispatchCount).toBe(statsAfterFirst.dispatchCount + 1);
  });

  test("顶栏原样显示内核状态帧里的国库值，前端不自行扣款", async ({ page }) => {
    await openApp(page);
    await page.evaluate(() => {
      const w = window as Record<string, any>;
      w.__SIMCITY_DEBUG__.mock.setNextCommandResult((_cmd: any, current: any) => {
        // 内核返回一个与 ¥49,900 无关的国库值（¥43,210）；CommandResult 的
        // total_cost_cents 是 12,300（若前端自行相减会显示 ¥49,877）。
        w.__SIMCITY_DEBUG__.mock.emitStateFrame({
          city_epoch: current.city_epoch,
          state_seq: current.state_seq + 1,
          hud: { ...current.hud, treasury_cents: 4_321_000 },
          dirty_tiles: [],
          overlay_rev: current.overlay_rev,
        });
        return {
          ok: true,
          command_id: 1,
          city_epoch: current.city_epoch,
          state_seq: current.state_seq + 1,
          accepted_tiles: [0],
          rejected_tiles: [],
          total_cost_cents: 12_300,
          error: null,
        };
      });
    });
    const center = await canvasCenter(page);
    await page.mouse.click(center.x, center.y);
    await expect(page.getByTestId(TREASURY_HUD)).toHaveText("¥43,210");
    await expect(page.getByTestId(TREASURY_HUD)).not.toHaveText("¥49,900");
    await expect(page.getByTestId(TREASURY_HUD)).not.toHaveText("¥49,877");
  });
});

test.describe("悬停高亮零 IPC（验收 3）", () => {
  test("鼠标在画布上移动期间 IPC 计数不增加", async ({ page }) => {
    await openApp(page);
    const box = await page.getByTestId("game-canvas").boundingBox();
    if (!box) throw new Error("画布不可见");

    const before = await getIpcStats(page);
    const points: Array<[number, number]> = [
      [0.2, 0.2],
      [0.5, 0.5],
      [0.8, 0.3],
      [0.4, 0.8],
      [0.6, 0.6],
    ];
    for (const [dx, dy] of points) {
      await page.mouse.move(box.x + box.width * dx, box.y + box.height * dy, { steps: 4 });
    }
    await page.waitForTimeout(200);
    const after = await getIpcStats(page);

    expect(after.invokeCount).toBe(before.invokeCount);
    expect(after.dispatchCount).toBe(before.dispatchCount);
    expect(after.fullSnapshotCount).toBe(before.fullSnapshotCount);
  });

  test("屏幕点换算出的地块坐标在中心附近且不同点不同格", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const centerTile = await clickAndCaptureTile(page, center.x, center.y);
    expect(Math.abs(centerTile.x - 32)).toBeLessThanOrEqual(1);
    expect(Math.abs(centerTile.y - 32)).toBeLessThanOrEqual(1);

    const left = await clickAndCaptureTile(page, center.x - 200, center.y);
    const right = await clickAndCaptureTile(page, center.x + 200, center.y);
    for (const tile of [left, right]) {
      expect(tile.x).toBeGreaterThanOrEqual(0);
      expect(tile.x).toBeLessThan(64);
      expect(tile.y).toBeGreaterThanOrEqual(0);
      expect(tile.y).toBeLessThan(64);
    }
    expect(left.x).not.toBe(right.x);
  });
});

test.describe("相机与窗口（验收 4）", () => {
  test("WASD 平移、滚轮缩放、H 回正", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);

    const initial = await clickAndCaptureTile(page, center.x, center.y);

    await page.keyboard.down("d");
    await page.waitForTimeout(300);
    await page.keyboard.up("d");
    await page.waitForTimeout(100);
    const panned = await clickAndCaptureTile(page, center.x, center.y);
    expect([panned.x, panned.y]).not.toEqual([initial.x, initial.y]);

    await page.keyboard.press("h");
    await page.waitForTimeout(150);
    const afterReset = await clickAndCaptureTile(page, center.x, center.y);
    expect([afterReset.x, afterReset.y]).toEqual([initial.x, initial.y]);

    const offsetX = center.x + 160;
    const zoomBaseline = await clickAndCaptureTile(page, offsetX, center.y);
    await page.mouse.move(center.x, center.y);
    await page.mouse.wheel(0, -400);
    await page.waitForTimeout(150);
    const zoomed = await clickAndCaptureTile(page, offsetX, center.y);
    expect([zoomed.x, zoomed.y]).not.toEqual([zoomBaseline.x, zoomBaseline.y]);

    await page.keyboard.press("h");
    await page.waitForTimeout(150);
    const zoomReset = await clickAndCaptureTile(page, offsetX, center.y);
    expect([zoomReset.x, zoomReset.y]).toEqual([zoomBaseline.x, zoomBaseline.y]);
  });

  test("右键拖拽平移，H 回正", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const initial = await clickAndCaptureTile(page, center.x, center.y);

    await page.mouse.move(center.x, center.y);
    await page.mouse.down({ button: "right" });
    await page.mouse.move(center.x + 150, center.y + 60, { steps: 8 });
    await page.mouse.up({ button: "right" });
    await page.waitForTimeout(150);
    const panned = await clickAndCaptureTile(page, center.x, center.y);
    expect([panned.x, panned.y]).not.toEqual([initial.x, initial.y]);

    await page.keyboard.press("h");
    await page.waitForTimeout(150);
    const afterReset = await clickAndCaptureTile(page, center.x, center.y);
    expect([afterReset.x, afterReset.y]).toEqual([initial.x, initial.y]);
  });

  test("1440×760 下画布占比 ≥ 70%，顶栏 ≤ 48px，建造岛 ≤ 72px", async ({ page }) => {
    await openApp(page);
    const metrics = await page.evaluate(() => {
      const root = document.documentElement;
      const canvas = document.querySelector('[data-testid="game-canvas"]') as HTMLElement;
      const hud = document.querySelector(".hud-bar") as HTMLElement;
      const island = document.querySelector('[data-testid="build-island"]') as HTMLElement;
      const canvasRect = canvas.getBoundingClientRect();
      return {
        viewportW: root.clientWidth,
        viewportH: root.clientHeight,
        canvasW: canvasRect.width,
        canvasH: canvasRect.height,
        hudHeight: hud.getBoundingClientRect().height,
        islandHeight: island.getBoundingClientRect().height,
      };
    });
    expect(metrics.viewportW).toBe(1440);
    expect(metrics.viewportH).toBe(760);
    expect(metrics.hudHeight).toBeLessThanOrEqual(48);
    expect(metrics.islandHeight).toBeLessThanOrEqual(72);
    const ratio = (metrics.canvasW * metrics.canvasH) / (metrics.viewportW * metrics.viewportH);
    expect(ratio).toBeGreaterThanOrEqual(0.7);
  });
});

test.describe("模式与状态同步（tech §5.2、§8.4）", () => {
  test("Esc 退出建造模式后点击不再下发指令", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "false");

    const before = await getIpcStats(page);
    await page.mouse.click(center.x, center.y);
    await page.waitForTimeout(200);
    const after = await getIpcStats(page);
    expect(after.dispatchCount).toBe(before.dispatchCount);
    await expect(page.getByTestId(TREASURY_HUD)).toHaveText("¥50,000");

    // 重新选中道路工具后恢复下发；薄桩不计算扣款，因此只断言 dispatch 次数。
    await page.getByTestId("tool-road").click();
    await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "true");
    const beforeReselect = await getIpcStats(page);
    await page.mouse.click(center.x, center.y);
    await expect
      .poll(async () => (await getIpcStats(page)).dispatchCount, { timeout: 3_000 })
      .toBe(beforeReselect.dispatchCount + 1);
    await expect(page.getByTestId(TREASURY_HUD)).toHaveText("¥50,000");
  });

  test("state_seq 跳号触发全量快照兜底", async ({ page }) => {
    await openApp(page);
    const before = await getIpcStats(page);
    await page.evaluate(() => {
      const w = window as Record<string, any>;
      w.__SIMCITY_DEBUG__.mock.setNextCommandResult((_cmd: any, current: any) => {
        w.__SIMCITY_DEBUG__.mock.emitStateFrame({
          city_epoch: current.city_epoch,
          state_seq: current.state_seq + 5,
          hud: { ...current.hud, treasury_cents: 1_234_500 },
          dirty_tiles: [],
          overlay_rev: current.overlay_rev,
        });
        return {
          ok: true,
          command_id: 1,
          city_epoch: current.city_epoch,
          state_seq: current.state_seq + 5,
          accepted_tiles: [],
          rejected_tiles: [],
          total_cost_cents: 0,
          error: null,
        };
      });
    });
    const center = await canvasCenter(page);
    await page.mouse.click(center.x, center.y);
    await expect
      .poll(async () => (await getIpcStats(page)).resyncCount, { timeout: 3_000 })
      .toBe(before.resyncCount + 1);
    // 0.0.6.0 起 Mock 会记录已发出的帧，全量快照即当前 Mock 状态（国库 ¥12,345）。
    // 跳号帧本身不会被直接应用，兜底重同步后界面显示这份快照。
    await expect(page.getByTestId(TREASURY_HUD)).toHaveText("¥12,345");
  });
});