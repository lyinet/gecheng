import { expect, test, type Page } from "@playwright/test";
import { emitFrame, getIpcStats, openApp, type MonthRecordLike } from "../support";

/**
 * v0.0.0.4 验收 6 的浏览器层（财政抽屉）与验收 2 的顶栏；
 * v0.0.10.0 起月度表在工业税后增加 AI 附加税，
 * 数据单元格照 `MonthRecord` 原样显示、前端不重算净收支。
 */

async function openFinanceDrawer(page: Page): Promise<void> {
  await page.getByTestId("finance-entry").click();
  await expect(page.getByTestId("finance-drawer")).toBeVisible();
}

function months(page: Page) {
  return page.getByTestId("finance-row");
}

test.describe("财政抽屉：开关与纯前端行为（验收 6）", () => {
  test("顶栏有财政入口，默认不渲染抽屉", async ({ page }) => {
    await openApp(page);
    await expect(page.getByTestId("finance-entry")).toBeVisible();
    await expect(page.getByTestId("finance-drawer")).toHaveCount(0);
  });

  test("点入口打开抽屉，关闭按钮收起且不全页面跳转", async ({ page }) => {
    await openApp(page);
    await openFinanceDrawer(page);
    await expect(page.getByTestId("finance-close")).toBeVisible();
    await page.getByTestId("finance-close").click();
    await expect(page.getByTestId("finance-drawer")).toHaveCount(0);
    await expect(page).toHaveURL(/index\.html\?e2e=1$/);
  });

  test("开抽屉不发 IPC、不改倍速与日期", async ({ page }) => {
    await openApp(page);
    const before = await getIpcStats(page);
    await openFinanceDrawer(page);
    await page.getByTestId("finance-close").click();
    const after = await getIpcStats(page);
    expect(after.invokeCount).toBe(before.invokeCount);
    expect(after.dispatchCount).toBe(before.dispatchCount);
    await expect(page.getByTestId("hud-date")).toHaveText("第 1 年 1 月 1 日");
    await expect(page.getByTestId("speed-paused")).toHaveAttribute("data-active", "true");
  });

  test("抽屉打开时画布变窄：1440×760 下宽约 1100（占比 ≥ 70%）", async ({ page }) => {
    await openApp(page);
    const beforeBox = await page.getByTestId("game-canvas").boundingBox();
    expect(beforeBox?.width ?? 0).toBeGreaterThan(1400);

    await openFinanceDrawer(page);
    await expect(page.getByTestId("finance-drawer")).toHaveCSS("width", "340px");
    const afterBox = await page.getByTestId("game-canvas").boundingBox();
    expect(afterBox?.width ?? 0).toBeGreaterThanOrEqual(1090);
    expect(afterBox?.width ?? 9999).toBeLessThanOrEqual(1100);
    const hudBox = await page.locator(".hud-bar").boundingBox();
    expect(hudBox?.height ?? 999).toBeLessThanOrEqual(48);
    const ratio = (afterBox!.width * afterBox!.height) / (1440 * 760);
    expect(ratio).toBeGreaterThanOrEqual(0.7);
  });
});

