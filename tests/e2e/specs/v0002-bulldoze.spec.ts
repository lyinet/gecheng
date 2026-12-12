import { expect, test, type Page } from "@playwright/test";
import {
  buildingTile,
  canvasCenter,
  captureTileAt,
  emitFrame,
  getIpcStats,
  openApp,
  plainTile,
  presetRefundOnNextDispatch,
  roadTile,
  type CapturedCoord,
  type TileLike,
} from "../support";

/**
 * v0.0.0.2 验收 4、5 的浏览器层（P0-05、P0-12）：
 * 只验轻确认出现条件、取消/确认后发什么指令、薄桩结果如何原样显示；
 * 返还金额、掩码、国库 ¥0 可拆等规则由 cargo 的 v0002_acceptance.rs 覆盖。
 */

function rectTiles(a: CapturedCoord, b: CapturedCoord, factory: (index: number) => TileLike): TileLike[] {
  const x0 = Math.min(a.x, b.x);
  const x1 = Math.max(a.x, b.x);
  const y0 = Math.min(a.y, b.y);
  const y1 = Math.max(a.y, b.y);
  const tiles: TileLike[] = [];
  for (let y = y0; y <= y1; y += 1) {
    for (let x = x0; x <= x1; x += 1) {
      tiles.push(factory(y * 64 + x));
    }
  }
  return tiles;
}

function rectArea(a: CapturedCoord, b: CapturedCoord): number {
  return (Math.abs(a.x - b.x) + 1) * (Math.abs(a.y - b.y) + 1);
}

async function performDrag(page: Page, from: CapturedCoord, to: CapturedCoord): Promise<void> {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  if (to.x !== from.x || to.y !== from.y) {
    await page.mouse.move(to.x, to.y, { steps: 8 });
  }
  await page.mouse.up();
}

async function findRect(
  page: Page,
  center: CapturedCoord,
  centerTile: CapturedCoord,
  accept: (area: number) => boolean,
): Promise<{ point: CapturedCoord; corner: CapturedCoord; area: number }> {
  const offsets: Array<[number, number]> = [
    [96, 60],
    [80, 50],
    [64, 40],
    [48, 0],
    [40, 0],
    [32, 0],
    [24, 0],
    [48, 32],
    [40, 24],
    [32, 16],
  ];
  for (const [dx, dy] of offsets) {
    const point = { x: center.x + dx, y: center.y + dy };
    const corner = await captureTileAt(page, point.x, point.y);
    const area = rectArea(centerTile, corner);
    if (accept(area)) return { point, corner, area };
  }
  throw new Error("找不到满足条件的拖拽矩形");
}

test.describe("推土机轻确认与返还（验收 4、5）", () => {
  test("≥5 格先确认：取消零改动，确认后发 1 条 BulldozeRect", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const centerTile = await captureTileAt(page, center.x, center.y);
    const rect = await findRect(page, center, centerTile, (area) => area >= 5 && area <= 24);

    const roads = rectTiles(centerTile, rect.corner, roadTile);
    const cleared = rectTiles(centerTile, rect.corner, plainTile);
    const refundCents = roads.length * 3_000;
    await emitFrame(page, { treasuryCents: 4_900_000, tiles: roads });

    await page.getByTestId("tool-bulldoze").click();
    await presetRefundOnNextDispatch(page, {
      treasuryCents: 4_900_000 + refundCents,
      refundCents,
      clearedTiles: cleared,
    });

    const before = await getIpcStats(page);
    await performDrag(page, center, rect.point);

    const confirm = page.getByTestId("bulldoze-confirm");
    await expect(confirm).toBeVisible();
    await expect(page.getByTestId("bulldoze-confirm-count")).toContainText(String(rect.area));
    expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount);

    await page.getByTestId("btn-bulldoze-cancel").click();
    await expect(confirm).toBeHidden();
    expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount);

    await performDrag(page, center, rect.point);
    await expect(confirm).toBeVisible();
    await page.getByTestId("btn-bulldoze-confirm").click();
    await expect
      .poll(async () => (await getIpcStats(page)).dispatchCount, { timeout: 3_000 })
      .toBe(before.dispatchCount + 1);

    const command = await page.evaluate(() => (window as Record<string, any>).__capturedCommand);
    expect(command.type).toBe("BulldozeRect");
    expect(command.start).toEqual(centerTile);
    expect(command.end).toEqual(rect.corner);

    const expectedTreasury = Math.trunc((4_900_000 + refundCents) / 100).toLocaleString("en-US");
    await expect(page.getByTestId("hud-treasury")).toHaveText(`¥${expectedTreasury}`);
  });

  test("<5 格不弹确认，松手直接发 1 条 BulldozeRect", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const centerTile = await captureTileAt(page, center.x, center.y);
    const rect = await findRect(page, center, centerTile, (area) => area >= 1 && area <= 4);

    const roads = rectTiles(centerTile, rect.corner, roadTile);
    const cleared = rectTiles(centerTile, rect.corner, plainTile);
    const refundCents = roads.length * 3_000;
    await emitFrame(page, { treasuryCents: 4_900_000, tiles: roads });

    await page.getByTestId("tool-bulldoze").click();
    await presetRefundOnNextDispatch(page, {
      treasuryCents: 4_900_000 + refundCents,
      refundCents,
      clearedTiles: cleared,
    });

    const before = await getIpcStats(page);
    await performDrag(page, center, rect.point);
    await expect(page.getByTestId("bulldoze-confirm")).toBeHidden();
    await expect
      .poll(async () => (await getIpcStats(page)).dispatchCount, { timeout: 3_000 })
      .toBe(before.dispatchCount + 1);

    const command = await page.evaluate(() => (window as Record<string, any>).__capturedCommand);
    expect(command.type).toBe("BulldozeRect");
    expect(command.start).toEqual(centerTile);
    expect(command.end).toEqual(rect.corner);
  });

  test("框选 1 格但含 2×2 核心设施时也要确认", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const tile = await captureTileAt(page, center.x, center.y);
    const index = tile.y * 64 + tile.x;
    await emitFrame(page, {
      treasuryCents: 5_000_000,
      tiles: [buildingTile(index, "power_coal_s")],
    });

    await page.getByTestId("tool-bulldoze").click();
    await performDrag(page, center, { x: center.x + 1, y: center.y });

    await expect(page.getByTestId("bulldoze-confirm")).toBeVisible();
    await expect(page.getByTestId("bulldoze-confirm-count")).toContainText("1");
    await page.getByTestId("btn-bulldoze-cancel").click();
  });
});