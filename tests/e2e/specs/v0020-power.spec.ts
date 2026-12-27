import { expect, test, type Page } from "@playwright/test";
import { TILE_FLAG_NO_POWER } from "../../../packages/shared-protocol/src/generated";
import {
  buildingTile,
  canvasCenter,
  captureClickCommand,
  captureTileAt,
  dragAndCapture,
  emitFrame,
  getIpcStats,
  openApp,
  plainTile,
  presetRefundOnNextDispatch,
  setPowerOverlay,
  setTileInspection,
  tileIndex,
} from "../support";

function drawCalls(page: Page): Promise<number> {
  return page.evaluate(() => new Promise<number>((resolve) => {
    requestAnimationFrame(() => {
      resolve((window as Record<string, any>).__SIMCITY_DEBUG__.getFpsStats().drawCalls);
    });
  }));
}

test("燃煤电站按 R 旋转后单击放置，高压线拖拽一次派发一条路径", async ({ page }) => {
  await openApp(page);
  const center = await canvasCenter(page);
  const anchor = await captureTileAt(page, center.x, center.y);
  const start = { x: center.x + 100, y: center.y };
  const end = { x: center.x + 220, y: center.y + 40 };
  const from = await captureTileAt(page, start.x, start.y);
  const to = await captureTileAt(page, end.x, end.y);
  const before = await getIpcStats(page);

  await page.getByTestId("tool-power-coal").click();
  await page.mouse.move(center.x, center.y);
  const preview = page.getByTestId("build-preview");
  await expect(preview).toHaveAttribute("data-rotation", "0");
  await page.keyboard.press("r");
  await expect(preview).toHaveAttribute("data-rotation", "1");
  await expect(preview).toContainText("90°");
  expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount);
  expect(await captureClickCommand(page, center.x, center.y)).toEqual({
    type: "PlaceBuilding", def_id: "power_coal_s", anchor, rotation: 1,
  });

  await page.getByTestId("tool-power-line").click();
  const line = await dragAndCapture(page, start, end, {
    during: async () => {
      await expect(preview).toContainText("高压线");
      expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount + 1);
    },
  });
  expect(from).not.toEqual(to);
  expect(line).toEqual({ type: "PlacePowerLinePath", start: from, end: to, bend: "horizontal_first" });
  expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount + 2);
});

test("顶栏供需和告警照帧更新，电力图层只在开启和版本变化时请求", async ({ page }) => {
  await openApp(page);
  const toggle = page.getByTestId("toggle-power-overlay");
  const total = page.getByTestId("hud-power");
  const warning = page.getByTestId("hud-power-outage");
  const requests = async () => (await getIpcStats(page)).powerOverlayCount;
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await expect(warning).toBeHidden();
  await emitFrame(page, { powerSupply: 1000, powerDemand: 120, powerOutage: true, overlayRev: 1 });
  await expect(total).toHaveText("1000 / 120");
  await expect(warning).toHaveText("有建筑缺电");
  expect(await requests()).toBe(0);

  await setPowerOverlay(page, [[2080, 255], [2081, 192], [2082, 64]]);
  const base = await drawCalls(page);
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  expect(await requests()).toBe(1);
  await expect.poll(() => drawCalls(page)).toBe(base + 1);

  await emitFrame(page, { overlayRev: 1, tiles: [plainTile(2082)] });
  await emitFrame(page, { overlayRev: 1, tick: 2 });
  expect(await requests()).toBe(1);
  await setPowerOverlay(page, [[2080, 255], [2081, 192], [2082, 192]]);
  await emitFrame(page, { overlayRev: 2, powerSupply: 1000, powerDemand: 140 });
  await expect(total).toHaveText("1000 / 140");
  await expect(warning).toBeHidden();
  expect(await requests()).toBe(2);

  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await expect.poll(() => drawCalls(page)).toBe(base);
  await emitFrame(page, { overlayRev: 3 });
  expect(await requests()).toBe(2);
  await toggle.click();
  expect(await requests()).toBe(3);
  await page.getByTestId("tool-power-line").click();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  expect(await requests()).toBe(3);

  // 在同一次 React 提交前连续关闭、开启，第二次点击应读到已关闭的控制器状态。
  await toggle.evaluate((button: HTMLButtonElement) => {
    button.click();
    button.click();
  });
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  expect(await requests()).toBe(4);
  await expect.poll(() => drawCalls(page)).toBe(base + 1);

  // 薄桩 reset 本身不发帧，用倍速命令发布新城市的首帧。
  const beforeReset = await getIpcStats(page);
  await page.evaluate(() => (window as Record<string, any>).__SIMCITY_DEBUG__.mock.reset());
  await page.getByTestId("speed-x1").click();
  await expect.poll(requests).toBe(5);
  expect((await getIpcStats(page)).lastCityEpoch).toBe(beforeReset.lastCityEpoch + 1);
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect.poll(() => drawCalls(page)).toBe(base + 1);
  await toggle.click();
  await expect.poll(() => drawCalls(page)).toBe(base);
});

