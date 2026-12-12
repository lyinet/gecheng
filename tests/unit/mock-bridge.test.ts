import { beforeEach, describe, expect, it } from "vitest";
import {
  MAP_HEIGHT,
  MAP_WIDTH,
  MockSimBridge,
  TILE_COUNT,
  type CommandResult,
  type SimCommand,
  type StateFrame,
} from "@gecheng/shared-protocol";

function roadCommand(x: number, y: number): SimCommand {
  return {
    type: "PlaceRoadPath",
    start: { x, y },
    end: { x, y },
    bend: "horizontal_first",
  };
}

describe("MockSimBridge 注入契约（接口文档 §3.6）", () => {
  let bridge: MockSimBridge;
  let frames: StateFrame[];

  beforeEach(() => {
    bridge = new MockSimBridge({ displayVersion: "0.0.0.1" });
    frames = [];
    void bridge.subscribeState((frame) => frames.push(frame));
  });

  it("默认开局与 0.0.0.1 冻结值一致", async () => {
    const snapshot = await bridge.getFullSnapshot();
    expect(snapshot.display_version).toBe("0.0.0.1");
    expect(snapshot.map_width).toBe(MAP_WIDTH);
    expect(snapshot.map_height).toBe(MAP_HEIGHT);
    expect(snapshot.hud.treasury_cents).toBe(5_000_000);
    expect(snapshot.hud.tick).toBe(0);
    expect([snapshot.hud.year, snapshot.hud.month, snapshot.hud.day]).toEqual([1, 1, 1]);
    expect(snapshot.hud.speed).toBe("paused");
    expect(snapshot.tiles).toHaveLength(TILE_COUNT);
    expect(snapshot.tiles.every((tile) => tile.occupancy === "empty")).toBe(true);
  });

  it("单格铺路返回预置 CommandResult 并推送新状态帧", async () => {
    const result = await bridge.dispatch(roadCommand(10, 10));
    expect(result.ok).toBe(true);
    expect(result.accepted_tiles).toEqual([10 * MAP_WIDTH + 10]);
    expect(result.total_cost_cents).toBe(10_000);
    expect(result.error).toBeNull();

    const snapshot = await bridge.getFullSnapshot();
    expect(snapshot.hud.treasury_cents).toBe(4_990_000);
    expect(snapshot.tiles[10 * MAP_WIDTH + 10]?.occupancy).toBe("road");
    expect(frames).toHaveLength(1);
    expect(frames[0]?.hud.treasury_cents).toBe(4_990_000);
    expect(frames[0]?.dirty_tiles.map((tile) => tile.index)).toEqual([10 * MAP_WIDTH + 10]);
  });

  it("同格重复点击跳过且不扣款", async () => {
    await bridge.dispatch(roadCommand(5, 5));
    const before = frames.length;
    const result = await bridge.dispatch(roadCommand(5, 5));
    expect(result.ok).toBe(true);
    expect(result.accepted_tiles).toEqual([]);
    expect(result.rejected_tiles[0]?.reason).toBe("occupied");
    expect(result.total_cost_cents).toBe(0);
    expect((await bridge.getFullSnapshot()).hud.treasury_cents).toBe(4_990_000);
    expect(frames.length).toBe(before);
  });

  it("低资金与零资金场景返回 InsufficientFunds", async () => {
    const low = new MockSimBridge({ scenario: "low_funds" });
    const lowResult = await low.dispatch(roadCommand(1, 1));
    expect(lowResult.ok).toBe(false);
    expect(lowResult.error).toEqual({
      type: "InsufficientFunds",
      needed_cents: 10_000,
      available_cents: 5_000,
    });

    const empty = new MockSimBridge({ scenario: "empty_funds" });
    const emptyResult = await empty.dispatch(roadCommand(1, 1));
    expect(emptyResult.ok).toBe(false);
    expect(emptyResult.error).toEqual({
      type: "InsufficientFunds",
      needed_cents: 10_000,
      available_cents: 0,
    });
  });

  it("0.0.0.1 拒绝拖拽批量铺路", async () => {
    const result = await bridge.dispatch({
      type: "PlaceRoadPath",
      start: { x: 1, y: 1 },
      end: { x: 4, y: 1 },
      bend: "horizontal_first",
    });
    expect(result.ok).toBe(false);
    expect(result.error).toEqual({ type: "UnsupportedInVersion", feature: "drag_road_path" });
    expect((await bridge.getFullSnapshot()).hud.treasury_cents).toBe(5_000_000);
  });

  it("setNextCommandResult 只覆写下一次 dispatch", async () => {
    const override: CommandResult = {
      ok: false,
      command_id: 99,
      city_epoch: 1,
      state_seq: 0,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: { type: "InternalError", message: "注入" },
    };
    bridge.controller.setNextCommandResult(override);
    expect(await bridge.dispatch(roadCommand(2, 2))).toEqual(override);
    expect(await bridge.dispatch(roadCommand(2, 2))).toMatchObject({ ok: true, total_cost_cents: 10_000 });
  });

  it("emitStateFrame 可注入任意状态帧；reset 可重置国库与纪元", async () => {
    bridge.controller.reset({ treasuryCents: 4_321_000, cityEpoch: 7 });
    const snapshot = await bridge.getFullSnapshot();
    expect(snapshot.city_epoch).toBe(7);
    expect(snapshot.hud.treasury_cents).toBe(4_321_000);

    bridge.controller.emitStateFrame({
      city_epoch: 7,
      state_seq: 1,
      hud: { ...snapshot.hud, treasury_cents: 4_321_000 },
      dirty_tiles: [],
      overlay_rev: 0,
    });
    expect(frames.at(-1)?.hud.treasury_cents).toBe(4_321_000);
  });
});