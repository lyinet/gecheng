import { expect, test } from "@playwright/test";
import { TILE_FLAG_NO_POWER } from "../../../packages/shared-protocol/src/generated";
import { buildingTile, canvasCenter, emitFrame, getIpcStats, openApp, plainTile } from "../support";

test("预警随帧更新，定位不调用桥接，再点画布中心可查看扣分项", async ({ page }) => {
  await openApp(page);
  const strip = page.getByTestId("alert-strip");
  await expect(strip).toHaveCount(0);
  const before = await getIpcStats(page);
  await emitFrame(page, {
    finance: { deficit_warning: true },
    unemploymentBp: 1801,
    powerOutage: true,
    tiles: [4095, 0].map((index) => ({
      ...buildingTile(index, "res_lv1"), building_id: index + 1, flags: TILE_FLAG_NO_POWER,
    })),
  });
  await expect(strip.getByRole("listitem")).toHaveCount(3);
  await expect(page.getByTestId("alert-count-power_outage")).toHaveText("2 栋");
  await expect(strip).not.toContainText("0 栋");
  await expect(page.getByTestId("alert-locate-high_unemployment")).toHaveCount(0);
  await page.getByTestId("alert-locate-fiscal_deficit").click();
  await expect(page.getByTestId("finance-drawer")).toBeVisible();
  await page.getByTestId("alert-locate-power_outage").click();
  await expect(page.getByTestId("finance-drawer")).toHaveCount(0);
  await expect(page.getByTestId("tool-inspect")).toHaveAttribute("data-active", "true");
  expect((await getIpcStats(page)).invokeCount).toBe(before.invokeCount);

  await page.evaluate(() => {
    const debug = (window as Record<string, any>).__SIMCITY_DEBUG__;
    const stats = debug.getIpcStats();
    debug.mock.setBuildingInspection({
      city_epoch: stats.lastCityEpoch, state_seq: stats.lastStateSeq,
      index: 0, anchor_index: 0, building_id: 1, def_id: "res_lv1", level: 1,
      abandoned: false, residents: 8, resident_capacity: 10, jobs: 0, job_capacity: 0,
      powered: false, watered: true, land_value: 40, pollution: 0,
      good_days: 0, bad_days: 1, recover_days: 0,
      satisfaction: { tax: 10, utilities: -20, pollution: 0, employment: 10, park: 0, policy: 0, total: 50 },
    });
  });
  const center = await canvasCenter(page);
  await page.mouse.click(center.x, center.y);
  await expect(page.getByTestId("building-inspector")).toContainText("水电-20");
  await emitFrame(page, { tiles: [plainTile(0), plainTile(4095)] });
  await expect(strip).toHaveCount(0);
});

test("检查模式下再次定位关闭存档面板，财政定位始终打开抽屉", async ({ page }) => {
  await openApp(page);
  await emitFrame(page, {
    finance: { deficit_warning: true },
    powerOutage: true,
    tiles: [{ ...buildingTile(81, "res_lv1"), building_id: 1, flags: TILE_FLAG_NO_POWER }],
  });
  const locate = page.getByTestId("alert-locate-power_outage");
  await locate.click();
  await expect(page.getByTestId("tool-inspect")).toHaveAttribute("data-active", "true");
  await page.getByTestId("btn-save-slots").click();
  await expect(page.getByTestId("save-slots-panel")).toBeVisible();
  const before = await getIpcStats(page);
  await locate.click();
  await expect(page.getByTestId("save-slots-panel")).toHaveCount(0);
  await expect(page.getByTestId("tool-inspect")).toHaveAttribute("data-active", "true");

  const finance = page.getByTestId("finance-entry");
  await finance.click();
  await expect(finance).toHaveAttribute("aria-expanded", "true");
  await page.getByTestId("alert-locate-fiscal_deficit").click();
  await expect(finance).toHaveAttribute("aria-expanded", "true");
  await finance.click();
  await expect(finance).toHaveAttribute("aria-expanded", "false");
  expect((await getIpcStats(page)).invokeCount).toBe(before.invokeCount);
});
