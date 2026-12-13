import { expect, test } from "@playwright/test";
import {
  buildingTile,
  canvasCenter,
  captureTileAt,
  dragAndCapture,
  emitFrame,
  openApp,
  roadTile,
  zoneTile,
  type CapturedCoord,
  type TileLike,
} from "../support";

/**
 * v0.0.0.3 验收 1、4 的浏览器层（P0-06）：
 * 只验前端发出的 PlaceZoneRect、预览价、人口/外观显示与实例化字段；
 * 扣款、冲突、成长、开工名额等规则由 cargo 的 v0003_acceptance.rs 覆盖（D-T-16）。
 */

function formatYuan(cents: number): string {
  return Math.trunc(cents / 100).toLocaleString("en-US");
}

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

test.describe("住宅区划（验收 1、4）", () => {
  test("拖框只发 1 条 PlaceZoneRect，两角与预览价正确", async ({ page }) => {
    await openApp(page);
    await page.getByTestId("tool-zone-residential").click();
    await expect(page.getByTestId("tool-zone-residential")).toHaveAttribute("data-active", "true");

    const from = await canvasCenter(page);
    const to = { x: from.x + 160, y: from.y + 100 };
    const startTile = await captureTileAt(page, from.x, from.y);
    const endTile = await captureTileAt(page, to.x, to.y);
    const area = rectArea(startTile, endTile);

    let previewText = "";
    const command = await dragAndCapture(page, from, to, {
      during: async () => {
        const preview = page.getByTestId("build-preview");
        await expect(preview).toBeVisible();
        previewText = (await preview.textContent()) ?? "";
      },
    });

    expect(command.type).toBe("PlaceZoneRect");
    expect(command.zone).toBe("residential");
    expect(command.start).toEqual(startTile);
    expect(command.end).toEqual(endTile);
    expect(previewText).toContain(formatYuan(area * 5_000));
  });

  test("预览价只算空平地：压着道路/区划的格跳过", async ({ page }) => {
    await openApp(page);
    await page.getByTestId("tool-zone-residential").click();
    const from = await canvasCenter(page);
    const to = { x: from.x + 160, y: from.y + 100 };
    const startTile = await captureTileAt(page, from.x, from.y);
    const endTile = await captureTileAt(page, to.x, to.y);
    const area = rectArea(startTile, endTile);

    const middle = {
      x: Math.floor((startTile.x + endTile.x) / 2),
      y: Math.floor((startTile.y + endTile.y) / 2),
    };
    await emitFrame(page, { tiles: [roadTile(middle.y * 64 + middle.x)] });

    let previewText = "";
    await dragAndCapture(page, from, to, {
      during: async () => {
        const preview = page.getByTestId("build-preview");
        await expect(preview).toBeVisible();
        previewText = (await preview.textContent()) ?? "";
      },
    });
    expect(previewText).toContain(formatYuan((area - 1) * 5_000));
    expect(previewText).not.toContain(formatYuan(area * 5_000));
  });

  test("薄桩回 InsufficientFunds 时提示“资金不足（还差 ¥566）”", async ({ page }) => {
    await openApp(page);
    await page.getByTestId("tool-zone-residential").click();
    await page.evaluate(() => {
      const w = window as Record<string, any>;
      w.__SIMCITY_DEBUG__.mock.setNextCommandResult({
        ok: false,
        command_id: 1,
        city_epoch: 1,
        state_seq: 0,
        accepted_tiles: [],
        rejected_tiles: [],
        total_cost_cents: 0,
        error: { type: "InsufficientFunds", needed_cents: 180_000, available_cents: 123_400 },
      });
    });
    const from = await canvasCenter(page);
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + 120, from.y + 80, { steps: 8 });
    await page.mouse.up();

    const toast = page.getByTestId("status-toast");
    await expect(toast).toBeVisible();
    await expect(toast).toHaveText("资金不足（还差 ¥566）");
  });

  test("顶栏人口照帧显示，与地块数无关", async ({ page }) => {
    await openApp(page);
    await emitFrame(page, { population: 10, tiles: [] });
    await expect(page.getByTestId("hud-population")).toContainText("10");

    await emitFrame(page, {
      population: 7,
      tiles: [zoneTile(20 * 64 + 20), zoneTile(20 * 64 + 21), zoneTile(20 * 64 + 22)],
    });
    await expect(page.getByTestId("hud-population")).toContainText("7");
  });

  test("1 栋与 100 栋 Lv1 住宅 DrawCall 相同、实例数增加", async ({ page }) => {
    await openApp(page);
    const base = 20 * 64 + 10;
    await emitFrame(page, { tiles: [buildingTile(base, "res_lv1")] });
    await page.waitForTimeout(250);
    const one = await page.evaluate(() => {
      const w = window as Record<string, any>;
      return w.__SIMCITY_DEBUG__.getFpsStats();
    });

    const more: TileLike[] = [];
    for (let y = 20; y <= 24; y += 1) {
      for (let x = 10; x <= 29; x += 1) {
        const index = y * 64 + x;
        if (index !== base) more.push(buildingTile(index, "res_lv1"));
      }
    }
    expect(more).toHaveLength(99);
    await emitFrame(page, { tiles: more });
    await page.waitForTimeout(250);
    const hundred = await page.evaluate(() => {
      const w = window as Record<string, any>;
      return w.__SIMCITY_DEBUG__.getFpsStats();
    });

    expect(hundred.drawCalls).toBe(one.drawCalls);
    expect(hundred.instanceCount).toBe(one.instanceCount + 99);
  });
});

