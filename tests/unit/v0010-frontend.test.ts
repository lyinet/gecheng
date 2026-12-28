import { describe, expect, it } from "vitest";
import {
  DEMAND_MAX,
  DEMAND_MIN,
  FALLBACK_COM_LV1_VISUAL_SPEC,
  FALLBACK_IND_LV1_VISUAL_SPEC,
  FALLBACK_RES_LV1_VISUAL_SPEC,
  FINANCE_TABLE_COLUMNS,
  ZONE_UNIT_COST_CENTS,
  buildMergedVisualSpecGeometry,
  clampDemandValue,
  computeDemandBarMetrics,
  expandRectTiles,
  formatUnemploymentBp,
  getZoneTileColorHex,
  needsBulldozeConfirm,
  previewZoneCost,
  resolveBuildingBucketKey,
  resolveTileVisualKind,
  selectRecentMonthlyRecords,
} from "@gecheng/renderer";
import {
  MAP_WIDTH,
  TILE_FLAG_CONSTRUCTING,
  type MonthRecord,
  type TileSnapshot,
} from "@gecheng/shared-protocol";

function makeTile(
  x: number,
  y: number,
  overrides: Partial<TileSnapshot> = {},
): TileSnapshot {
  return {
    index: y * MAP_WIDTH + x,
    terrain: "plain",
    occupancy: "empty",
    zone: null,
    def_id: null,
    level: 0,
    building_id: null,
    rotation: 0,
    road_mask: 0,
    flags: 0,
    is_anchor: true,
    ...overrides,
  };
}

function makeRecord(
  year: number,
  month: number,
  residentialTaxCents: number,
  commercialTaxCents: number,
  industrialTaxCents: number,
  roadUpkeepCents: number,
  netCents: number,
): MonthRecord {
  return {
    year,
    month,
    residential_tax_cents: residentialTaxCents,
    commercial_tax_cents: commercialTaxCents,
    industrial_tax_cents: industrialTaxCents,
    ai_tax_cents: 0,
    road_upkeep_cents: roadUpkeepCents,
    net_cents: netCents,
  };
}

