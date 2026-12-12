import { describe, expect, it } from "vitest";
import {
  expandRoadPath,
  formatShortfall,
  needsBulldozeConfirm,
  previewRoadCost,
  selectRoadSliceIndex,
} from "@gecheng/renderer";
import type { TileCoord, TileSnapshot } from "@gecheng/shared-protocol";

/**
 * v0.0.0.2 前端纯函数（验收单 §2.3 前端单测层）。
 * 模块：packages/renderer/src/build-math.ts，经 @gecheng/renderer 具名导出。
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

function pathSet(path: TileCoord[]): Set<string> {
  return new Set(path.map((p) => `${p.x},${p.y}`));
}

describe("expandRoadPath", () => {
  it("单格返回该格本身", () => {
    expect(expandRoadPath({ x: 5, y: 5 }, { x: 5, y: 5 }, "horizontal_first")).toEqual([
      { x: 5, y: 5 },
    ]);
  });

  it("直线按拖拽方向展开，反向亦然", () => {
    expect(expandRoadPath({ x: 5, y: 5 }, { x: 9, y: 5 }, "horizontal_first")).toEqual([
      { x: 5, y: 5 },
      { x: 6, y: 5 },
      { x: 7, y: 5 },
      { x: 8, y: 5 },
      { x: 9, y: 5 },
    ]);
    expect(expandRoadPath({ x: 9, y: 5 }, { x: 5, y: 5 }, "horizontal_first")).toEqual([
      { x: 9, y: 5 },
      { x: 8, y: 5 },
      { x: 7, y: 5 },
      { x: 6, y: 5 },
      { x: 5, y: 5 },
    ]);
    expect(expandRoadPath({ x: 5, y: 5 }, { x: 5, y: 9 }, "vertical_first")).toEqual([
      { x: 5, y: 5 },
      { x: 5, y: 6 },
      { x: 5, y: 7 },
      { x: 5, y: 8 },
      { x: 5, y: 9 },
    ]);
  });

  it("L 型先横后竖：横段含拐角、竖段从下一格开始", () => {
    const path = expandRoadPath({ x: 2, y: 3 }, { x: 5, y: 6 }, "horizontal_first");
    expect(path).toEqual([
      { x: 2, y: 3 },
      { x: 3, y: 3 },
      { x: 4, y: 3 },
      { x: 5, y: 3 },
      { x: 5, y: 4 },
      { x: 5, y: 5 },
      { x: 5, y: 6 },
    ]);
    expect(pathSet(path).size).toBe(path.length);
  });

  it("L 型先竖后横：竖段含拐角、横段从下一格开始", () => {
    const path = expandRoadPath({ x: 2, y: 3 }, { x: 5, y: 6 }, "vertical_first");
    expect(path).toEqual([
      { x: 2, y: 3 },
      { x: 2, y: 4 },
      { x: 2, y: 5 },
      { x: 2, y: 6 },
      { x: 3, y: 6 },
      { x: 4, y: 6 },
      { x: 5, y: 6 },
    ]);
    expect(pathSet(path).size).toBe(path.length);
  });

  it("反向拖拽 + 翻转 bend 覆盖同一组格（与内核归一化口径一致）", () => {
    const forward = expandRoadPath({ x: 2, y: 3 }, { x: 5, y: 6 }, "horizontal_first");
    const backward = expandRoadPath({ x: 5, y: 6 }, { x: 2, y: 3 }, "vertical_first");
    expect(pathSet(backward)).toEqual(pathSet(forward));
    expect(backward).toEqual([
      { x: 5, y: 6 },
      { x: 5, y: 5 },
      { x: 5, y: 4 },
      { x: 5, y: 3 },
      { x: 4, y: 3 },
      { x: 3, y: 3 },
      { x: 2, y: 3 },
    ]);
  });
});

describe("previewRoadCost", () => {
  const tiles = mapOf(
    tile(idx(10, 10)),
    tile(idx(11, 10), { occupancy: "road" }),
    tile(idx(12, 10), { terrain: "water" }),
    tile(idx(13, 10), { terrain: "mountain" }),
    tile(idx(63, 63)),
  );
  const coords: TileCoord[] = [
    { x: 10, y: 10 },
    { x: 11, y: 10 },
    { x: 12, y: 10 },
    { x: 13, y: 10 },
    { x: 14, y: 10 },
    { x: -1, y: 10 },
    { x: 64, y: 10 },
    { x: 63, y: 63 },
    { x: 10, y: 10 },
  ];

  it("只计边界内的空平地：冲突、非平原、越界、缺失格都跳过", () => {
    const preview = previewRoadCost(coords, tiles, 25_000);
    expect(preview.totalCount).toBe(8);
    expect(preview.buildableCount).toBe(2);
    expect(preview.skippedCount).toBe(6);
    expect(preview.costCents).toBe(20_000);
    expect(preview.affordable).toBe(true);
    expect(preview.shortfallCents).toBe(0);
    expect(preview.buildableTiles).toEqual([
      { x: 10, y: 10 },
      { x: 63, y: 63 },
    ]);
    expect(preview.skippedTiles).toEqual([
      { x: 11, y: 10 },
      { x: 12, y: 10 },
      { x: 13, y: 10 },
      { x: 14, y: 10 },
      { x: -1, y: 10 },
      { x: 64, y: 10 },
    ]);
  });

  it("余额不足时 affordable=false，shortfall=needed-available", () => {
    const preview = previewRoadCost(coords, tiles, 15_000);
    expect(preview.costCents).toBe(20_000);
    expect(preview.affordable).toBe(false);
    expect(preview.shortfallCents).toBe(5_000);
  });

  it("稀疏数组查询与 Map 结果一致", () => {
    const sparse = Array.from(tiles.values());
    const preview = previewRoadCost(coords, sparse, 25_000);
    expect(preview.buildableCount).toBe(2);
    expect(preview.skippedCount).toBe(6);
    expect(preview.buildableTiles).toEqual([
      { x: 10, y: 10 },
      { x: 63, y: 63 },
    ]);
  });
});

describe("needsBulldozeConfirm", () => {
  function roads(count: number): Map<number, TileSnapshot> {
    return mapOf(
      ...Array.from({ length: count }, (_, i) => tile(idx(10 + i, 10), { occupancy: "road" })),
    );
  }

  it("可拆 4 格：不确认，返还 4×30%×¥100=¥120", () => {
    const result = needsBulldozeConfirm({ x: 10, y: 10 }, { x: 13, y: 10 }, roads(4));
    expect(result.needsConfirm).toBe(false);
    expect(result.removableCount).toBe(4);
    expect(result.hasCore2x2).toBe(false);
    expect(result.refundCents).toBe(12_000);
    expect(result.removableTiles).toHaveLength(4);
  });

  it("可拆 5 格：确认，返还 ¥150", () => {
    const result = needsBulldozeConfirm({ x: 10, y: 10 }, { x: 14, y: 10 }, roads(5));
    expect(result.needsConfirm).toBe(true);
    expect(result.removableCount).toBe(5);
    expect(result.refundCents).toBe(15_000);
  });

  it("框内 1 格是 2×2 核心设施也要确认", () => {
    const core = mapOf(tile(idx(20, 20), { occupancy: "building", def_id: "power_coal_s" }));
    const result = needsBulldozeConfirm({ x: 20, y: 20 }, { x: 20, y: 20 }, core);
    expect(result.needsConfirm).toBe(true);
    expect(result.removableCount).toBe(1);
    expect(result.hasCore2x2).toBe(true);
    expect(result.refundCents).toBe(0);
  });

  it("普通建筑 1 格不因设施而确认，且不返还", () => {
    const house = mapOf(tile(idx(30, 30), { occupancy: "building", def_id: "house_s" }));
    const result = needsBulldozeConfirm({ x: 30, y: 30 }, { x: 30, y: 30 }, house);
    expect(result.needsConfirm).toBe(false);
    expect(result.removableCount).toBe(1);
    expect(result.hasCore2x2).toBe(false);
    expect(result.refundCents).toBe(0);
  });

  it("全空平地：可拆 0、不确认", () => {
    const result = needsBulldozeConfirm({ x: 40, y: 40 }, { x: 49, y: 49 }, new Map());
    expect(result.needsConfirm).toBe(false);
    expect(result.removableCount).toBe(0);
    expect(result.removableTiles).toEqual([]);
    expect(result.refundCents).toBe(0);
  });
});

describe("formatShortfall", () => {
  it("按分差额换算为元，文案与验收单一致", () => {
    expect(formatShortfall(200_000, 123_400)).toBe("资金不足（还差 ¥766）");
  });

  it("大额带千分位", () => {
    expect(formatShortfall(1_000_000, 123_400)).toBe("资金不足（还差 ¥8,766）");
  });

  it("余额足够或倒挂时还差 ¥0", () => {
    expect(formatShortfall(200_000, 200_000)).toBe("资金不足（还差 ¥0）");
    expect(formatShortfall(100_000, 150_000)).toBe("资金不足（还差 ¥0）");
  });
});

describe("selectRoadSliceIndex", () => {
  it("0–15 原样映射", () => {
    for (let mask = 0; mask <= 15; mask += 1) {
      expect(selectRoadSliceIndex(mask)).toBe(mask);
    }
  });

  it("高位与非法值收敛到 0–15", () => {
    expect(selectRoadSliceIndex(16)).toBe(0);
    expect(selectRoadSliceIndex(31)).toBe(15);
    expect(selectRoadSliceIndex(Number.NaN)).toBe(0);
    expect(selectRoadSliceIndex(Number.POSITIVE_INFINITY)).toBe(0);
  });
});