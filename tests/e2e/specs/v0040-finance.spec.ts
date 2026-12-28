import { expect, test, type Locator, type Page } from "@playwright/test";
import type { CommandErrorCode, CommandResult, SimCommand } from "../../../packages/shared-protocol/src";
import {
  canvasCenter,
  captureTileAt,
  emitFrame,
  getIpcStats,
  openApp,
  plainTile,
  presetRefundOnNextDispatch,
  roadTile,
  tileIndex,
} from "../support";

// 薄桩回执和 HUD 分开注入，模拟 HTTP 轮询稍晚于回执。拒绝时序号不变。
async function preset(page: Page, error: CommandErrorCode | null = null) {
  await page.evaluate((error) => {
    const w = window as Record<string, any>;
    const debug = w.__SIMCITY_DEBUG__;
    w.__capturedCommand = null;
    debug.mock.setNextCommandResult((command: SimCommand): CommandResult => {
      w.__capturedCommand = command;
      const stats = debug.getIpcStats();
      return {
        ok: !error,
        command_id: stats.dispatchCount,
        city_epoch: stats.lastCityEpoch,
        state_seq: stats.lastStateSeq + (error ? 0 : 1),
        accepted_tiles: [],
        rejected_tiles: [],
        total_cost_cents: 0,
        error,
      };
    });
  }, error);
}

function captured(page: Page): Promise<SimCommand | null> {
  return page.evaluate(() => (window as Record<string, any>).__capturedCommand);
}

async function preview(slider: Locator, value: number) {
  await slider.evaluate((input: HTMLInputElement, value) => {
    input.valueAsNumber = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }, value);
}

const offer = {
  treasuryCents: -1_000_000,
  finance: { is_bankrupt: true, deficit_warning: true, emergency_aid_available: true },
};

test.beforeEach(async ({ page }) => {
  await openApp(page);
});

test("财政入口切换抽屉，跨年只显示最新 12 个月并同步国库", async ({ page }) => {
  const entry = page.getByTestId("finance-entry");
  await entry.click();
  await expect(page.getByTestId("finance-treasury")).toHaveText("¥50,000");
  const monthlyRecords = Array.from({ length: 13 }, (_, i) => ({
    year: 1 + Math.floor(i / 12),
    month: 1 + i % 12,
    residential_tax_cents: i * 100,
    commercial_tax_cents: 0,
    industrial_tax_cents: 0,
    road_upkeep_cents: 100,
    net_cents: (i - 1) * 100,
  }));
  await emitFrame(page, { treasuryCents: 1_234_500, lastMonthNetCents: 1_100, monthlyRecords });
  await expect(page.getByTestId("finance-treasury")).toHaveText("¥12,345");
  await expect(page.getByTestId("finance-last-month-net")).toHaveText("+¥11");
  const rows = page.getByTestId("finance-row");
  await expect(rows).toHaveCount(12);
  expect(await rows.evaluateAll((rs) => rs.map((r) => [r.dataset.year, r.dataset.month])))
    .toEqual(monthlyRecords.slice(1).reverse().map((r) => [String(r.year), String(r.month)]));
  await entry.click();
  await expect(page.getByTestId("finance-drawer")).toBeHidden();
});

