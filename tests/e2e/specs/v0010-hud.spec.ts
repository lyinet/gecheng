import { expect, test } from "@playwright/test";
import { emitFrame, openApp } from "../support";

/**
 * v0.0.1.0 验收 1/3 的浏览器层：顶栏 RCI 三柱需求与失业率。
 * 前端只照帧显示、不计算规则（D-T-16）：薄桩默认需求 0、失业率 0.0%，
 * 注入值原样透传；数值换算按接口确认 §7 定死（bp → 百分数保留 1 位小数）。
 */

/** 读取 testid 文本并归一化 Unicode 负号（−），取最后一个整数作为显示值。 */
async function readValue(page: import("@playwright/test").Page, testId: string): Promise<string> {
  const text = ((await page.getByTestId(testId).textContent()) ?? "").replace("−", "-");
  const numbers = text.match(/-?\d+/g);
  const last = numbers?.[numbers.length - 1];
  return last ?? text.trim();
}

test.describe("顶栏 RCI 三柱需求", () => {
  test("默认三柱都有 testid 且照薄桩默认值显示 0", async ({ page }) => {
    await openApp(page);
    await expect(page.getByTestId("hud-demand-r")).toBeVisible();
    await expect(page.getByTestId("hud-demand-c")).toBeVisible();
    await expect(page.getByTestId("hud-demand-i")).toBeVisible();
    expect(await readValue(page, "hud-demand-r")).toBe("0");
    expect(await readValue(page, "hud-demand-c")).toBe("0");
    expect(await readValue(page, "hud-demand-i")).toBe("0");
  });

  test("注入帧后三柱原样透传（验收 1：40/20/20 与 −60/100/100）", async ({ page }) => {
    await openApp(page);
    await emitFrame(page, { demandR: 40, demandC: 20, demandI: 20 });
    expect(await readValue(page, "hud-demand-r")).toBe("40");
    expect(await readValue(page, "hud-demand-c")).toBe("20");
    expect(await readValue(page, "hud-demand-i")).toBe("20");

    await emitFrame(page, { demandR: -60, demandC: 100, demandI: 100 });
    expect(await readValue(page, "hud-demand-r")).toBe("-60");
    expect(await readValue(page, "hud-demand-c")).toBe("100");
    expect(await readValue(page, "hud-demand-i")).toBe("100");
  });
});

test.describe("顶栏失业率", () => {
  test("默认 0.0%", async ({ page }) => {
    await openApp(page);
    await expect(page.getByTestId("hud-unemployment")).toHaveText("0.0%");
  });

  test("bp 换算百分数保留 1 位小数：500/1666/10000", async ({ page }) => {
    await openApp(page);

    await emitFrame(page, { unemploymentBp: 500 });
    await expect(page.getByTestId("hud-unemployment")).toHaveText("5.0%");

    await emitFrame(page, { unemploymentBp: 1_666 });
    await expect(page.getByTestId("hud-unemployment")).toHaveText("16.6%");

    await emitFrame(page, { unemploymentBp: 10_000 });
    await expect(page.getByTestId("hud-unemployment")).toHaveText("100.0%");
  });

  test("与需求同帧注入时互不覆盖", async ({ page }) => {
    await openApp(page);
    await emitFrame(page, { unemploymentBp: 1_000, demandR: 40, demandC: 20, demandI: 20 });
    await expect(page.getByTestId("hud-unemployment")).toHaveText("10.0%");
    expect(await readValue(page, "hud-demand-r")).toBe("40");
    expect(await readValue(page, "hud-demand-c")).toBe("20");
    expect(await readValue(page, "hud-demand-i")).toBe("20");
  });
});