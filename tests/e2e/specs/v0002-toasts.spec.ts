import { expect, test, type Page } from "@playwright/test";
import { canvasCenter, getIpcStats, openApp } from "../support";

/**
 * v0.0.0.2 验收 3 的浏览器层：松手后的提示以 CommandResult 为准，前端不自行推算。
 * 薄桩返回预置的 InsufficientFunds / Bankrupt（D-T-16）。
 */

async function armResult(page: Page, result: Record<string, unknown>): Promise<void> {
  await page.evaluate((preset) => {
    const w = window as Record<string, any>;
    w.__SIMCITY_DEBUG__.mock.setNextCommandResult(preset);
  }, result);
}

test.describe("资金不足与国库用完提示（验收 3）", () => {
  test("InsufficientFunds 显示“资金不足（还差 ¥766）”", async ({ page }) => {
    await openApp(page);
    await armResult(page, {
      ok: false,
      command_id: 1,
      city_epoch: 1,
      state_seq: 0,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: { type: "InsufficientFunds", needed_cents: 200_000, available_cents: 123_400 },
    });

    const center = await canvasCenter(page);
    await page.mouse.move(center.x, center.y);
    await page.mouse.down();
    await page.mouse.move(center.x + 140, center.y + 90, { steps: 8 });
    await page.mouse.up();

    const toast = page.getByTestId("status-toast");
    await expect(toast).toBeVisible();
    await expect(toast).toHaveText("资金不足（还差 ¥766）");
    await expect(toast).toHaveAttribute("role", "status");
  });

  test("Bankrupt 显示“国库已用完，无法建造”", async ({ page }) => {
    await openApp(page);
    await armResult(page, {
      ok: false,
      command_id: 1,
      city_epoch: 1,
      state_seq: 0,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: { type: "Bankrupt" },
    });

    const center = await canvasCenter(page);
    await page.mouse.click(center.x, center.y);

    const toast = page.getByTestId("status-toast");
    await expect(toast).toBeVisible();
    await expect(toast).toHaveText("国库已用完，无法建造");
  });

  test("提示出现后 dispatch 次数符合预期", async ({ page }) => {
    await openApp(page);
    await armResult(page, {
      ok: false,
      command_id: 1,
      city_epoch: 1,
      state_seq: 0,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: { type: "Bankrupt" },
    });
    const before = await getIpcStats(page);
    const center = await canvasCenter(page);
    await page.mouse.click(center.x, center.y);
    await expect(page.getByTestId("status-toast")).toBeVisible();
    expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount + 1);
  });
});