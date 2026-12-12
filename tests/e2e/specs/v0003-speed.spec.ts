import { expect, test } from "@playwright/test";
import { canvasCenter, emitFrame, getIpcStats, openApp } from "../support";

/**
 * v0.0.0.3 验收 3 的浏览器层（P0-07）：
 * 只验前端发出的倍速指令、倍速高亮是否跟帧、日期是否照帧显示、Space 记忆；
 * 真实节拍由壳层 cargo 用例与真包冒烟覆盖。
 */

async function speedActive(page: import("@playwright/test").Page, id: string): Promise<void> {
  await expect(page.getByTestId(id)).toHaveAttribute("data-active", "true");
}

async function speedInactive(page: import("@playwright/test").Page, id: string): Promise<void> {
  await expect(page.getByTestId(id)).toHaveAttribute("data-active", "false");
}

test.describe("倍速、暂停与日期（验收 3）", () => {
  test("进地图默认暂停，日期停在第 1 年 1 月 1 日", async ({ page }) => {
    await openApp(page);
    await expect(page.getByTestId("speed-control")).toBeVisible();
    await speedActive(page, "speed-paused");
    await speedInactive(page, "speed-x1");
    await speedInactive(page, "speed-x2");
    await speedInactive(page, "speed-x4");
    await expect(page.getByTestId("hud-date")).toHaveText("第 1 年 1 月 1 日");
  });

  test("点 4x 只切一次倍速，高亮跟帧", async ({ page }) => {
    await openApp(page);
    const before = await getIpcStats(page);
    await page.getByTestId("speed-x4").click();
    await speedActive(page, "speed-x4");
    await speedInactive(page, "speed-paused");
    await speedInactive(page, "speed-x1");
    await speedInactive(page, "speed-x2");

    const after = await getIpcStats(page);
    expect(after.stateFrameCount).toBe(before.stateFrameCount + 1);
    expect(after.invokeCount).toBe(before.invokeCount + 1);
  });

  test("注入 x2 帧后高亮改到 2x，不触发额外调用", async ({ page }) => {
    await openApp(page);
    const before = await getIpcStats(page);
    await emitFrame(page, { speed: "x2" });
    await speedActive(page, "speed-x2");
    await speedInactive(page, "speed-x4");
    await speedInactive(page, "speed-paused");

    const after = await getIpcStats(page);
    expect(after.invokeCount).toBe(before.invokeCount);
    expect(after.stateFrameCount).toBe(before.stateFrameCount + 1);
  });

  test("Space 在暂停与暂停前倍速间切换，未选过回 1x", async ({ page }) => {
    await openApp(page);

    // 从没选过倍速：暂停 → 1x → 暂停。
    await page.keyboard.press("Space");
    await speedActive(page, "speed-x1");
    await page.keyboard.press("Space");
    await speedActive(page, "speed-paused");

    // 选 4x 后暂停，再恢复应回到 4x。
    await page.getByTestId("speed-x4").click();
    await speedActive(page, "speed-x4");
    await page.keyboard.press("Space");
    await speedActive(page, "speed-paused");
    await page.keyboard.press("Space");
    await speedActive(page, "speed-x4");
  });

  test("日期照帧里的年月日显示", async ({ page }) => {
    await openApp(page);
    await emitFrame(page, { tick: 400, year: 1, month: 2, day: 11 });
    await expect(page.getByTestId("hud-date")).toHaveText("第 1 年 2 月 11 日");
  });

  test("暂停时铺路、画区照常发指令", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const before = await getIpcStats(page);

    await page.mouse.move(center.x, center.y);
    await page.mouse.down();
    await page.mouse.move(center.x + 120, center.y + 80, { steps: 8 });
    await page.mouse.up();
    await expect
      .poll(async () => (await getIpcStats(page)).dispatchCount, { timeout: 3_000 })
      .toBe(before.dispatchCount + 1);

    await page.getByTestId("tool-zone-residential").click();
    await page.mouse.move(center.x - 120, center.y + 80);
    await page.mouse.down();
    await page.mouse.move(center.x - 40, center.y + 120, { steps: 8 });
    await page.mouse.up();
    await expect
      .poll(async () => (await getIpcStats(page)).dispatchCount, { timeout: 3_000 })
      .toBe(before.dispatchCount + 2);
    await expect(page.getByTestId("hud-date")).toHaveText("第 1 年 1 月 1 日");
  });
});