import { expect, test, type Page } from "@playwright/test";
import { TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER } from "../../../packages/shared-protocol/src/generated";
import {
  buildingTile,
  canvasCenter,
  captureClickCommand,
  captureTileAt,
  emitFrame,
  getIpcStats,
  openApp,
  plainTile,
  presetRefundOnNextDispatch,
  setPowerOverlay,
  setTileInspection,
  setWaterOverlay,
  tileIndex,
} from "../support";

function drawCalls(page: Page): Promise<number> {
  return page.evaluate(() => new Promise<number>((resolve) => {
    requestAnimationFrame(() => resolve((window as Record<string, any>).__SIMCITY_DEBUG__.getFpsStats().drawCalls));
  }));
}

test("市政水塔按 R 旋转，单击只派发一次带朝向的放置命令", async ({ page }) => {
  await openApp(page);
  const { x, y } = await canvasCenter(page);
  const anchor = await captureTileAt(page, x, y);
  const before = (await getIpcStats(page)).dispatchCount;
  const tower = page.getByTestId("tool-water-tower");
  await tower.click();
  await expect(tower).toHaveAttribute("data-active", "true");
  await page.mouse.move(x, y);
  const preview = page.getByTestId("build-preview");
  await expect(preview).toHaveAttribute("data-rotation", "0");
  await page.keyboard.press("r");
  await expect(preview).toHaveAttribute("data-rotation", "1");
  await expect(preview).toContainText("市政水塔 1×1 · 朝向 90°");
  expect((await getIpcStats(page)).dispatchCount).toBe(before);
  expect(await captureClickCommand(page, x, y)).toEqual({
    type: "PlaceBuilding", def_id: "water_tower_s", anchor, rotation: 1,
  });
  expect((await getIpcStats(page)).dispatchCount).toBe(before + 1);
});

test("顶栏供水供需随帧变化，缺水和缺电告警独立显示与消失", async ({ page }) => {
  await openApp(page);
  const totals = page.getByTestId("hud-water");
  const warning = page.getByTestId("hud-water-outage");
  const powerWarning = page.getByTestId("hud-power-outage");
  await expect(warning).toBeHidden();
  await emitFrame(page, { waterSupply: 60, waterDemand: 80, waterOutage: true, powerOutage: true });
  await expect(totals).toHaveText("60 / 80");
  await expect(warning).toHaveText("有建筑缺水");
  await expect(powerWarning).toHaveText("有建筑缺电");
  await emitFrame(page, { waterSupply: 200, waterDemand: 80, waterOutage: false, powerOutage: true });
  await expect(totals).toHaveText("200 / 80");
  await expect(warning).toBeHidden();
  await expect(powerWarning).toBeVisible();
});