describe("v0.0.1.0 前端纯函数与三类渲染规则", () => {
  it("失业率换算：万分比严格向下取整到 1 位小数", () => {
    expect(formatUnemploymentBp(0)).toBe("0.0%");
    expect(formatUnemploymentBp(500)).toBe("5.0%");
    expect(formatUnemploymentBp(1666)).toBe("16.6%");
    expect(formatUnemploymentBp(3589)).toBe("35.8%");
    expect(formatUnemploymentBp(10_000)).toBe("100.0%");
    // 极值与非法值兜底
    expect(formatUnemploymentBp(9)).toBe("0.0%");
    expect(formatUnemploymentBp(10)).toBe("0.1%");
    expect(formatUnemploymentBp(-100)).toBe("0.0%");
    expect(formatUnemploymentBp(99_999)).toBe("100.0%");
    expect(formatUnemploymentBp(Number.NaN)).toBe("0.0%");
  });

  it("RCI 需求条刻度：范围 -100..100，0 在中线，正负方向与高度比例准确", () => {
    expect(DEMAND_MIN).toBe(-100);
    expect(DEMAND_MAX).toBe(100);
    expect(clampDemandValue(150)).toBe(100);
    expect(clampDemandValue(-200)).toBe(-100);
    expect(clampDemandValue(Number.NaN)).toBe(0);

    const neutral = computeDemandBarMetrics(0);
    expect(neutral).toEqual({
      value: 0,
      direction: "neutral",
      fillPercent: 0,
      barHeightPercent: 0,
      centerPercent: 50,
    });

    const positive = computeDemandBarMetrics(40);
    expect(positive).toEqual({
      value: 40,
      direction: "positive",
      fillPercent: 40,
      barHeightPercent: 20,
      centerPercent: 50,
    });

    const negative = computeDemandBarMetrics(-60);
    expect(negative).toEqual({
      value: -60,
      direction: "negative",
      fillPercent: 60,
      barHeightPercent: 30,
      centerPercent: 50,
    });

    expect(computeDemandBarMetrics(100).barHeightPercent).toBe(50);
    expect(computeDemandBarMetrics(-100).barHeightPercent).toBe(50);
  });

  it("财政抽屉月度表 7 列有序且原样保留商业税、工业税与净收支", () => {
    expect(FINANCE_TABLE_COLUMNS.map((c) => c.label)).toEqual([
      "月份",
      "住宅税",
      "商业税",
      "工业税",
      "AI 附加税",
      "道路维护",
      "净收支",
    ]);
    expect(FINANCE_TABLE_COLUMNS[2]?.testId).toBe("finance-col-commercial-tax");
    expect(FINANCE_TABLE_COLUMNS[3]?.testId).toBe("finance-col-industrial-tax");
    expect(FINANCE_TABLE_COLUMNS[4]?.testId).toBe("finance-col-ai-tax");

    // 刻意构造 net_cents != 税之和 - 道路维护，验证前端原样透传绝不重算
    const records = [
      makeRecord(1, 1, 10_000, 12_000, 15_000, 2_000, 99_900),
      makeRecord(1, 2, 20_000, 24_000, 30_000, 3_000, -12_300),
    ];
    const recent = selectRecentMonthlyRecords(records);
    expect(recent).toHaveLength(2);
    expect(recent[0]?.commercial_tax_cents).toBe(24_000);
    expect(recent[0]?.industrial_tax_cents).toBe(30_000);
    expect(recent[0]?.net_cents).toBe(-12_300);
    expect(recent[1]?.net_cents).toBe(99_900);
  });

  it("商业/工业区划 4×4 框选预估 ¥800，冲突格跳过不计费", () => {
    const tiles = new Map<number, TileSnapshot>();
    for (let y = 10; y <= 13; y += 1) {
      for (let x = 10; x <= 13; x += 1) {
        tiles.set(y * MAP_WIDTH + x, makeTile(x, y));
      }
    }
    const coords = expandRectTiles({ x: 10, y: 10 }, { x: 13, y: 13 });
    const fullPreview = previewZoneCost(coords, tiles, 100_000, ZONE_UNIT_COST_CENTS);
    expect(fullPreview.buildableCount).toBe(16);
    expect(fullPreview.costCents).toBe(80_000);
    expect(fullPreview.affordable).toBe(true);

    // 占掉 1 格已有商业区与 1 格道路
    tiles.set(10 * MAP_WIDTH + 10, makeTile(10, 10, { occupancy: "zone", zone: "commercial" }));
    tiles.set(10 * MAP_WIDTH + 11, makeTile(10, 11, { occupancy: "road", road_mask: 1 }));
    const conflictPreview = previewZoneCost(coords, tiles, 50_000, ZONE_UNIT_COST_CENTS);
    expect(conflictPreview.buildableCount).toBe(14);
    expect(conflictPreview.skippedCount).toBe(2);
    expect(conflictPreview.costCents).toBe(70_000);
    expect(conflictPreview.affordable).toBe(false);
    expect(conflictPreview.shortfallCents).toBe(20_000);
  });

  it("三类空区划底色互不相同，成品建筑按 def_id 区分外观，施工中仍走统一脚手架", () => {
    const resColor = getZoneTileColorHex("residential");
    const comColor = getZoneTileColorHex("commercial");
    const indColor = getZoneTileColorHex("industrial");
    expect(new Set([resColor, comColor, indColor]).size).toBe(3);

    const availableDefs = new Set(["res_lv1", "com_lv1", "ind_lv1"]);
    expect(resolveBuildingBucketKey("res_lv1", availableDefs)).toBe("res_lv1");
    expect(resolveBuildingBucketKey("com_lv1", availableDefs)).toBe("com_lv1");
    expect(resolveBuildingBucketKey("ind_lv1", availableDefs)).toBe("ind_lv1");
    expect(resolveBuildingBucketKey("unknown_building", availableDefs)).toBe("res_lv1");

    const comBuilding = makeTile(20, 20, {
      occupancy: "building",
      zone: "commercial",
      def_id: "com_lv1",
      level: 1,
    });
    const indBuilding = makeTile(21, 20, {
      occupancy: "building",
      zone: "industrial",
      def_id: "ind_lv1",
      level: 1,
    });
    const comConstructing = makeTile(22, 20, {
      occupancy: "zone",
      zone: "commercial",
      def_id: "com_lv1",
      flags: TILE_FLAG_CONSTRUCTING,
    });

    expect(resolveTileVisualKind(comBuilding)).toMatchObject({
      kind: "building",
      defId: "com_lv1",
    });
    expect(resolveTileVisualKind(indBuilding)).toMatchObject({
      kind: "building",
      defId: "ind_lv1",
    });
    expect(resolveTileVisualKind(comConstructing).kind).toBe("constructing");

    // 三个成品型号几何体均成功合并为单份 BufferGeometry 且顶点数各异（外观区分）
    const resGeo = buildMergedVisualSpecGeometry(FALLBACK_RES_LV1_VISUAL_SPEC, "res_lv1").body;
    const comGeo = buildMergedVisualSpecGeometry(FALLBACK_COM_LV1_VISUAL_SPEC, "com_lv1").body;
    const indGeo = buildMergedVisualSpecGeometry(FALLBACK_IND_LV1_VISUAL_SPEC, "ind_lv1").body;
    expect(resGeo).not.toBeNull();
    expect(comGeo).not.toBeNull();
    expect(indGeo).not.toBeNull();
    expect(new Set([
      resGeo!.getAttribute("position").count,
      comGeo!.getAttribute("position").count,
      indGeo!.getAttribute("position").count,
    ]).size).toBe(3);
    resGeo!.dispose();
    comGeo!.dispose();
    indGeo!.dispose();
  });

  it("推土机轻确认计入商业、工业空区划与建筑，且不退区划费", () => {
    const tiles = new Map<number, TileSnapshot>([
      [5 * MAP_WIDTH + 5, makeTile(5, 5, { occupancy: "zone", zone: "commercial" })],
      [5 * MAP_WIDTH + 6, makeTile(6, 5, { occupancy: "zone", zone: "industrial" })],
      [
        5 * MAP_WIDTH + 7,
        makeTile(7, 5, { occupancy: "building", zone: "commercial", def_id: "com_lv1", level: 1 }),
      ],
      [
        5 * MAP_WIDTH + 8,
        makeTile(8, 5, { occupancy: "building", zone: "industrial", def_id: "ind_lv1", level: 1 }),
      ],
      [5 * MAP_WIDTH + 9, makeTile(9, 5, { occupancy: "zone", zone: "residential" })],
    ]);

    const res = needsBulldozeConfirm({ x: 5, y: 5 }, { x: 9, y: 5 }, tiles);
    expect(res.removableCount).toBe(5);
    expect(res.needsConfirm).toBe(true);
    expect(res.refundCents).toBe(0);
  });
});