test("暂停时五项滑块只在 change 派发单项指令，未改项为 null，随后服从 HUD", async ({ page }) => {
  await page.getByTestId("finance-entry").click();
  const finance = { tax_r: 9, tax_c: 9, tax_i: 9, budget_power: 100, budget_water: 100 };
  const cases = [
    ["tax_r", 12, { type: "SetTaxRates", r: 12, c: null, i: null }],
    ["tax_c", 0, { type: "SetTaxRates", r: null, c: 0, i: null }],
    ["tax_i", 20, { type: "SetTaxRates", r: null, c: null, i: 20 }],
    ["budget_power", 60, { type: "SetBudget", power: 60, water: null }],
    ["budget_water", 75, { type: "SetBudget", power: null, water: 75 }],
  ] as const;
  for (const [field, value, command] of cases) {
    const id = `finance-${field.replace("_", "-")}`;
    const slider = page.getByTestId(id);
    const before = await getIpcStats(page);
    await preset(page);
    await preview(slider, value);
    await expect(page.getByTestId(`${id}-value`)).toHaveText(`${value}%`);
    expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount);
    await slider.dispatchEvent("change");
    expect(await captured(page)).toEqual(command);
    expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount + 1);
    await expect(slider).toHaveAttribute("aria-busy", "false");
    await expect(slider).toHaveValue(String(value));
    finance[field] = value;
    await emitFrame(page, { finance });
    await expect(slider).toHaveValue(String(value));
  }
  // 再推送不同的权威值，防止界面一直显示本地草稿或滞留的回执值。
  await emitFrame(page);
  for (const [field] of cases) {
    await expect(page.getByTestId(`finance-${field.replace("_", "-")}`))
      .toHaveValue(field.startsWith("tax") ? "9" : "100");
  }
  await expect(page.getByTestId("speed-paused")).toHaveAttribute("data-active", "true");
});

test("鼠标拖动只在松手提交一次，方向键调整被拒后回退，Esc 不切工具", async ({ page }) => {
  await page.getByTestId("finance-entry").click();
  const slider = page.getByTestId("finance-tax-r");
  await slider.scrollIntoViewIfNeeded();
  const box = await slider.boundingBox();
  if (!box) throw new Error("住宅税滑块不可见");
  const y = box.y + box.height / 2;
  const before = await getIpcStats(page);
  await preset(page);
  await page.mouse.move(box.x + box.width * 0.45, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.7, y, { steps: 5 });
  const r = Number(await slider.inputValue());
  expect(r).toBeGreaterThan(9);
  expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount);
  await page.mouse.up();
  expect(await captured(page)).toEqual({ type: "SetTaxRates", r, c: null, i: null });
  expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount + 1);
  await emitFrame(page, { finance: { tax_r: r } });
  await preset(page, { type: "InvalidArgument", message: "税率未生效" });
  await slider.press("ArrowLeft");
  expect(await captured(page)).toEqual({ type: "SetTaxRates", r: r - 1, c: null, i: null });
  await expect(page.getByTestId("finance-tax-r-error")).toContainText("税率未生效");
  await expect(slider).toHaveValue(String(r));
  await slider.press("Escape");
  await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "true");
});

test("赤字与破产标志随帧切换，拒绝铺路后仍可调拨款、拆除并收到退款", async ({ page }) => {
  const center = await canvasCenter(page);
  const coord = await captureTileAt(page, center.x, center.y);
  const index = tileIndex(coord);
  const warning = page.getByTestId("hud-deficit-warning");
  const bankrupt = page.getByTestId("hud-bankrupt");
  await emitFrame(page, { finance: { deficit_warning: true } });
  await expect(warning).toHaveText("赤字预警");
  await expect(bankrupt).toBeHidden();
  // 拒绝回执可能先于破产 HUD。先隔离验证拒绝提示，避免 HUD 已显示提示造成误判。
  await expect(page.getByTestId("bankrupt-build-notice")).toBeHidden();
  await preset(page, { type: "Bankrupt" });
  await page.mouse.click(center.x, center.y);
  expect((await captured(page))?.type).toBe("PlaceRoadPath");
  await expect(page.getByTestId("status-toast")).toHaveText("国库已用完，无法建造");
  await expect(page.getByTestId("bankrupt-build-notice")).toContainText("仍可拆除、调整税率和拨款");
  const finance = { deficit_warning: true, is_bankrupt: true, budget_power: 100 };
  await emitFrame(page, { treasuryCents: 0, finance });
  await expect(bankrupt).toHaveText("已破产");
  await page.getByTestId("finance-entry").click();
  await expect(page.getByTestId("finance-bankrupt-notice")).toBeVisible();
  await preset(page);
  const power = page.getByTestId("finance-budget-power");
  await preview(power, 60);
  await power.dispatchEvent("change");
  expect(await captured(page)).toEqual({ type: "SetBudget", power: 60, water: null });
  finance.budget_power = 60;
  await emitFrame(page, { treasuryCents: 0, finance, tiles: [roadTile(index)] });
  await page.getByTestId("finance-close").click();
  await page.getByTestId("tool-bulldoze").click();
  await presetRefundOnNextDispatch(page, {
    treasuryCents: 3_000, refundCents: 3_000, clearedTiles: [plainTile(index)],
    finance: { ...finance, is_bankrupt: false },
  });
  await page.mouse.click(center.x, center.y);
  expect(await captured(page)).toEqual({ type: "BulldozeRect", start: coord, end: coord });
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥30");
  await expect(bankrupt).toBeHidden();
  await expect(page.getByTestId("bankrupt-build-notice")).toBeHidden();
  await expect(warning).toBeVisible();
  await emitFrame(page);
  await expect(warning).toBeHidden();
});