test("电力与供水互斥，切换只增加一个绘制调用，版本与城市变化只重拉当前图层", async ({ page }) => {
  await openApp(page);
  const power = page.getByTestId("toggle-power-overlay");
  const water = page.getByTestId("toggle-water-overlay");
  const requests = async () => {
    const stats = await getIpcStats(page);
    return [stats.powerOverlayCount, stats.waterOverlayCount];
  };
  const base = await drawCalls(page);
  const checkLayer = async (active: "power" | "water" | null) => {
    for (const [layer, toggle] of [["power", power], ["water", water]] as const) {
      await expect(toggle).toHaveAttribute("aria-pressed", String(active === layer));
      await expect(toggle).toHaveAttribute("data-active", String(active === layer));
    }
    await expect.poll(() => drawCalls(page)).toBe(base + (active ? 1 : 0));
  };
  await emitFrame(page, { overlayRev: 1 });
  await checkLayer(null);
  expect(await requests()).toEqual([0, 0]);
  await setPowerOverlay(page, [[2080, 255], [2081, 192]]);
  await setWaterOverlay(page, [[2080, 255], [2081, 192], [2082, 64]]);
  await power.click();
  await checkLayer("power");
  expect(await requests()).toEqual([1, 0]);
  await water.click();
  await checkLayer("water");
  expect(await requests()).toEqual([1, 1]);
  await emitFrame(page, { overlayRev: 1, tick: 1 });
  await emitFrame(page, { overlayRev: 1, tiles: [plainTile(2082)] });
  expect(await requests()).toEqual([1, 1]);
  await emitFrame(page, { overlayRev: 2 });
  expect(await requests()).toEqual([1, 2]);
  await power.click();
  await checkLayer("power");
  expect(await requests()).toEqual([2, 2]);
  await water.click();
  await checkLayer("water");
  expect(await requests()).toEqual([2, 3]);

  const epoch = (await getIpcStats(page)).lastCityEpoch;
  await page.evaluate(() => (window as Record<string, any>).__SIMCITY_DEBUG__.mock.reset());
  await page.getByTestId("speed-x1").click();
  await expect.poll(requests).toEqual([2, 4]);
  expect((await getIpcStats(page)).lastCityEpoch).toBe(epoch + 1);
  await checkLayer("water");
  await water.click();
  await checkLayer(null);
  await emitFrame(page, { overlayRev: 3 });
  expect(await requests()).toEqual([2, 4]);
});

test("跳帧重同步期间连续切层，快照到达前不请求，随后只绘制最后选中的图层", async ({ page }) => {
  await openApp(page);
  const base = await drawCalls(page);
  const power = page.getByTestId("toggle-power-overlay");
  const water = page.getByTestId("toggle-water-overlay");
  await power.click();
  await expect.poll(() => drawCalls(page)).toBe(base + 1);

  // 在同一次事件循环内制造跳号并连续点击，确保全量快照的回调尚未运行。
  const during = await page.evaluate(() => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    const stats = debug.getIpcStats();
    debug.mock.emitStateFrame({
      city_epoch: stats.lastCityEpoch, state_seq: stats.lastStateSeq + 2, overlay_rev: 0, dirty_tiles: [],
      hud: {
        tick: 0, treasury_cents: 5_000_000, last_month_net_cents: 0,
        jobs_industrial_raw: 0, displaced_jobs: 0, jobs_ai: 0, effective_jobs: 0,
      },
    });
    const click = (layer: string) =>
      document.querySelector<HTMLButtonElement>(`[data-testid="toggle-${layer}-overlay"]`)!.click();
    click("water");
    click("power");
    click("power");
    click("water");
    return debug.getIpcStats();
  });
  expect(during).toMatchObject({ resyncCount: 1, powerOverlayCount: 1, waterOverlayCount: 0 });
  await expect.poll(() => getIpcStats(page)).toMatchObject({ powerOverlayCount: 1, waterOverlayCount: 1 });
  await expect(power).toHaveAttribute("aria-pressed", "false");
  await expect(water).toHaveAttribute("aria-pressed", "true");
  await expect.poll(() => drawCalls(page)).toBe(base + 1);

  // 在一次 React 提交前切向电力再关闭，刚发出的电力请求也不能重建网格。
  await power.evaluate((button: HTMLButtonElement) => {
    button.click();
    button.click();
  });
  await expect(power).toHaveAttribute("aria-pressed", "false");
  await expect(water).toHaveAttribute("aria-pressed", "false");
  expect(await getIpcStats(page)).toMatchObject({ powerOverlayCount: 2, waterOverlayCount: 1 });
  await expect.poll(() => drawCalls(page)).toBe(base);
});

