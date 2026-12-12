import { expect, test } from "@playwright/test";
import {
  canvasCenter,
  captureTileAt,
  dragAndCancel,
  dragAndCapture,
  emitFrame,
  getIpcStats,
  openApp,
  roadTile,
  type TileLike,
} from "../support";

/**
 * v0.0.0.2 验收 1 的浏览器层（P0-04）：
 * 只验前端发出什么指令、预览与指令是否一致、零 IPC、取消、DrawCall 字段；
 * 扣款、掩码、方向无关等规则由 cargo 的 v0002_acceptance.rs 覆盖（D-T-16）。
 */

function formatYuan(cents: number): string {
  return Math.trunc(cents / 100).toLocaleString("en-US");
}

test.describe("拖拽铺路（验收 1）", () => {
  test("一次拖拽只发 1 条 PlaceRoadPath，起终点与预览价正确", async ({ page }) => {
    await openApp(page);
    const from = await canvasCenter(page);
    const to = { x: from.x + 180, y: from.y + 120 };

    const startTile = await captureTileAt(page, from.x, from.y);
    const endTile = await captureTileAt(page, to.x, to.y);
    const cells = Math.abs(endTile.x - startTile.x) + Math.abs(endTile.y - startTile.y) + 1;
    const expectedCostCents = cells * 10_000;

    const before = await getIpcStats(page);
    let previewText = "";
    const command = await dragAndCapture(page, from, to, {
      during: async () => {
        const preview = page.getByTestId("build-preview");
        await expect(preview).toBeVisible();
        previewText = (await preview.textContent()) ?? "";
      },
    });
    const after = await getIpcStats(page);

    expect(command.type).toBe("PlaceRoadPath");
    expect(command.start).toEqual(startTile);
    expect(command.end).toEqual(endTile);
    expect(command.bend).toBe("horizontal_first");
    expect(after.dispatchCount).toBe(before.dispatchCount + 1);
    expect(previewText).toContain(formatYuan(expectedCostCents));
  });

  test("预览价只算空平地：冲突格不计", async ({ page }) => {
    await openApp(page);
    const from = await canvasCenter(page);
    const to = { x: from.x + 180, y: from.y + 120 };
    const startTile = await captureTileAt(page, from.x, from.y);
    const endTile = await captureTileAt(page, to.x, to.y);
    const cells = Math.abs(endTile.x - startTile.x) + Math.abs(endTile.y - startTile.y) + 1;

    // 起点先放一格路，拖拽预览应把这格排除在造价之外。
    await emitFrame(page, {
      treasuryCents: 5_000_000,
      tiles: [roadTile(startTile.y * 64 + startTile.x)],
    });

    let previewText = "";
    await dragAndCapture(page, from, to, {
      during: async () => {
        const preview = page.getByTestId("build-preview");
        await expect(preview).toBeVisible();
        previewText = (await preview.textContent()) ?? "";
      },
    });
    expect(previewText).toContain(formatYuan((cells - 1) * 10_000));
    expect(previewText).not.toContain(formatYuan(cells * 10_000));
  });

  test("Tab 翻转折弯，每次新拖拽回到默认先横后竖", async ({ page }) => {
    await openApp(page);
    const from = await canvasCenter(page);
    const to = { x: from.x + 140, y: from.y + 90 };

    const normal = await dragAndCapture(page, from, to);
    expect(normal.bend).toBe("horizontal_first");

    const flipped = await dragAndCapture(page, from, to, { pressTab: true });
    expect(flipped.bend).toBe("vertical_first");

    const reset = await dragAndCapture(page, from, to);
    expect(reset.bend).toBe("horizontal_first");
  });

  test("拖拽移动期间零 IPC；Esc 与右键取消不发指令", async ({ page }) => {
    await openApp(page);
    const from = await canvasCenter(page);
    const to = { x: from.x + 120, y: from.y + 80 };

    let duringStats = await getIpcStats(page);
    const before = await getIpcStats(page);
    await dragAndCapture(page, from, to, {
      during: async () => {
        duringStats = await getIpcStats(page);
      },
    });
    expect(duringStats.dispatchCount).toBe(before.dispatchCount);
    expect(duringStats.invokeCount).toBe(before.invokeCount);
    const after = await getIpcStats(page);
    expect(after.dispatchCount).toBe(before.dispatchCount + 1);

    // Esc 取消：零下发，并退回检查模式。
    const beforeEsc = await getIpcStats(page);
    await dragAndCancel(page, from, to, "escape");
    await page.waitForTimeout(200);
    expect((await getIpcStats(page)).dispatchCount).toBe(beforeEsc.dispatchCount);
    await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "false");

    // 右键取消：重新选中道路工具后再试。
    await page.getByTestId("tool-road").click();
    const beforeRight = await getIpcStats(page);
    await dragAndCancel(page, from, to, "right-click");
    await page.waitForTimeout(200);
    expect((await getIpcStats(page)).dispatchCount).toBe(beforeRight.dispatchCount);
  });

  test("资金不足时预览显示还差金额", async ({ page }) => {
    await openApp(page, "&treasury_cents=150000", "¥1,500");
    const from = await canvasCenter(page);
    const to = { x: from.x + 300, y: from.y + 180 };

    const startTile = await captureTileAt(page, from.x, from.y);
    const endTile = await captureTileAt(page, to.x, to.y);
    const cells = Math.abs(endTile.x - startTile.x) + Math.abs(endTile.y - startTile.y) + 1;
    const shortageCents = cells * 10_000 - 150_000;
    expect(shortageCents).toBeGreaterThan(0);

    let previewText = "";
    await dragAndCapture(page, from, to, {
      during: async () => {
        const preview = page.getByTestId("build-preview");
        await expect(preview).toBeVisible();
        previewText = (await preview.textContent()) ?? "";
      },
    });
    expect(previewText).toContain("还差");
    expect(previewText).toContain(formatYuan(shortageCents));
  });

  test("道路走实例化：1 格与 100 格 DrawCall 相同、实例数增加", async ({ page }) => {
    await openApp(page);
    const baseIndex = 20 * 64 + 10;
    await emitFrame(page, { treasuryCents: 5_000_000, tiles: [roadTile(baseIndex)] });
    await page.waitForTimeout(250);
    const one = await page.evaluate(() => {
      const w = window as Record<string, any>;
      return w.__SIMCITY_DEBUG__.getFpsStats();
    });

    const moreTiles: TileLike[] = [];
    for (let y = 20; y <= 24; y += 1) {
      for (let x = 10; x <= 29; x += 1) {
        const index = y * 64 + x;
        if (index !== baseIndex) moreTiles.push(roadTile(index));
      }
    }
    expect(moreTiles).toHaveLength(99);
    await emitFrame(page, { treasuryCents: 5_000_000, tiles: moreTiles });
    await page.waitForTimeout(250);
    const hundred = await page.evaluate(() => {
      const w = window as Record<string, any>;
      return w.__SIMCITY_DEBUG__.getFpsStats();
    });

    expect(hundred.drawCalls).toBe(one.drawCalls);
    expect(hundred.instanceCount).toBe(one.instanceCount + 99);
  });
});
