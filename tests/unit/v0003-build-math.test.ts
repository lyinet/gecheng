import { describe, expect, it } from "vitest";
import {
  formatGameDate,
  formatPopulation,
  needsBulldozeConfirm,
  previewZoneCost,
  resolveSpaceToggleSpeed,
  resolveTileVisualKind,
} from "@gecheng/renderer";
import { TILE_FLAG_CONSTRUCTING, type TileSnapshot } from "@gecheng/shared-protocol";

/**
 * v0.0.0.3 前端纯函数（验收单 §2.3 第 1、3、4、6 条的前端单测层）。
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

function zoneTile(index: number, patch: Partial<TileSnapshot> = {}): TileSnapshot {
  return tile(index, { occupancy: "zone", zone: "residential", ...patch });
}

function mapOf(...tiles: TileSnapshot[]): Map<number, TileSnapshot> {
  return new Map(tiles.map((t) => [t.index, t]));
}

describe("previewZoneCost：按 ¥50/格只计空平地", () => {
  const tiles = mapOf(
    tile(idx(10, 10)),
    tile(idx(11, 10), { occupancy: "road", def_id: "road_basic", level: 1 }),
    zoneTile(idx(12, 10)),
    tile(idx(13, 10), { occupancy: "building", zone: "residential", def_id: "res_lv1", level: 1 }),
    tile(idx(14, 10), { terrain: "water" }),
    tile(idx(15, 10), { terrain: "mountain" }),
    tile(idx(63, 63)),
  );
  const coords = [
    { x: 10, y: 10 },
    { x: 11, y: 10 },
    { x: 12, y: 10 },
    { x: 13, y: 10 },
    { x: 14, y: 10 },
    { x: 15, y: 10 },
    { x: 16, y: 10 },
    { x: -1, y: 10 },
    { x: 64, y: 10 },
    { x: 63, y: 63 },
    { x: 10, y: 10 },
  ];

  it("道路/区划/建筑/非平地/越界/缺失格都跳过", () => {
    const preview = previewZoneCost(coords, tiles, 10_000);
    expect(preview.totalCount).toBe(10);
    expect(preview.buildableCount).toBe(2);
    expect(preview.skippedCount).toBe(8);
    expect(preview.costCents).toBe(10_000);
    expect(preview.affordable).toBe(true);
    expect(preview.shortfallCents).toBe(0);
    expect(preview.buildableTiles).toEqual([
      { x: 10, y: 10 },
      { x: 63, y: 63 },
    ]);
  });

  it("余额不足时 shortfall=needed-available", () => {
    const preview = previewZoneCost(coords, tiles, 6_000);
    expect(preview.costCents).toBe(10_000);
    expect(preview.affordable).toBe(false);
    expect(preview.shortfallCents).toBe(4_000);
  });
});

describe("resolveTileVisualKind：严格按快照字段选外观", () => {
  it("空地 / 道路 / 空区划 / 施工中 / Lv1 住宅", () => {
    expect(resolveTileVisualKind(tile(idx(0, 0)))).toEqual({
      kind: "empty",
      zone: null,
      defId: null,
      level: 0,
    });
    expect(
      resolveTileVisualKind(
        tile(idx(1, 0), { occupancy: "road", def_id: "road_basic", level: 1 }),
      ),
    ).toEqual({ kind: "road", zone: null, defId: "road_basic", level: 1 });
    expect(resolveTileVisualKind(zoneTile(idx(2, 0)))).toEqual({
      kind: "zone",
      zone: "residential",
      defId: null,
      level: 0,
    });
    expect(resolveTileVisualKind(zoneTile(idx(3, 0), { flags: TILE_FLAG_CONSTRUCTING }))).toEqual({
      kind: "constructing",
      zone: "residential",
      defId: null,
      level: 0,
    });
    expect(
      resolveTileVisualKind(
        tile(idx(4, 0), {
          occupancy: "building",
          zone: "residential",
          def_id: "res_lv1",
          level: 1,
        }),
      ),
    ).toEqual({ kind: "building", zone: "residential", defId: "res_lv1", level: 1 });
  });

  it("施工中标记优先于成品建筑", () => {
    const visual = resolveTileVisualKind(
      tile(idx(5, 0), {
        occupancy: "building",
        zone: "residential",
        def_id: "res_lv1",
        level: 1,
        flags: TILE_FLAG_CONSTRUCTING,
      }),
    );
    expect(visual.kind).toBe("constructing");
    expect(visual.defId).toBe("res_lv1");
  });
});

describe("formatGameDate：照帧年月日显示，不从 tick 推算", () => {
  it("常规与跨月日期", () => {
    expect(formatGameDate(1, 1, 1)).toBe("第 1 年 1 月 1 日");
    expect(formatGameDate(1, 2, 11)).toBe("第 1 年 2 月 11 日");
    expect(formatGameDate(2, 1, 1)).toBe("第 2 年 1 月 1 日");
  });

  it("非法值收敛到 1，非整数向下取整", () => {
    expect(formatGameDate(0, 0, 0)).toBe("第 1 年 1 月 1 日");
    expect(formatGameDate(Number.NaN, Number.NaN, Number.NaN)).toBe("第 1 年 1 月 1 日");
    expect(formatGameDate(1.9, 2.9, 11.9)).toBe("第 1 年 2 月 11 日");
  });
});

describe("formatPopulation：照帧人口显示", () => {
  it("0 / 10 / 千分位", () => {
    expect(formatPopulation(0)).toBe("0");
    expect(formatPopulation(10)).toBe("10");
    expect(formatPopulation(1_500)).toBe("1,500");
  });

  it("负值与非法值收敛到 0，非整数向下取整", () => {
    expect(formatPopulation(-10)).toBe("0");
    expect(formatPopulation(Number.NaN)).toBe("0");
    expect(formatPopulation(10.9)).toBe("10");
  });
});

describe("resolveSpaceToggleSpeed：暂停与上次运行倍速互切", () => {
  it("暂停时恢复上次倍速，未选过默认 x1", () => {
    expect(resolveSpaceToggleSpeed("paused")).toEqual({
      nextSpeed: "x1",
      nextLastRunningSpeed: "x1",
    });
    expect(resolveSpaceToggleSpeed("paused", "x4")).toEqual({
      nextSpeed: "x4",
      nextLastRunningSpeed: "x4",
    });
  });

  it("运行中按 Space 暂停并记住当前倍速", () => {
    expect(resolveSpaceToggleSpeed("x1")).toEqual({
      nextSpeed: "paused",
      nextLastRunningSpeed: "x1",
    });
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

describe("needsBulldozeConfirm：空区划也计入可拆格", () => {
  function zones(count: number): Map<number, TileSnapshot> {
    return mapOf(...Array.from({ length: count }, (_, i) => zoneTile(idx(20 + i, 20))));
  }

  it("5 格空区划要确认，返还 0", () => {
    const result = needsBulldozeConfirm({ x: 20, y: 20 }, { x: 24, y: 20 }, zones(5));
    expect(result.needsConfirm).toBe(true);
    expect(result.removableCount).toBe(5);
    expect(result.refundCents).toBe(0);
  });

  it("4 格空区划不确认", () => {
    const result = needsBulldozeConfirm({ x: 20, y: 20 }, { x: 23, y: 20 }, zones(4));
    expect(result.needsConfirm).toBe(false);
    expect(result.removableCount).toBe(4);
  });

  it("区划 + 道路混合：区划计数、返还只算道路", () => {
    const tiles = mapOf(
      ...Array.from({ length: 4 }, (_, i) => zoneTile(idx(20 + i, 20))),
      tile(idx(24, 20), { occupancy: "road", def_id: "road_basic", level: 1 }),
    );
    const result = needsBulldozeConfirm({ x: 20, y: 20 }, { x: 24, y: 20 }, tiles);
    expect(result.needsConfirm).toBe(true);
    expect(result.removableCount).toBe(5);
    expect(result.refundCents).toBe(3_000);
  });
});