test("检查器显示已供水与缺水明细，水滴和闪电可并排出现并独立消失", async ({ page }) => {
  await openApp(page);
  const { x, y } = await canvasCenter(page);
  const index = tileIndex(await captureTileAt(page, x, y));
  const tile = { ...buildingTile(index, "res_lv1"), building_id: 77 };
  const building = { building_id: 77, anchor_index: index, is_source: false };
  const watered = {
    component_id: 25, supply: 200, demand: 80, allocated: 80, has_outage: false, is_island_outage: false,
    building: { ...building, watered: true, is_unwatered_load: false },
  };
  await emitFrame(page, { tiles: [tile] });
  await setTileInspection(page, index, null, watered);
  await page.getByTestId("tool-inspect").click();
  await page.mouse.click(x, y);
  const panel = page.getByTestId("power-inspector").getByRole("region", { name: "供水" });
  const value = (label: string) => panel.getByText(label, { exact: true }).locator("+ dd");
  await expect(value("供给 / 需求")).toHaveText("200 / 80");
  await expect(value("已分配")).toHaveText("80");
  await expect(value("已供水")).toHaveText("是");
  await expect(value("缺水负荷")).toHaveText("否");
  const base = await drawCalls(page);

  await setTileInspection(page, index, null, {
    component_id: index, supply: 0, demand: 10, allocated: 0, has_outage: true, is_island_outage: true,
    building: { ...building, watered: false, is_unwatered_load: true },
  });
  await emitFrame(page, { tiles: [{ ...tile, flags: TILE_FLAG_NO_WATER }], overlayRev: 1 });
  await expect(value("已供水")).toHaveText("否");
  await expect(value("缺水负荷")).toHaveText("是");
  await expect(value("孤岛缺水")).toHaveText("是");
  await expect(value("已分配")).toHaveText("0");
  await expect.poll(() => drawCalls(page)).toBe(base + 1);
  await emitFrame(page, { tiles: [{ ...tile, flags: TILE_FLAG_NO_WATER | TILE_FLAG_NO_POWER }], overlayRev: 1 });
  await expect.poll(() => drawCalls(page)).toBe(base + 2);
  await setTileInspection(page, index, null, watered);
  await emitFrame(page, { tiles: [{ ...tile, flags: TILE_FLAG_NO_POWER }], overlayRev: 2 });
  await expect(value("已供水")).toHaveText("是");
  await expect.poll(() => drawCalls(page)).toBe(base + 1);
  await emitFrame(page, { tiles: [tile], overlayRev: 2 });
  await expect.poll(() => drawCalls(page)).toBe(base);
  await emitFrame(page, { tiles: [plainTile(index)], overlayRev: 3 });
  await expect(panel).toBeHidden();
});

test("推土机拆除水塔需确认，取消零派发，确认只发一次原矩形", async ({ page }) => {
  await openApp(page);
  const { x, y } = await canvasCenter(page);
  const hit = await captureTileAt(page, x, y);
  const index = tileIndex(hit);
  await emitFrame(page, { tiles: [{ ...buildingTile(index, "water_tower_s"), building_id: 4097 }] });
  await page.getByTestId("tool-bulldoze").click();
  await presetRefundOnNextDispatch(page, {
    treasuryCents: 5_060_000, refundCents: 60_000, clearedTiles: [plainTile(index)],
  });
  const before = (await getIpcStats(page)).dispatchCount;
  const dialog = page.getByTestId("bulldoze-confirm");
  await page.mouse.click(x, y);
  await expect(dialog).toBeVisible();
  await expect(page.getByTestId("bulldoze-confirm-count")).toContainText("1 格（含市政水塔）");
  expect((await getIpcStats(page)).dispatchCount).toBe(before);
  await page.getByTestId("btn-bulldoze-cancel").click();
  await expect(dialog).toBeHidden();
  expect((await getIpcStats(page)).dispatchCount).toBe(before);
  await page.mouse.click(x, y);
  await expect(dialog).toBeVisible();
  await page.getByTestId("btn-bulldoze-confirm").click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,600");
  const command = await page.evaluate(() => (window as Record<string, any>).__capturedCommand);
  expect(command).toEqual({ type: "BulldozeRect", start: hit, end: hit });
  expect((await getIpcStats(page)).dispatchCount).toBe(before + 1);
});
