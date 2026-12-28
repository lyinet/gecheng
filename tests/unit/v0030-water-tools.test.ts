import { describe, expect, it, vi } from "vitest";
import { MockSimBridge, type CommandResult, type TileSnapshot } from "@gecheng/shared-protocol";
import {
  WATER_TOWER_COST_CENTS,
  createBuildInput,
  isFacilityTool,
  previewBulldoze,
  previewFacility,
  requestBulldoze,
  rotateFacility,
  utilityCommand,
  utilityFeedback,
} from "../../apps/desktop/src/build-tools";

const tower = "water_tower_s";
const anchor = { x: 2, y: 0 };
const bend = "horizontal_first";

async function emptyMap() {
  const { tiles } = await new MockSimBridge().getFullSnapshot();
  return new Map<number, TileSnapshot>(tiles.map((tile) => [tile.index, tile]));
}

describe("市政水塔", () => {
  it("右下角可放 1×1，R 旋转四次回到原方向，长按不连转，方向随命令发送", async () => {
    const tiles = await emptyMap();
    const corner = { x: 63, y: 63 };
    expect(isFacilityTool(tower)).toBe(true);
    expect(WATER_TOWER_COST_CENTS).toBe(200_000);
    let rotation = 0;
    for (const direction of [0, 1, 2, 3]) {
      expect(rotateFacility(rotation, true)).toBe(direction);
      const preview = previewFacility(tower, corner, rotation, tiles, 200_000);
      expect(preview.items).toEqual([{ coord: corner, status: "valid" }]);
      expect(preview.invalid).toBe(false);
      expect(preview.insufficient).toBe(false);
      expect(preview.text).toContain(`市政水塔 1×1 · 朝向 ${direction * 90}°（R 旋转）`);
      expect(preview.text).toContain("¥2,000");
      expect(utilityCommand(tower, corner, corner, bend, rotation)).toEqual({
        type: "PlaceBuilding", def_id: tower, anchor: corner, rotation: direction,
      });
      rotation = rotateFacility(rotation);
    }
    expect(rotation).toBe(0);
  });

  it("拖到别格或移出地图松手不会生成放置命令", () => {
    expect(utilityCommand(tower, anchor, { x: 2, y: 1 }, bend, 1)).toBeNull();
    expect(utilityCommand(tower, anchor, null, bend, 2)).toBeNull();
  });

  it.each(["water_tower_s", "power_coal_s"] as const)("%s 拖出再回原格不放置，取消后松手无效", (tool) => {
    const input = createBuildInput();
    for (const via of [{ x: 3, y: 0 }, null]) {
      input.start(tool, anchor);
      input.move(via);
      input.move(anchor);
      const session = input.end()!;
      expect(session.moved).toBe(true);
      expect(utilityCommand(tool, session.start, anchor, session.bend, input.rotation, session.moved)).toBeNull();
      expect(input.end()).toBeNull();
    }
    input.start(tool, anchor);
    input.rotate(false);
    input.reset();
    expect(input.drag).toBeNull();
    expect(input.end()).toBeNull();
    expect(input.rotation).toBe(0);
  });

  it("水塔和电站双向切换后从零度预览，正常点击仅结算一次", async () => {
    const input = createBuildInput();
    const tiles = await emptyMap();
    for (const tool of [tower, "power_coal_s", tower] as const) {
      input.reset();
      const initial = previewFacility(tool, anchor, input.rotation, tiles, 800_000);
      expect(initial.text).toContain("朝向 0°");
      expect(initial.items).toHaveLength(tool === tower ? 1 : 4);
      input.rotate(false);
      input.rotate(true);
      input.start(tool, anchor);
      input.move({ ...anchor });
      const session = input.end()!;
      expect(utilityCommand(tool, session.start, anchor, session.bend, input.rotation, session.moved)).toEqual({
        type: "PlaceBuilding", def_id: tool, anchor, rotation: 1,
      });
      expect(input.end()).toBeNull();
    }
  });

  it("越界、地形、占用、区划和余额不足均标红，同时显示占地与资金问题", async () => {
    const tiles = await emptyMap();
    function invalid(reason: string, coord = anchor, balance = 200_000) {
      const preview = previewFacility(tower, coord, 0, tiles, balance);
      expect(preview.items).toEqual([{ coord, status: "invalid" }]);
      expect(preview.invalid).toBe(true);
      expect(preview.insufficient).toBe(balance < 200_000);
      expect(preview.text).toContain(reason);
      if (preview.insufficient) expect(preview.text).toContain("资金不足（还差 ¥500）");
    }
    invalid("超出地图边界", { x: 64, y: 0 });
    invalid("超出地图边界", { x: 0, y: -1 });
    invalid("资金不足", anchor, 150_000);
    const tile = tiles.get(2)!;
    tile.terrain = "water";
    invalid("水域不可建造");
    tile.terrain = "plain";
    tile.occupancy = "building";
    invalid("地块已占用");
    tile.occupancy = "zone";
    invalid("地块已有区划", anchor, 150_000);
  });

  it("反馈采用内核拒绝原因、资金差额和实际扣款", () => {
    const failed: CommandResult = {
      city_epoch: 1, state_seq: 1, command_id: 1, ok: false, accepted_tiles: [], rejected_tiles: [],
      total_cost_cents: 0, error: { type: "InvalidArgument", message: "占地无效" },
    };
    for (const [reason, text] of [
      ["occupied", "地块已占用，无法重复建造"],
      ["out_of_bounds", "超出地图边界，无法建造"],
      ["invalid_terrain", "该地形不可建造"],
    ] as const) {
      expect(utilityFeedback(tower, {
        ...failed, rejected_tiles: [{ index: 2, coord: anchor, reason }],
      })).toEqual({ tone: "error", text });
    }
    expect(utilityFeedback(tower, {
      ...failed, error: { type: "InsufficientFunds", needed_cents: 200_000, available_cents: 35_000 },
    })).toEqual({ tone: "error", text: "资金不足（还差 ¥1,650）" });
    expect(utilityFeedback(tower, {
      ...failed, ok: true, accepted_tiles: [2], total_cost_cents: 200_000, error: null,
    })).toEqual({ tone: "success", text: "已建造市政水塔（花费 ¥2,000）" });
  });
});