// ===== 测试角色契约用例（test-0010 并入）：边界与异常收敛、验收单关键数值 =====

function idx(x: number, y: number): number {
  return y * 64 + x;
}

function tile(index: number, patch: Partial<TileSnapshot> = {}): TileSnapshot {
  return {
    index,
    terrain: "plain",
    occupancy: "empty",
    zone: null,
    def_id: null,
    level: 0,
    building_id: null,
    is_anchor: false,
    road_mask: 0,
    flags: 0,
    rotation: 0,
    ...patch,
  };
}

describe("formatUnemploymentBp：万分比 → 百分数（向下取整到 1 位小数）", () => {
  it("验收单关键数值", () => {
    expect(formatUnemploymentBp(0)).toBe("0.0%");
    expect(formatUnemploymentBp(500)).toBe("5.0%");
    // 1666bp = 16.66%，向下取整到 1 位 = 16.6%（不是四舍五入的 16.7%）
    expect(formatUnemploymentBp(1_666)).toBe("16.6%");
    // 3589bp = 35.89% → 35.8%
    expect(formatUnemploymentBp(3_589)).toBe("35.8%");
    expect(formatUnemploymentBp(10_000)).toBe("100.0%");
  });

  it("边界与异常收敛：9999/越界/非法值", () => {
    expect(formatUnemploymentBp(9_999)).toBe("99.9%");
    expect(formatUnemploymentBp(10_001)).toBe("100.0%");
    expect(formatUnemploymentBp(-1)).toBe("0.0%");
    expect(formatUnemploymentBp(Number.NaN)).toBe("0.0%");
  });
});

