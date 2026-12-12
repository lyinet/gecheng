import { describe, expect, it } from "vitest";
import {
  ZONE_UNIT_COST_CENTS,
  expandRectTiles,
  formatGameDate,
  formatPopulation,
  needsBulldozeConfirm,
  previewRoadCost,
  previewZoneCost,
  resolveSpaceToggleSpeed,
  resolveTileVisualKind,
} from "@gecheng/renderer";
import {
  TILE_FLAG_CONSTRUCTING,
  type TileSnapshot,
} from "@gecheng/shared-protocol";

/**
 * v0.0.0.3 前端纯函数单元测试（验收单 §2.3）
 * 覆盖：住宅区划预览计价、地块视觉形态解析、日期/人口格式化、Space 倍速切换、推土机拆区划确认判定
 */

const W = 64;

function idx(x: number, y: number): number {
  return y * W + x;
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

function mapOf(...tiles: TileSnapshot[]): Map<number, TileSnapshot> {
  return new Map(tiles.map((t) => [t.index, t]));
}

describe("previewZoneCost 与 previewRoadCost（区划冲突判定）", () => {
  it("区划框选按每格 ¥50 仅计入空平地，道路/已有区划/建筑/水域与越界格跳过", () => {
    const tiles = mapOf(
      tile(idx(10, 10)),
      tile(idx(11, 10), { occupancy: "road", def_id: "road_basic" }),
      tile(idx(12, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(10, 11), { occupancy: "building", def_id: "res_lv1", level: 1, is_anchor: true }),
      tile(idx(11, 11), { terrain: "water" }),
      tile(idx(12, 11)),
    );
    const coords = expandRectTiles({ x: 10, y: 10 }, { x: 12, y: 11 });
    const preview = previewZoneCost(coords, tiles, 10_000);

    expect(ZONE_UNIT_COST_CENTS).toBe(5_000);
    expect(preview.totalCount).toBe(6);
    expect(preview.buildableCount).toBe(2);
    expect(preview.skippedCount).toBe(4);
    expect(preview.costCents).toBe(10_000);
    expect(preview.affordable).toBe(true);
    expect(preview.shortfallCents).toBe(0);
  });

  it("余额不足时返回 shortfallCents 且 affordable 为 false", () => {
    const tiles = mapOf(
      tile(idx(20, 20)),
      tile(idx(21, 20)),
      tile(idx(20, 21)),
      tile(idx(21, 21)),
    );
    const coords = expandRectTiles({ x: 20, y: 20 }, { x: 21, y: 21 });
    const preview = previewZoneCost(coords, tiles, 12_000);

    expect(preview.buildableCount).toBe(4);
    expect(preview.costCents).toBe(20_000);
    expect(preview.affordable).toBe(false);
    expect(preview.shortfallCents).toBe(8_000);
  });

  it("道路预览遇到已有区划格时同样跳过不计费", () => {
    const tiles = mapOf(
      tile(idx(10, 10)),
      tile(idx(11, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(12, 10), { occupancy: "empty", zone: "residential" }),
    );
    const preview = previewRoadCost(
      [
        { x: 10, y: 10 },
        { x: 11, y: 10 },
        { x: 12, y: 10 },
      ],
      tiles,
      50_000,
    );

    expect(preview.buildableCount).toBe(1);
    expect(preview.skippedCount).toBe(2);
    expect(preview.costCents).toBe(10_000);
  });
});

describe("resolveTileVisualKind", () => {
  it("施工中标记优先于建筑与区划，呈现统一脚手架", () => {
    const constructing = tile(idx(15, 15), {
      occupancy: "zone",
      zone: "residential",
      flags: TILE_FLAG_CONSTRUCTING,
    });
    expect(resolveTileVisualKind(constructing).kind).toBe("constructing");
  });

  it("成品住宅 1 级（zone 可能为 null）识别为 building", () => {
    const built = tile(idx(15, 16), {
      occupancy: "building",
      def_id: "res_lv1",
      level: 1,
      is_anchor: true,
      zone: null,
      flags: 0,
    });
    const visual = resolveTileVisualKind(built);
    expect(visual.kind).toBe("building");
    expect(visual.defId).toBe("res_lv1");
    expect(visual.level).toBe(1);
  });

  it("空区划、道路与空地各自准确映射", () => {
    expect(resolveTileVisualKind(tile(idx(1, 1), { occupancy: "zone", zone: "residential" })).kind).toBe("zone");
    expect(resolveTileVisualKind(tile(idx(1, 2), { occupancy: "road", road_mask: 5 })).kind).toBe("road");
    expect(resolveTileVisualKind(tile(idx(1, 3))).kind).toBe("empty");
  });
});

describe("formatGameDate 与 formatPopulation", () => {
  it("直接消费内核 year/month/day，不从 tick 推算", () => {
    expect(formatGameDate(1, 1, 1)).toBe("第 1 年 1 月 1 日");
    expect(formatGameDate(2, 12, 30)).toBe("第 2 年 12 月 30 日");
  });

  it("人口按非负整数格式化（带千分位）", () => {
    expect(formatPopulation(0)).toBe("0");
    expect(formatPopulation(42)).toBe("42");
    expect(formatPopulation(12345)).toBe("12,345");
    expect(formatPopulation(-5)).toBe("0");
  });
});

describe("resolveSpaceToggleSpeed", () => {
  it("暂停态按 Space 恢复上次非暂停倍速（默认 x1）", () => {
    expect(resolveSpaceToggleSpeed("paused")).toEqual({
      nextSpeed: "x1",
      nextLastRunningSpeed: "x1",
    });
    expect(resolveSpaceToggleSpeed("paused", "x4")).toEqual({
      nextSpeed: "x4",
      nextLastRunningSpeed: "x4",
    });
  });

  it("运行态按 Space 切到暂停并记住当前运行倍速", () => {
    expect(resolveSpaceToggleSpeed("x2", "x1")).toEqual({
      nextSpeed: "paused",
      nextLastRunningSpeed: "x2",
    });
    expect(resolveSpaceToggleSpeed("x4", "x2")).toEqual({
      nextSpeed: "paused",
      nextLastRunningSpeed: "x4",
    });
  });
});

describe("needsBulldozeConfirm（含空区划与建筑）", () => {
  it("4 格空区划不弹确认，返还为 ¥0", () => {
    const tiles = mapOf(
      tile(idx(10, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(11, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(12, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(13, 10), { occupancy: "zone", zone: "residential" }),
    );
    const result = needsBulldozeConfirm({ x: 10, y: 10 }, { x: 13, y: 10 }, tiles);
    expect(result.needsConfirm).toBe(false);
    expect(result.removableCount).toBe(4);
    expect(result.refundCents).toBe(0);
  });

  it("5 格空区划达到阈值弹确认，返还为 ¥0", () => {
    const tiles = mapOf(
      tile(idx(10, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(11, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(12, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(13, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(14, 10), { occupancy: "zone", zone: "residential" }),
    );
    const result = needsBulldozeConfirm({ x: 10, y: 10 }, { x: 14, y: 10 }, tiles);
    expect(result.needsConfirm).toBe(true);
    expect(result.removableCount).toBe(5);
    expect(result.refundCents).toBe(0);
  });

  it("混合道路与空区划合计 5 格弹确认，仅道路计 30% 返还", () => {
    const tiles = mapOf(
      tile(idx(10, 10), { occupancy: "road" }),
      tile(idx(11, 10), { occupancy: "road" }),
      tile(idx(12, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(13, 10), { occupancy: "zone", zone: "residential" }),
      tile(idx(14, 10), { occupancy: "building", def_id: "res_lv1", level: 1, is_anchor: true }),
    );
    const result = needsBulldozeConfirm({ x: 10, y: 10 }, { x: 14, y: 10 }, tiles);
    expect(result.needsConfirm).toBe(true);
    expect(result.removableCount).toBe(5);
    expect(result.hasCore2x2).toBe(false);
    expect(result.refundCents).toBe(6_000);
  });
});
