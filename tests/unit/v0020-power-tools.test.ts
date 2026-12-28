import { describe, expect, it, vi } from "vitest";
import { needsBulldozeConfirm } from "@gecheng/renderer";
import { MockSimBridge, type CommandResult, type TileSnapshot } from "@gecheng/shared-protocol";
import {
  COAL_COST_CENTS,
  LINE_COST_CENTS,
  flipBend,
  powerCommand,
  powerFeedback,
  previewBulldoze,
  previewCoalPlant,
  previewPath,
  requestBulldoze,
  rotatePlant,
} from "../../apps/desktop/src/build-tools";

const start = { x: 0, y: 0 };
const end = { x: 2, y: 1 };
const bend = "horizontal_first";
const rejected: CommandResult = {
  city_epoch: 1, state_seq: 0, command_id: 1, ok: false,
  accepted_tiles: [], total_cost_cents: 0,
  rejected_tiles: [{ index: 1, coord: { x: 1, y: 0 }, reason: "occupied" }],
  error: { type: "InvalidArgument", message: "建筑占地必须全部为空平地" },
};

async function emptyMap() {
  const { tiles } = await new MockSimBridge().getFullSnapshot();
  return new Map<number, TileSnapshot>(tiles.map((tile) => [tile.index, tile]));
}

describe("燃煤电站单击和 R 旋转", () => {
  it("四种朝向均由左上角向右下展开，显示方向与整座造价，第四次回到 0", async () => {
    const tiles = await emptyMap();
    const anchor = { x: 62, y: 62 };
    expect(COAL_COST_CENTS).toBe(800_000);
    let rotation = 0;
    for (const expected of [0, 1, 2, 3]) {
      expect(rotation).toBe(expected);
      expect(rotatePlant(rotation, true)).toBe(expected);
      const preview = previewCoalPlant(anchor, rotation, tiles, 800_000);
      expect(preview.items.map((item) => item.coord)).toEqual([
        anchor, { x: 63, y: 62 }, { x: 62, y: 63 }, { x: 63, y: 63 },
      ]);
      expect(preview.items.every((item) => item.status === "valid")).toBe(true);
      expect(preview.text).toContain(`朝向 ${expected * 90}°`);
      expect(preview.text).toContain("¥8,000");
      expect(powerCommand("power_coal_s", anchor, anchor, bend, rotation)).toEqual({
        type: "PlaceBuilding", def_id: "power_coal_s", anchor, rotation: expected,
      });
      rotation = rotatePlant(rotation);
    }
    expect(rotation).toBe(0);
    expect(powerCommand("power_coal_s", start, end, bend, 0)).toBeNull();
    expect(powerCommand("power_coal_s", start, null, bend, 0)).toBeNull();
  });

  it("右边界、下边界、占用、非平地、余额不足均使整个占地标红", async () => {
    const tiles = await emptyMap();
    const check = (anchor: typeof start, reason: string, balance = 800_000) => {
      const preview = previewCoalPlant(anchor, 0, tiles, balance);
      expect(preview.invalid).toBe(true);
      expect(preview.items.filter((item) => item.status === "invalid")).toHaveLength(4);
      expect(preview.text).toContain(reason);
    };
    check({ x: 63, y: 1 }, "边界");
    check({ x: 0, y: 63 }, "边界");
    check(start, "还差 ¥100", 790_000);
    tiles.get(65)!.occupancy = "power_line";
    check(start, "占用");
    tiles.get(65)!.occupancy = "empty";
    tiles.get(65)!.terrain = "water";
    check(start, "水域不可建造");
  });

  it("按内核拒绝原因和实扣费用反馈，电站只报一次整座造价", () => {
    expect(powerFeedback("power_coal_s", rejected)).toMatchObject({ tone: "error", text: expect.stringContaining("占用") });
    expect(powerFeedback("power_coal_s", {
      ...rejected, rejected_tiles: [],
      error: { type: "InsufficientFunds", needed_cents: 800_000, available_cents: 500_000 },
    }).text).toContain("还差 ¥3,000");
    const built = powerFeedback("power_coal_s", {
      ...rejected, ok: true, accepted_tiles: [0, 1, 64, 65], rejected_tiles: [], error: null, total_cost_cents: 800_000,
    });
    expect(built.tone).toBe("success");
    expect(built.text).toContain("燃煤电站（花费 ¥8,000）");
  });
});

describe("高压线直线和 L 型路径", () => {
  it("Tab 切换折弯，按可铺格数计费，显示不足差额", async () => {
    const tiles = await emptyMap();
    expect(LINE_COST_CENTS).toBe(5_000);
    const straight = previewPath("power_line", start, { x: 2, y: 0 }, bend, tiles, 15_000);
    expect(straight.costCents).toBe(15_000);
    tiles.get(1)!.occupancy = "road";
    const horizontal = previewPath("power_line", start, end, bend, tiles, 15_000);
    expect(horizontal.costCents).toBe(15_000);
    expect(horizontal.text).toContain("高压线 3 格 · 预计 ¥150");
    expect(horizontal.items.map((item) => item.status)).toEqual(["valid", "invalid", "valid", "valid"]);
    const flipped = flipBend(bend);
    expect(flipBend(flipped)).toBe(bend);
    const vertical = previewPath("power_line", start, end, flipped, tiles, 15_000);
    expect(vertical.costCents).toBe(20_000);
    expect(vertical.text).toContain("还差 ¥50");
    expect(vertical.items.every((item) => item.status === "invalid")).toBe(true);
    expect(powerCommand("power_line", start, end, flipped, 3)).toEqual({
      type: "PlacePowerLinePath", start, end, bend: "vertical_first",
    });
  });

  it("全部或部分拒绝均有原因，部分成功用内核返回格数和金额", () => {
    const skipped = { ...rejected, ok: true, error: null };
    expect(powerFeedback("power_line", skipped).text).toContain("占用");
    const result = powerFeedback("power_line", { ...skipped, accepted_tiles: [0, 64], total_cost_cents: 10_000 });
    expect(result.text).toContain("2 格高压线（花费 ¥100）");
    expect(result.text).toMatch(/跳过 1 格.*占用/);
  });
});