test.describe("商业/工业区划工具（v0.0.1.0 验收 6）", () => {
  test("建造浮岛有商业/工业工具，选中态互斥", async ({ page }) => {
    await openApp(page);
    await expect(page.getByTestId("tool-zone-commercial")).toBeVisible();
    await expect(page.getByTestId("tool-zone-industrial")).toBeVisible();

    await page.getByTestId("tool-zone-commercial").click();
    await expect(page.getByTestId("tool-zone-commercial")).toHaveAttribute("data-active", "true");
    await expect(page.getByTestId("tool-zone-residential")).toHaveAttribute("data-active", "false");

    await page.getByTestId("tool-zone-industrial").click();
    await expect(page.getByTestId("tool-zone-industrial")).toHaveAttribute("data-active", "true");
    await expect(page.getByTestId("tool-zone-commercial")).toHaveAttribute("data-active", "false");
  });

  test("商业涂刷拖框只发 1 条 PlaceZoneRect，¥50/格、4×4 扣 ¥800", async ({ page }) => {
    await openApp(page);
    await page.getByTestId("tool-zone-commercial").click();
    const from = await canvasCenter(page);
    const to = { x: from.x + 160, y: from.y + 160 };
    const startTile = await captureTileAt(page, from.x, from.y);
    const endTile = await captureTileAt(page, to.x, to.y);
    const area = rectArea(startTile, endTile);

    let previewText = "";
    const command = await dragAndCapture(page, from, to, {
      during: async () => {
        const preview = page.getByTestId("build-preview");
        await expect(preview).toBeVisible();
        previewText = (await preview.textContent()) ?? "";
      },
    });

    expect(command.type).toBe("PlaceZoneRect");
    expect(command.zone).toBe("commercial");
    expect(command.start).toEqual(startTile);
    expect(command.end).toEqual(endTile);
    expect(previewText).toContain(formatYuan(area * 5_000));
  });

  test("工业涂刷按工业区发指令，预览价同为 ¥50/格", async ({ page }) => {
    await openApp(page);
    await page.getByTestId("tool-zone-industrial").click();
    const from = await canvasCenter(page);
    const to = { x: from.x - 120, y: from.y + 80 };
    const startTile = await captureTileAt(page, from.x, from.y);
    const endTile = await captureTileAt(page, to.x, to.y);
    const area = rectArea(startTile, endTile);

    let previewText = "";
    const command = await dragAndCapture(page, from, to, {
      during: async () => {
        previewText = (await page.getByTestId("build-preview").textContent()) ?? "";
      },
    });

    expect(command.type).toBe("PlaceZoneRect");
    expect(command.zone).toBe("industrial");
    expect(command.start).toEqual(startTile);
    expect(command.end).toEqual(endTile);
    expect(previewText).toContain(formatYuan(area * 5_000));
  });

  // 每个 def_id 单独一条用例（各自新页面）：薄桩帧是增量语义，同一页面里前一轮的 100 格
  // com_lv1 会被后一轮 ind_lv1 覆盖，com 桶随之隐藏，DrawCall 会因“桶数变化”而假跌一次。
  // 只有从空城基线各测一次 1 vs 100，才符合验收条 6 的「DrawCall 不变、实例数增加」。
  for (const defId of ["com_lv1", "ind_lv1"] as const) {
    test(`${defId} 落成外观：1 与 100 栋 DrawCall 相同、实例数 +99`, async ({ page }) => {
      await openApp(page);
      const base = 20 * 64 + 10;

      await emitFrame(page, { tiles: [buildingTile(base, defId)] });
      await page.waitForTimeout(250);
      const one = await page.evaluate(() => {
        const w = window as Record<string, any>;
        return w.__SIMCITY_DEBUG__.getFpsStats();
      });

      const more: TileLike[] = [];
      for (let y = 20; y <= 24; y += 1) {
        for (let x = 10; x <= 29; x += 1) {
          const index = y * 64 + x;
          if (index !== base) more.push(buildingTile(index, defId));
        }
      }
      await emitFrame(page, { tiles: more });
      await page.waitForTimeout(250);
      const hundred = await page.evaluate(() => {
        const w = window as Record<string, any>;
        return w.__SIMCITY_DEBUG__.getFpsStats();
      });

      expect(hundred.drawCalls, `${defId} 的 DrawCall 不随数量增加`).toBe(one.drawCalls);
      expect(hundred.instanceCount).toBe(one.instanceCount + 99);
    });
  }
});
