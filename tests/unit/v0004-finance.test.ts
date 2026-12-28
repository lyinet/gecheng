import { describe, expect, it } from "vitest";
import {
  FINANCE_DRAWER_WIDTH_PX,
  FINANCE_EMPTY_MESSAGE,
  MAX_MONTHLY_RECORD_ROWS,
  formatMonthLabel,
  formatSignedCurrencyYuan,
  formatSignedYuan,
  formatYuan,
  selectRecentMonthlyRecords,
  sortMonthlyRecordsDesc,
} from "@gecheng/renderer";
import type { MonthRecord } from "@gecheng/shared-protocol";

/**
 * v0.0.0.4 前端纯函数单元测试（验收单 §2.3 第 1、6 条）
 * 覆盖：金额格式化（含负数绝对值向下取整裁定）、月份标签格式化、月度表倒序与 12 行上限
 */

function rec(
  year: number,
  month: number,
  residential_tax_cents = 18_000,
  road_upkeep_cents = 10_000,
  net_cents = residential_tax_cents - road_upkeep_cents,
): MonthRecord {
  return {
    year,
    month,
    residential_tax_cents,
    commercial_tax_cents: 0,
    industrial_tax_cents: 0,
    ai_tax_cents: 0,
    road_upkeep_cents,
    net_cents,
  };
}

describe("v0.0.0.4 金额显示格式化（含 12-13 负数取整裁定）", () => {
  it("formatYuan 覆盖验收单关键边界值", () => {
    expect(formatYuan(0)).toBe("¥0");
    expect(formatYuan(4_448_280)).toBe("¥44,482");
    expect(formatYuan(-89_800)).toBe("-¥898");
    // 负数沿用绝对值向下取整再加符号：-¥17.20 → -¥17
    expect(formatYuan(-1_720)).toBe("-¥17");
    // 不足 1 元的负数截断为 0 时不输出 -¥0
    expect(formatYuan(-99)).toBe("¥0");
  });

  it("formatSignedCurrencyYuan 覆盖正/零/负净收支与别名一致", () => {
    expect(formatSignedYuan).toBe(formatSignedCurrencyYuan);
    expect(formatSignedCurrencyYuan(8_000)).toBe("+¥80");
    expect(formatSignedCurrencyYuan(0)).toBe("¥0");
    expect(formatSignedCurrencyYuan(-1_720)).toBe("-¥17");
    expect(formatSignedCurrencyYuan(-89_800)).toBe("-¥898");
    expect(formatSignedCurrencyYuan(99)).toBe("¥0");
    expect(formatSignedCurrencyYuan(-99)).toBe("¥0");
    expect(formatSignedCurrencyYuan(124_780)).toBe("+¥1,247");
  });
});

describe("formatMonthLabel", () => {
  it("照记录里的 year 与 month 原样输出「第 Y 年 M 月」", () => {
    expect(formatMonthLabel(1, 1)).toBe("第 1 年 1 月");
    expect(formatMonthLabel(1, 12)).toBe("第 1 年 12 月");
    expect(formatMonthLabel(10, 6)).toBe("第 10 年 6 月");
  });
});

describe("selectRecentMonthlyRecords / sortMonthlyRecordsDesc", () => {
  it("别名一致且将内核升序数组转为最新在最上，不修改原数组", () => {
    expect(sortMonthlyRecordsDesc).toBe(selectRecentMonthlyRecords);
    const input: MonthRecord[] = [
      rec(1, 1, 8_280, 10_000, -1_720),
      rec(1, 2, 18_000, 10_000, 8_000),
      rec(2, 1, 20_000, 10_000, 10_000),
    ];
    const snapshot = input.map((r) => ({ ...r }));
    const sorted = selectRecentMonthlyRecords(input);

    expect(sorted.map((r) => `${r.year}-${r.month}`)).toEqual(["2-1", "1-2", "1-1"]);
    expect(input).toEqual(snapshot);
  });

  it("乱序输入也能严格按 (year, month) 降序排列", () => {
    const input: MonthRecord[] = [
      rec(1, 5),
      rec(2, 2),
      rec(1, 11),
      rec(2, 1),
      rec(1, 2),
    ];
    const sorted = sortMonthlyRecordsDesc(input);
    expect(sorted.map((r) => `${r.year}-${r.month}`)).toEqual([
      "2-2",
      "2-1",
      "1-11",
      "1-5",
      "1-2",
    ]);
  });

  it("超过 12 条时仅保留最新的 12 个月", () => {
    const input: MonthRecord[] = [];
    for (let i = 0; i < 15; i += 1) {
      const year = Math.floor(i / 12) + 1;
      const month = (i % 12) + 1;
      input.push(rec(year, month));
    }
    const sorted = sortMonthlyRecordsDesc(input);
    expect(sorted).toHaveLength(MAX_MONTHLY_RECORD_ROWS);
    expect(sorted[0]).toMatchObject({ year: 2, month: 3 });
    expect(sorted[sorted.length - 1]).toMatchObject({ year: 1, month: 4 });
  });

  it("保留内核原始金额字段（含商业/工业税），绝不自行相减改写 net_cents", () => {
    const oddRecord: MonthRecord = {
      year: 1,
      month: 3,
      residential_tax_cents: 12_300,
      commercial_tax_cents: 6_700,
      industrial_tax_cents: 8_900,
      ai_tax_cents: 0,
      road_upkeep_cents: 4_500,
      net_cents: 99_900,
    };
    const [first] = sortMonthlyRecordsDesc([oddRecord]);
    expect(first?.residential_tax_cents).toBe(12_300);
    expect(first?.commercial_tax_cents).toBe(6_700);
    expect(first?.industrial_tax_cents).toBe(8_900);
    expect(first?.road_upkeep_cents).toBe(4_500);
    expect(first?.net_cents).toBe(99_900);
  });

  it("空数组返回空列表且常量符合接口约束", () => {
    expect(sortMonthlyRecordsDesc([])).toEqual([]);
    expect(FINANCE_DRAWER_WIDTH_PX).toBe(340);
    expect(FINANCE_EMPTY_MESSAGE).toBe("还没有月结记录");
  });
});