test("检查器显示供电、孤岛缺电，切换空地和拆除帧清空旧明细", async ({ page }) => {
  await openApp(page);
  const { x, y } = await canvasCenter(page);
  const index = tileIndex(await captureTileAt(page, x, y));
  const tile = { ...buildingTile(index, "res_lv1"), building_id: 77 };
  const building = { building_id: 77, anchor_index: index, is_source: false };
  const powered = {
    component_id: 25, supply: 500, demand: 80, allocated: 80, has_outage: false, is_island_outage: false,
    building: { ...building, powered: true, is_unpowered_load: false },
  };
  await emitFrame(page, { tiles: [tile] });
  await setTileInspection(page, index, powered);
  await page.getByTestId("tool-inspect").click();
  await page.mouse.click(x, y);
  const panel = page.getByTestId("power-inspector");
  const value = (label: string) => panel.getByText(label, { exact: true }).locator("+ dd");
  await expect(value("供给 / 需求")).toHaveText("500 / 80");
  await expect(value("已供电")).toHaveText("是");
  await expect(value("缺电负荷")).toHaveText("否");
  const base = await drawCalls(page);

  await setTileInspection(page, index, {
    component_id: index, supply: 0, demand: 10, allocated: 0, has_outage: true, is_island_outage: true,
    building: { ...building, powered: false, is_unpowered_load: true },
  });
  await emitFrame(page, { tiles: [{ ...tile, flags: TILE_FLAG_NO_POWER }], overlayRev: 1 });
  await expect(value("已供电")).toHaveText("否");
  await expect(value("缺电负荷")).toHaveText("是");
  await expect(value("孤岛缺电")).toHaveText("是");
  await expect(value("已分配")).toHaveText("0");
  await expect.poll(() => drawCalls(page)).toBe(base + 1);

  await setTileInspection(page, index, powered);
  await emitFrame(page, { tiles: [tile], overlayRev: 2 });
  await expect(value("已供电")).toHaveText("是");
  await expect(value("缺电负荷")).toHaveText("否");
  await expect.poll(() => drawCalls(page)).toBe(base);

  await page.mouse.click(x + 160, y);
  await expect(panel).toContainText("此地块暂无电力信息");
  await expect(panel.locator("dd")).toHaveCount(0);
  await page.mouse.click(x, y);
  await expect(value("建筑 ID")).toHaveText("77");
  // 查询桩仍持有旧建筑，拆除帧必须直接清空。
  await emitFrame(page, { tiles: [plainTile(index)], overlayRev: 3 });
  await expect(panel).toContainText("此地块暂无电力信息");
  await expect(panel.locator("dd")).toHaveCount(0);
});

test("推土机点中电站非锚点格也要确认，取消零派发，确认仅一次", async ({ page }) => {
  await openApp(page);
  const { x, y } = await canvasCenter(page);
  const hit = await captureTileAt(page, x, y);
  const anchor = tileIndex(hit) - 65;
  const plant = [0, 1, 64, 65].map((offset) => ({
    ...buildingTile(anchor + offset, "power_coal_s"), building_id: 4097, is_anchor: offset === 0,
  }));
  await emitFrame(page, { tiles: plant });
  await page.getByTestId("tool-bulldoze").click();
  await presetRefundOnNextDispatch(page, {
    treasuryCents: 5_240_000, refundCents: 240_000, clearedTiles: plant.map(({ index }) => plainTile(index)),
  });
  const before = (await getIpcStats(page)).dispatchCount;
  const dialog = page.getByTestId("bulldoze-confirm");
  await page.mouse.click(x, y);
  await expect(dialog).toBeVisible();
  await expect(page.getByTestId("bulldoze-confirm-count")).toContainText("4 格");
  expect((await getIpcStats(page)).dispatchCount).toBe(before);
  await page.getByTestId("btn-bulldoze-cancel").click();
  await expect(dialog).toBeHidden();
  expect((await getIpcStats(page)).dispatchCount).toBe(before);

  await page.mouse.click(x, y);
  await expect(dialog).toBeVisible();
  await page.getByTestId("btn-bulldoze-confirm").click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥52,400");
  const command = await page.evaluate(() => (window as Record<string, any>).__capturedCommand);
  expect(command).toEqual({ type: "BulldozeRect", start: hit, end: hit });
  expect((await getIpcStats(page)).dispatchCount).toBe(before + 1);
});
