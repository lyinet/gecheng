import { describe, expect, it } from "vitest";
import { formatMonthLabel, formatYuan, selectRecentMonthlyRecords } from "@gecheng/renderer";
import type { MonthRecord } from "@gecheng/shared-protocol";

/**
 * v0.0.0.4 验收 1 / 6 前端单测（金额显示、月份标签、表格倒序）。
 *
 * 裁决口径（接口确认 §2.2、§7）：
 * - 负数金额沿用现有 `formatYuan` 的做法，绝对值向下取整再加符号
 *   （−1,720 分 →「-¥17」），不改已上线显示代码；
 * - 月份标签照记录的 year / month 显示「第 Y 年 M 月」，不自己换算；
 * - 月度表按时间倒序、最多 12 行，上游记录是内核时间升序。
 *
 * 约定：`formatMonthLabel` 与 `selectRecentMonthlyRecords` 由前端在
 * `packages/renderer` 里提供并从 `@gecheng/renderer` 具名导出（测试先行契约，
 * 与 v0.0.0.3 的 build-math 纯函数同样处理）。
 */

function record(
  year: number,
  month: number,
  taxCents: number,
  upkeepCents: number,
): MonthRecord {
  return {
    year,
    month,
    residential_tax_cents: taxCents,
    commercial_tax_cents: 0,
    industrial_tax_cents: 0,
    ai_tax_cents: 0,
    road_upkeep_cents: upkeepCents,
    net_cents: taxCents - upkeepCents,
  };
}

describe("formatYuan：本版验收的金额显示（分 → 元，绝对值向下取整）", () => {
  it("正数与 0", () => {
    expect(formatYuan(8_000)).toBe("¥80");
    expect(formatYuan(0)).toBe("¥0");
    expect(formatYuan(4_448_280)).toBe("¥44,482");
    expect(formatYuan(44_500)).toBe("¥445");
    expect(formatYuan(99_900)).toBe("¥999");
  });

  it("负数按绝对值向下取整再加负号", () => {
    expect(formatYuan(-1_720)).toBe("-¥17");
    expect(formatYuan(-89_800)).toBe("-¥898");
    expect(formatYuan(-100)).toBe("-¥1");
    // −17.20 元显示 -¥17（不是四舍五入的 -¥18）。
    expect(formatYuan(-1_799)).toBe("-¥17");
  });
});

describe("formatMonthLabel：照记录的年、月显示（验收 6）", () => {
  it("不换算、不补零", () => {
    expect(formatMonthLabel(1, 1)).toBe("第 1 年 1 月");
    expect(formatMonthLabel(1, 12)).toBe("第 1 年 12 月");
    expect(formatMonthLabel(2, 3)).toBe("第 2 年 3 月");
  });
});

describe("selectRecentMonthlyRecords：按时间倒序、最多 12 行（验收 6）", () => {
  it("升序输入 → 最新在最上", () => {
    const records = [record(1, 1, 8_280, 10_000), record(1, 2, 18_000, 10_000)];
    const rows = selectRecentMonthlyRecords(records);
    expect(rows.map((r) => `${r.year}-${r.month}`)).toEqual(["1-2", "1-1"]);
  });

  it("最多 12 行：14 个月只留最新 12 个（最早第 1 年 3 月）", () => {
    const records: MonthRecord[] = [];
    for (let month = 1; month <= 14; month += 1) {
      const year = month <= 12 ? 1 : 2;
      const monthOfYear = month <= 12 ? month : month - 12;
      records.push(record(year, monthOfYear, month * 100, 50));
    }
    const rows = selectRecentMonthlyRecords(records);
    expect(rows).toHaveLength(12);
    expect(`${rows[0]?.year}-${rows[0]?.month}`).toBe("2-2");
    expect(`${rows[11]?.year}-${rows[11]?.month}`).toBe("1-3");
  });

  it("空表与满 12 行", () => {
    expect(selectRecentMonthlyRecords([])).toEqual([]);
    const records: MonthRecord[] = [];
    for (let month = 1; month <= 12; month += 1) {
      records.push(record(1, month, month * 100, 100));
    }
    const rows = selectRecentMonthlyRecords(records);
    expect(rows).toHaveLength(12);
    expect(`${rows[0]?.year}-${rows[0]?.month}`).toBe("1-12");
    expect(`${rows[11]?.year}-${rows[11]?.month}`).toBe("1-1");
  });
});
