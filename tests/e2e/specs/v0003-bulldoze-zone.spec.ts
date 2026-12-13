import { expect, test, type Page } from "@playwright/test";
import {
  canvasCenter,
  captureTileAt,
  emitFrame,
  getIpcStats,
  openApp,
  plainTile,
  presetRefundOnNextDispatch,
  zoneTile,
  type CapturedCoord,
  type TileLike,
} from "../support";

/**
 * v0.0.0.3 验收 6 的浏览器层（P0-05、P0-12）：
 * 区划格也算“有东西可拆”，框 5 格空区划要确认、4 格直接拆；
 * 人口与返还规则由 cargo 的 v0003_acceptance.rs 覆盖。
 */

function rectArea(a: CapturedCoord, b: CapturedCoord): number {
  return (Math.abs(a.x - b.x) + 1) * (Math.abs(a.y - b.y) + 1);
}

function rectTiles(a: CapturedCoord, b: CapturedCoord, factory: (index: number) => TileLike): TileLike[] {
  const x0 = Math.min(a.x, b.x);
  const x1 = Math.max(a.x, b.x);
  const y0 = Math.min(a.y, b.y);
  const y1 = Math.max(a.y, b.y);
  const tiles: TileLike[] = [];
  for (let y = y0; y <= y1; y += 1) {
    for (let x = x0; x <= x1; x += 1) tiles.push(factory(y * 64 + x));
  }
  return tiles;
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

test.describe("推土机拆区划（验收 6）", () => {
  test("5 格空区划先确认：取消零下发，确认后发 1 条 BulldozeRect", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const centerTile = await captureTileAt(page, center.x, center.y);
    const rect = await findRect(page, center, centerTile, (area) => area >= 5 && area <= 24);

    const zones = rectTiles(centerTile, rect.corner, zoneTile);
    const cleared = rectTiles(centerTile, rect.corner, plainTile);
    await emitFrame(page, { treasuryCents: 5_000_000, tiles: zones });

    await page.getByTestId("tool-bulldoze").click();
    await presetRefundOnNextDispatch(page, {
      treasuryCents: 5_000_000,
      refundCents: 0,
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
    await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  });

  test("拆除计数包含商业/工业区划格（v0.0.1.0）", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const centerTile = await captureTileAt(page, center.x, center.y);
    const rect = await findRect(page, center, centerTile, (area) => area >= 5 && area <= 24);

    const zones = rectTiles(centerTile, rect.corner, zoneTile).map((tile, i) =>
      i % 3 === 1
        ? { ...tile, zone: "commercial" as const }
        : i % 3 === 2
          ? { ...tile, zone: "industrial" as const }
          : tile,
    );
    await emitFrame(page, { treasuryCents: 5_000_000, tiles: zones });

    const before = await getIpcStats(page);
    await page.getByTestId("tool-bulldoze").click();
    await performDrag(page, center, rect.point);
    await expect(page.getByTestId("bulldoze-confirm")).toBeVisible();
    await expect(page.getByTestId("bulldoze-confirm-count")).toContainText(String(rect.area));
    expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount);

    await page.getByTestId("btn-bulldoze-cancel").click();
    await expect(page.getByTestId("bulldoze-confirm")).toBeHidden();
    expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount);
  });

  test("4 格空区划不弹确认，松手直接发 1 条 BulldozeRect", async ({ page }) => {
    await openApp(page);
    const center = await canvasCenter(page);
    const centerTile = await captureTileAt(page, center.x, center.y);
    const rect = await findRect(page, center, centerTile, (area) => area >= 1 && area <= 4);

    const zones = rectTiles(centerTile, rect.corner, zoneTile);
    const cleared = rectTiles(centerTile, rect.corner, plainTile);
    await emitFrame(page, { treasuryCents: 5_000_000, tiles: zones });

    await page.getByTestId("tool-bulldoze").click();
    await presetRefundOnNextDispatch(page, {
      treasuryCents: 5_000_000,
      refundCents: 0,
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
});