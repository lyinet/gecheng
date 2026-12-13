import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import { canvasCenter, getIpcStats } from "../support";

/**
 * 浏览器真内核模式冒烟（docs/browser-acceptance.md）：
 * 页面走 `?backend=http`，指令直达本机 sim_http 运行的同一个 Rust 内核
 * （SimService），不经 Mock——本文件就是测试工程师把用例搬到真内核模式的模板。
 *
 * 运行前置：另开终端先执行 `pnpm dev:browser`（或单独起 sim_http + Vite），
 * 再执行 `SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test tests/e2e/specs/browser-http.spec.ts`。
 * 未设环境变量时整文件跳过，`pnpm test:e2e` 的 44 条 Mock 用例不受影响。
 *
 * 与 Mock 用例的差别：服务端是全机共享的单个城市，每条用例开始前必须调
 * `/api/sim_reset` 回到全新城市，不能用 `__SIMCITY_DEBUG__.mock` 注入（该模式下为 undefined）。
 */

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;

async function resetCity(request: APIRequestContext): Promise<void> {
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪：请先在另一终端执行 pnpm dev:browser").toBe(true);
}

async function openRealApp(page: Page): Promise<void> {
  await page.goto("index.html?backend=http");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  await expect(page.getByTestId("hud-date")).toHaveText("第 1 年 1 月 1 日");
  await page.waitForFunction(() =>
    Boolean((window as unknown as Record<string, unknown>).__SIMCITY_DEBUG__),
  );
}

test.describe("浏览器真内核模式（backend=http）", () => {
  test.beforeEach(async ({ request }) => {
    test.skip(
      !RUN_REAL,
      "未开启真内核模式：先 pnpm dev:browser，再设 SIMCITY_BROWSER_HTTP=1 运行本文件",
    );
    await resetCity(request);
  });

  test.afterEach(async ({ request }) => {
    if (RUN_REAL) {
      await resetCity(request);
    }
  });

  test("桥接模式是 http 真内核且没有 mock 注入器", async ({ page }) => {
    await openRealApp(page);
    const stats = await getIpcStats(page);
    expect(stats.mode).toBe("http");
    const hasMock = await page.evaluate(() => {
      const debug = (window as unknown as Record<string, any>).__SIMCITY_DEBUG__;
      return Boolean(debug.mock);
    });
    expect(hasMock).toBe(false);
  });

  test("在画布上拖拽铺路：真内核扣款且国库变化", async ({ page }) => {
    await openRealApp(page);
    const before = await getIpcStats(page);
    const center = await canvasCenter(page);

    await page.mouse.move(center.x, center.y);
    await page.mouse.down();
    await page.mouse.move(center.x + 60, center.y + 20, { steps: 6 });
    await page.mouse.up();

    await expect
      .poll(async () => (await getIpcStats(page)).dispatchCount, { timeout: 5_000 })
      .toBeGreaterThan(before.dispatchCount);
    // 真内核按 ¥100/格实际扣款（Mock 薄桩不会动国库）——金额随拖拽格数变，只断言已减少
    await expect(page.getByTestId("hud-treasury")).not.toHaveText("¥50,000", { timeout: 5_000 });
  });

  test("点 4x 后倍速高亮且状态帧持续到达，再暂停", async ({ page }) => {
    await openRealApp(page);
    const before = await getIpcStats(page);

    await page.getByTestId("speed-x4").click();
    await expect(page.getByTestId("speed-x4")).toHaveAttribute("data-active", "true");
    await expect
      .poll(async () => (await getIpcStats(page)).stateFrameCount, { timeout: 5_000 })
      .toBeGreaterThan(before.stateFrameCount);

    await page.getByTestId("speed-paused").click();
    await expect(page.getByTestId("speed-paused")).toHaveAttribute("data-active", "true");
  });
});