describe("推土轻确认", () => {
  it.each([
    { name: "单座水塔", end: anchor, count: 1, refund: 60_000 },
    { name: "水塔和部分电站", end: { x: 1, y: 0 }, count: 5, refund: 300_000 },
    { name: "水塔和整座电站", end: { x: 0, y: 1 }, count: 5, refund: 300_000 },
  ])("$name 只确认一次，取消零派发，确认只派发原始矩形", async ({ end, count, refund }) => {
    const tiles = await emptyMap();
    Object.assign(tiles.get(2)!, { occupancy: "building", def_id: tower, building_id: 41, is_anchor: true });
    for (const index of [0, 1, 64, 65]) {
      Object.assign(tiles.get(index)!, {
        occupancy: "building", def_id: "power_coal_s", building_id: 40, is_anchor: index === 0,
      });
    }
    const preview = previewBulldoze(anchor, end, tiles);
    expect(preview).toMatchObject({
      needsConfirm: true, hasWaterTower: true, hasCore2x2: count > 1, removableCount: count, refundCents: refund,
    });
    expect(preview.facilities).toBe(count === 1 ? "市政水塔" : "整座核心设施和市政水塔");
    const highlighted = preview.items.filter((item) => item.status === "bulldoze");
    expect(highlighted).toHaveLength(count);
    expect(highlighted.map(({ coord }) => coord.x + 64 * coord.y).sort((a, b) => a - b))
      .toEqual(count === 1 ? [2] : [0, 1, 2, 64, 65]);
    const dispatch = vi.fn();
    const ask = () => requestBulldoze(preview.needsConfirm, () => dispatch(preview.command));
    const cancel = ask();
    cancel!(false);
    cancel!(true);
    expect(dispatch).not.toHaveBeenCalled();
    const confirm = ask();
    expect(dispatch).not.toHaveBeenCalled();
    confirm!(true);
    confirm!(true);
    expect(dispatch.mock.calls).toEqual([[{ type: "BulldozeRect", start: anchor, end }]]);
  });

  it("确认期间再点其他格仅取消，Esc、切换工具和重复确认均不能误派发", () => {
    const input = createBuildInput();
    const dispatch = vi.fn();
    expect(input.bulldoze(true, dispatch)).toBe(true);
    expect(input.awaitingConfirm).toBe(true);
    expect(input.start("bulldoze", { x: 5, y: 1 })).toBeNull();
    expect(input.move(anchor)).toBeNull();
    expect(input.end()).toBeNull();
    expect(input.awaitingConfirm).toBe(false);
    input.finishConfirm(true);
    input.bulldoze(true, dispatch);
    input.finishConfirm();
    input.finishConfirm(true);
    input.bulldoze(true, dispatch);
    input.reset();
    input.finishConfirm(true);
    expect(dispatch).not.toHaveBeenCalled();
    input.bulldoze(true, dispatch);
    input.finishConfirm(true);
    input.finishConfirm(true);
    expect(dispatch).toHaveBeenCalledTimes(1);
    expect(input.bulldoze(false, dispatch)).toBe(false);
    expect(dispatch).toHaveBeenCalledTimes(2);
  });

  it("按建筑 ID 去重，多座水塔分别返还", async () => {
    const tiles = await emptyMap();
    for (const index of [0, 1, 2]) {
      Object.assign(tiles.get(index)!, { occupancy: "building", def_id: tower, building_id: index === 0 ? 41 : 42 });
    }
    expect(previewBulldoze({ x: 0, y: 0 }, anchor, tiles)).toMatchObject({
      needsConfirm: true, hasCore2x2: false, refundCents: 120_000,
    });
  });
});
