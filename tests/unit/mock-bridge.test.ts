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

/**
 * MockSimBridge 薄桩契约（D-T-16、tech-architecture §10.2、接口文档 §3.6）：
 * 只注入场景快照、原样返回预置 CommandResult、原样推送测试给的 StateFrame；
 * 不扣款、不判占用/余额、不算道路掩码。游戏规则由 cargo 的
 * crates/sim-core/tests/v0001_acceptance.rs 覆盖。
 */

function roadCommand(x: number, y: number): SimCommand {
  return {
    type: "PlaceRoadPath",
    start: { x, y },
    end: { x, y },
    bend: "horizontal_first",
  };
}

function presetResult(overrides: Partial<CommandResult> = {}): CommandResult {
  return {
    ok: true,
    command_id: 7,
    city_epoch: 1,
    state_seq: 2,
    accepted_tiles: [10 * MAP_WIDTH + 10],
    rejected_tiles: [],
    total_cost_cents: 10_000,
    error: null,
    ...overrides,
  };
}

describe("MockSimBridge 薄桩注入契约（接口文档 §3.6）", () => {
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

  it("dispatch 默认透传空结果，不扣款、不推帧", async () => {
    const result = await bridge.dispatch(roadCommand(10, 10));
    expect(result).toEqual({
      ok: true,
      command_id: 1,
      city_epoch: 1,
      state_seq: 0,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: null,
    });
    expect(frames).toHaveLength(0);

    const snapshot = await bridge.getFullSnapshot();
    expect(snapshot.hud.treasury_cents).toBe(5_000_000);
    expect(snapshot.tiles[10 * MAP_WIDTH + 10]?.occupancy).toBe("empty");
  });

  it("注入的 CommandResult 原样返回，薄桩不落地任何规则", async () => {
    const preset = presetResult();
    bridge.controller.setNextCommandResult(preset);
    expect(await bridge.dispatch(roadCommand(10, 10))).toEqual(preset);

    // 薄桩不扣款、不改地块、也不替测试推帧；状态由测试通过 emitStateFrame 注入。
    const snapshot = await bridge.getFullSnapshot();
    expect(snapshot.hud.treasury_cents).toBe(5_000_000);
    expect(snapshot.tiles[10 * MAP_WIDTH + 10]?.occupancy).toBe("empty");
    expect(frames).toHaveLength(0);

    bridge.controller.emitStateFrame({
      city_epoch: snapshot.city_epoch,
      state_seq: snapshot.state_seq + 1,
      hud: { ...snapshot.hud, treasury_cents: 4_990_000 },
      dirty_tiles: [
        {
          index: 10 * MAP_WIDTH + 10,
          terrain: "plain",
          occupancy: "road",
          zone: null,
          def_id: "road_basic",
          level: 1,
          building_id: null,
          is_anchor: true,
          road_mask: 0,
          flags: 0,
          rotation: 0,
        },
      ],
      overlay_rev: 0,
    });
    expect(frames.at(-1)?.hud.treasury_cents).toBe(4_990_000);
    expect(frames.at(-1)?.dirty_tiles[0]?.occupancy).toBe("road");
  });

  it("同格连续 dispatch 不判占用，逐次原样透传", async () => {
    const first = presetResult();
    bridge.controller.setNextCommandResult(first);
    expect(await bridge.dispatch(roadCommand(5, 5))).toEqual(first);

    // 未注入时返回默认空结果：薄桩不判断“该格已被占用”。
    const second = await bridge.dispatch(roadCommand(5, 5));
    expect(second.ok).toBe(true);
    expect(second.accepted_tiles).toEqual([]);
    expect(second.total_cost_cents).toBe(0);
    expect((await bridge.getFullSnapshot()).hud.treasury_cents).toBe(5_000_000);
  });

  it("low_funds / empty_funds 只改初始快照国库，注入的 InsufficientFunds 原样返回", async () => {
    const low = new MockSimBridge({ scenario: "low_funds" });
    expect((await low.getFullSnapshot()).hud.treasury_cents).toBe(5_000);
    const empty = new MockSimBridge({ scenario: "empty_funds" });
    expect((await empty.getFullSnapshot()).hud.treasury_cents).toBe(0);

    const preset: CommandResult = {
      ok: false,
      command_id: 3,
      city_epoch: 1,
      state_seq: 0,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: { type: "InsufficientFunds", needed_cents: 99_999, available_cents: 7_777 },
    };
    low.controller.setNextCommandResult(preset);
    expect(await low.dispatch(roadCommand(1, 1))).toEqual(preset);
  });

  it("拖拽指令不作规则判断，预置 UnsupportedInVersion 原样返回", async () => {
    const drag: SimCommand = {
      type: "PlaceRoadPath",
      start: { x: 1, y: 1 },
      end: { x: 4, y: 1 },
      bend: "horizontal_first",
    };

    // 未注入时薄桩只返回空结果，不实现 0.0.0.1 的拖拽拒绝规则。
    const passthrough = await bridge.dispatch(drag);
    expect(passthrough.ok).toBe(true);
    expect(passthrough.accepted_tiles).toEqual([]);

    const preset: CommandResult = {
      ok: false,
      command_id: 4,
      city_epoch: 1,
      state_seq: 0,
      accepted_tiles: [],
      rejected_tiles: [],
      total_cost_cents: 0,
      error: { type: "UnsupportedInVersion", feature: "drag_road_path" },
    };
    bridge.controller.setNextCommandResult(preset);
    expect(await bridge.dispatch(drag)).toEqual(preset);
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

    const next = await bridge.dispatch(roadCommand(2, 2));
    expect(next).toMatchObject({ ok: true, accepted_tiles: [], total_cost_cents: 0 });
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