test.describe("财政抽屉：月度表（验收 6）", () => {
  test("没有月结记录时显示空提示，不渲染数据行", async ({ page }) => {
    await openApp(page);
    await emitFrame(page, { monthlyRecords: [] });
    await openFinanceDrawer(page);
    await expect(page.getByTestId("finance-empty")).toHaveText("还没有月结记录");
    await expect(months(page)).toHaveCount(0);
    await expect(page.getByTestId("finance-table")).toBeVisible();
  });

  test("七列表头齐全且列序固定（含商业税、工业税、AI 附加税）", async ({ page }) => {
    await openApp(page);
    await emitFrame(page, { monthlyRecords: [] });
    await openFinanceDrawer(page);
    await expect(page.getByTestId("finance-col-commercial-tax")).toHaveText("商业税");
    await expect(page.getByTestId("finance-col-industrial-tax")).toHaveText("工业税");
    await expect(page.getByTestId("finance-col-ai-tax")).toHaveText("AI 附加税");
    await expect(page.locator("thead th")).toHaveText([
      "月份",
      "住宅税",
      "商业税",
      "工业税",
      "AI 附加税",
      "道路维护",
      "净收支",
    ]);
  });

  test("七列照记录原样显示，含 AI 附加税且净收支不重算", async ({ page }) => {
    await openApp(page);
    // v0.0.1.0 验收 3 的浏览器层：几个数故意对不上，表格照这几个数显示、不自己加减。
    await emitFrame(page, {
      monthlyRecords: [
        {
          year: 1,
          month: 1,
          residential_tax_cents: 12_300,
          commercial_tax_cents: 4_500,
          industrial_tax_cents: 6_700,
          ai_tax_cents: 150_000,
          road_upkeep_cents: 800,
          net_cents: 99_900,
        },
      ],
    });
    await openFinanceDrawer(page);

    const rows = months(page);
    await expect(rows).toHaveCount(1);
    await expect(rows.nth(0)).toHaveAttribute("data-year", "1");
    await expect(rows.nth(0)).toHaveAttribute("data-month", "1");
    const cells = rows.nth(0).locator("td");
    await expect(cells.nth(0)).toHaveText("第 1 年 1 月");
    await expect(cells.nth(1)).toHaveText("¥123");
    await expect(cells.nth(2)).toHaveText("¥45");
    await expect(cells.nth(3)).toHaveText("¥67");
    await expect(cells.nth(4)).toHaveText("¥1,500");
    await expect(cells.nth(5)).toHaveText("¥8");
    await expect(cells.nth(6)).toHaveText("+¥999");
    await expect(page.getByTestId("finance-empty")).toHaveCount(0);
  });

  test("展示倒序（最新在最上），最多 12 行", async ({ page }) => {
    await openApp(page);
    // 内核按时间升序给记录；这里故意多注入 2 条，验证前端兜底只显示最新 12 行。
    const records: MonthRecordLike[] = [];
    for (let month = 1; month <= 14; month += 1) {
      const year = month <= 12 ? 1 : 2;
      const monthOfYear = month <= 12 ? month : month - 12;
      records.push({
        year,
        month: monthOfYear,
        residential_tax_cents: month * 100,
        commercial_tax_cents: month * 10,
        industrial_tax_cents: month * 20,
        road_upkeep_cents: 50,
        net_cents: month * 100 - 50,
      });
    }
    await emitFrame(page, { monthlyRecords: records });
    await openFinanceDrawer(page);

    const rows = months(page);
    await expect(rows).toHaveCount(12);
    await expect(rows.nth(0)).toHaveAttribute("data-year", "2");
    await expect(rows.nth(0)).toHaveAttribute("data-month", "2");
    await expect(rows.nth(11)).toHaveAttribute("data-year", "1");
    await expect(rows.nth(11)).toHaveAttribute("data-month", "3");
  });

  test("新帧替换表格内容，表中的数值随帧更新", async ({ page }) => {
    await openApp(page);
    // S1 第 1 月：税 ¥151/¥82/¥118、维护 ¥120、净 +¥232（formatYuan 向下取整）。
    await emitFrame(page, {
      monthlyRecords: [
        {
          year: 1,
          month: 1,
          residential_tax_cents: 15_180,
          commercial_tax_cents: 8_208,
          industrial_tax_cents: 11_880,
          road_upkeep_cents: 12_000,
          net_cents: 23_268,
        },
      ],
    });
    await openFinanceDrawer(page);
    const firstRow = months(page).first();
    await expect(firstRow.locator("td").nth(1)).toHaveText("¥151");
    await expect(firstRow.locator("td").nth(2)).toHaveText("¥82");
    await expect(firstRow.locator("td").nth(3)).toHaveText("¥118");
    await expect(firstRow.locator("td").nth(4)).toHaveText("¥0");
    await expect(firstRow.locator("td").nth(5)).toHaveText("¥120");
    await expect(firstRow.locator("td").nth(6)).toHaveText("+¥232");

    await emitFrame(page, {
      monthlyRecords: [
        {
          year: 1,
          month: 1,
          residential_tax_cents: 15_180,
          commercial_tax_cents: 8_208,
          industrial_tax_cents: 11_880,
          road_upkeep_cents: 12_000,
          net_cents: 23_268,
        },
        {
          year: 1,
          month: 2,
          residential_tax_cents: 133_140,
          commercial_tax_cents: 34_632,
          industrial_tax_cents: 51_192,
          ai_tax_cents: 105_000,
          road_upkeep_cents: 12_000,
          net_cents: 206_964,
        },
      ],
    });
    await expect(months(page)).toHaveCount(2);
    const newest = months(page).first();
    await expect(newest).toHaveAttribute("data-month", "2");
    await expect(newest.locator("td").nth(1)).toHaveText("¥1,331");
    await expect(newest.locator("td").nth(2)).toHaveText("¥346");
    await expect(newest.locator("td").nth(3)).toHaveText("¥511");
    await expect(newest.locator("td").nth(4)).toHaveText("¥1,050");
    await expect(newest.locator("td").nth(6)).toHaveText("+¥2,069");
  });
});

test.describe("顶栏「上月净收支」照帧显示（验收 2）", () => {
  test("首次月结前 ¥0，注入后照帧显示", async ({ page }) => {
    await openApp(page);
    await expect(page.getByTestId("hud-net-income")).toHaveText("¥0");

    await emitFrame(page, { lastMonthNetCents: 23_268 });
    await expect(page.getByTestId("hud-net-income")).toHaveText("+¥232");

    await emitFrame(page, { lastMonthNetCents: 206_964 });
    await expect(page.getByTestId("hud-net-income")).toHaveText("+¥2,069");
  });
});