describe("推土机轻确认", () => {
  it("命中任意一格都需确认，整座高亮，取消零派发，确认只派发一次", async () => {
    const tiles = await emptyMap();
    for (const index of [0, 1, 64, 65]) {
      Object.assign(tiles.get(index)!, {
        occupancy: "building", def_id: "power_coal_s", building_id: 4097, is_anchor: index === 0,
      });
    }
    for (const at of [start, { x: 1, y: 0 }, { x: 0, y: 1 }, { x: 1, y: 1 }]) {
      const preview = previewBulldoze(at, at, tiles);
      expect(preview).toMatchObject({ hasCore2x2: true, needsConfirm: true, removableCount: 4, refundCents: 240_000 });
      expect(preview.items).toHaveLength(4);
      const dispatch = vi.fn();
      const cancel = requestBulldoze(preview.needsConfirm, dispatch);
      expect(dispatch).not.toHaveBeenCalled();
      cancel!(false);
      cancel!(true);
      expect(dispatch).not.toHaveBeenCalled();
      const confirm = requestBulldoze(preview.needsConfirm, dispatch);
      confirm!(true);
      confirm!(true);
      expect(dispatch).toHaveBeenCalledTimes(1);
    }
    tiles.get(2)!.occupancy = "power_line";
    expect(previewBulldoze(start, end, tiles).refundCents).toBe(241_500);
    const line = { x: 2, y: 0 };
    const dispatch = vi.fn();
    expect(requestBulldoze(previewBulldoze(line, line, tiles).needsConfirm, dispatch)).toBeNull();
    expect(dispatch).toHaveBeenCalledTimes(1);
  });
});

describe("电力工具边界回归", () => {
  it("区划与余额不足同时报告，地图边缘优先提示越界且不绕至下一行", async () => {
    const tiles = await emptyMap();
    Object.assign(tiles.get(65)!, { occupancy: "zone", zone: "residential" });
    const preview = previewCoalPlant(start, 1, tiles, 700_000);
    expect(preview.text).toMatch(/区划.*还差 ¥1,000/);
    expect(preview.items.every((item) => item.status === "invalid")).toBe(true);
    tiles.get(63)!.occupancy = "building";
    const edge = previewCoalPlant({ x: 63, y: 0 }, 1, tiles, 700_000);
    expect(edge.text).toMatch(/边界.*还差 ¥1,000/);
    expect(edge.items).toHaveLength(4);
    expect(edge.items.every((item) => item.status === "invalid")).toBe(true);
  });

  it("高压线不和路、线、建筑或区划共格，跳过水域，只计可铺格", async () => {
    const tiles = await emptyMap();
    tiles.get(1)!.occupancy = "road";
    tiles.get(2)!.occupancy = "power_line";
    tiles.get(3)!.occupancy = "building";
    tiles.get(4)!.occupancy = "zone";
    tiles.get(5)!.terrain = "water";
    const preview = previewPath("power_line", start, { x: 6, y: 0 }, bend, tiles, 10_000);
    expect(preview.costCents).toBe(10_000);
    expect(preview.items.filter(({ status }) => status === "valid").map(({ coord }) => coord.x)).toEqual([0, 6]);
    expect(preview.text).toContain("高压线 2 格");
  });

  it("Map、稠密、乱序和带空槽数组都能补齐两座电站，不重复计费", async () => {
    const tiles = await emptyMap();
    const sparse: TileSnapshot[] = [];
    for (const index of [1, 2, 65, 66, 3, 4, 67, 68]) {
      const tile = tiles.get(index)!;
      Object.assign(tile, { occupancy: "building", def_id: "power_coal_s", building_id: index % 64 < 3 ? 4100 : 4101 });
      sparse[index] = tile;
    }
    const dense = [...tiles.values()];
    const reordered = dense.slice();
    [reordered[2], reordered[5]] = [dense[5]!, dense[2]!];
    const from = { x: 2, y: 0 };
    const to = { x: 3, y: 1 };
    for (const lookup of [tiles, dense, sparse, reordered, sparse.filter(Boolean).reverse()]) {
      const result = needsBulldozeConfirm(from, to, lookup, { plantCostCents: COAL_COST_CENTS });
      expect(result).toMatchObject({ needsConfirm: true, removableCount: 8, refundCents: 480_000 });
      expect(new Set(result.removableTiles.map(({ x, y }) => x + y * 64)).size).toBe(8);
    }
    expect(needsBulldozeConfirm(from, to, tiles).refundCents).toBe(0);
  });
});