describe("computeDemandBarMetrics：刻度 −100..100、0 在中线", () => {
  it("正/零/负的方向、填充与中线", () => {
    const positive = computeDemandBarMetrics(40);
    expect(positive.value).toBe(40);
    expect(positive.direction).toBe("positive");
    expect(positive.fillPercent).toBe(40);
    expect(positive.barHeightPercent).toBe(20);
    expect(positive.centerPercent).toBe(50);

    const neutral = computeDemandBarMetrics(0);
    expect(neutral.value).toBe(0);
    expect(neutral.direction).toBe("neutral");
    expect(neutral.fillPercent).toBe(0);
    expect(neutral.barHeightPercent).toBe(0);

    const negative = computeDemandBarMetrics(-60);
    expect(negative.value).toBe(-60);
    expect(negative.direction).toBe("negative");
    expect(negative.fillPercent).toBe(60);
    expect(negative.barHeightPercent).toBe(30);
    expect(negative.centerPercent).toBe(50);

    expect(computeDemandBarMetrics(-100).fillPercent).toBe(100);
    expect(computeDemandBarMetrics(100).barHeightPercent).toBe(50);
  });

  it("越界夹紧到 ±100，非法值回退 0", () => {
    expect(computeDemandBarMetrics(150).value).toBe(100);
    expect(computeDemandBarMetrics(-150).value).toBe(-100);
    expect(computeDemandBarMetrics(Number.NaN).value).toBe(0);
  });
});

describe("FINANCE_TABLE_COLUMNS：财政表七列顺序（验收 3、6）", () => {
  it("月份、住宅税、商业税、工业税、AI 附加税、道路维护、净收支", () => {
    expect(FINANCE_TABLE_COLUMNS.map((column) => column.label)).toEqual([
      "月份",
      "住宅税",
      "商业税",
      "工业税",
      "AI 附加税",
      "道路维护",
      "净收支",
    ]);
    // 新增两列带接口确认 §7 的 testid
    const commercial = FINANCE_TABLE_COLUMNS.find((column) => column.key === "commercial_tax");
    const industrial = FINANCE_TABLE_COLUMNS.find((column) => column.key === "industrial_tax");
    expect(commercial?.testId).toBe("finance-col-commercial-tax");
    expect(industrial?.testId).toBe("finance-col-industrial-tax");
  });
});

describe("三种区划底色与外观（验收 6）", () => {
  it("住宅/商业/工业三种区划底色互不相同", () => {
    const colors = [
      getZoneTileColorHex("residential"),
      getZoneTileColorHex("commercial"),
      getZoneTileColorHex("industrial"),
    ];
    expect(new Set(colors).size, "三种区划底色必须两两不同").toBe(3);
    for (const color of colors) {
      expect(Number.isInteger(color)).toBe(true);
      expect(color).toBeGreaterThanOrEqual(0);
      expect(color).toBeLessThanOrEqual(0xffffff);
    }
  });

  it("落成建筑按 def_id 选外观：com_lv1 / ind_lv1", () => {
    const defs = new Set(["res_lv1", "com_lv1", "ind_lv1"]);
    for (const defId of ["com_lv1", "ind_lv1"]) {
      expect(resolveBuildingBucketKey(defId, defs)).toBe(defId);
      const visual = resolveTileVisualKind(
        tile(idx(20, 20), {
          occupancy: "building",
          def_id: defId,
          level: 1,
          is_anchor: true,
        }),
      );
      expect(visual.kind).toBe("building");
      expect(visual.defId).toBe(defId);
    }
  });

  it("施工中的商业/工业仍是统一脚手架（constructing 优先）", () => {
    for (const zone of ["commercial", "industrial"] as const) {
      const visual = resolveTileVisualKind(
        tile(idx(21, 21), {
          occupancy: "zone",
          zone,
          flags: TILE_FLAG_CONSTRUCTING,
        }),
      );
      expect(visual.kind).toBe("constructing");
      expect(visual.zone).toBe(zone);
    }
  });
});