test("援助自动弹出，继续后可从抽屉重开，拒绝可重试，双击只派发一次领取", async ({ page }) => {
  const dialog = page.getByTestId("emergency-aid-dialog");
  const open = page.getByTestId("finance-open-aid");
  const accept = page.getByTestId("emergency-aid-accept");
  await emitFrame(page, offer);
  await expect(dialog).toBeVisible();
  await expect(accept).toHaveText("接受紧急援助（+¥20,000）");
  await dialog.getByRole("button", { name: "继续" }).click();
  await expect(dialog).toBeHidden();
  await emitFrame(page, offer);
  await page.getByTestId("finance-entry").click();
  await open.click();
  await expect(dialog).toBeVisible();
  await preset(page, { type: "InvalidArgument", message: "援助未生效" });
  await accept.click();
  await expect(page.getByTestId("emergency-aid-error")).toHaveText("援助未生效");
  const before = await getIpcStats(page);
  await preset(page);
  await accept.evaluate((button: HTMLButtonElement) => {
    button.click();
    button.click();
  });
  expect(await captured(page)).toEqual({ type: "AcceptEmergencyAid" });
  expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount + 1);
  await expect(dialog).toBeHidden();
  await expect(open).toBeHidden();
  const claimed = { treasuryCents: 1_000_000, finance: { emergency_aid_claimed: true } };
  await emitFrame(page, claimed);
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥10,000");
  await expect(page.getByTestId("finance-treasury")).toHaveText("¥10,000");
  // 故意注入资格与已领标记同时为真的异常帧，等余额更新后再检查弹窗。
  await emitFrame(page, {
    treasuryCents: 999_900, finance: { ...claimed.finance, emergency_aid_available: true },
  });
  await expect(page.getByTestId("finance-treasury")).toHaveText("¥9,999");
  await expect(dialog).toBeHidden();
  await expect(open).toBeHidden();
});

test("援助弹窗打断拖建，Esc 只关闭弹窗，同次资格不重弹", async ({ page }) => {
  const center = await canvasCenter(page);
  const before = await getIpcStats(page);
  await page.mouse.move(center.x, center.y);
  await page.mouse.down();
  await page.mouse.move(center.x + 90, center.y + 40, { steps: 4 });
  await emitFrame(page, offer);
  const dialog = page.getByTestId("emergency-aid-dialog");
  await expect(dialog).toBeVisible();
  await page.mouse.up();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await emitFrame(page, offer);
  await page.getByTestId("finance-entry").click();
  await expect(page.getByTestId("finance-open-aid")).toBeVisible();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId("tool-road")).toHaveAttribute("data-active", "true");
  expect((await getIpcStats(page)).dispatchCount).toBe(before.dispatchCount);
});
