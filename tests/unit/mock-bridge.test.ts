import { beforeEach, describe, expect, it } from "vitest";
import {
  MAP_HEIGHT,
  MAP_WIDTH,
  MockSimBridge,
  TILE_COUNT,
  TILE_FLAG_ABANDONED,
  TILE_FLAG_CONSTRUCTING,
  TILE_FLAG_NO_POWER,
  TILE_FLAG_NO_WATER,
  type CommandResult,
  type SimCommand,
  type StateFrame,
} from "@gecheng/shared-protocol";

/**
 * MockSimBridge 薄桩契约（D-T-16、tech-architecture §10.2、接口文档 §3.6）：
 * 只注入场景快照、原样返回预置 CommandResult、合并脏格后随 StateFrame 发布预警；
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

  it("预警按建筑锚点聚合，跨帧保留未变地块，按占格均值和全市阈值解除", async () => {
    const { hud, tiles, city_epoch } = await bridge.getFullSnapshot();
    expect(hud.alerts).toEqual([]);
    const cells = new Uint8Array(TILE_COUNT);
    cells.fill(90);
    cells[4] = 12;
    bridge.controller.setPollutionOverlay({ city_epoch, state_seq: 1, cells });
    const home = (index: number, flags: number) => ({
      ...tiles[index]!, occupancy: "building" as const, def_id: "res_lv1", level: 1,
      building_id: index + 1, is_anchor: true, flags,
    });
    const both = TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER;
    bridge.controller.emitStateFrame({
      city_epoch, state_seq: 1, overlay_rev: 1,
      hud: { ...hud, power_outage: true, water_outage: true, deficit_warning: true, unemployment_bp: 1801 },
      dirty_tiles: [
        home(12, TILE_FLAG_ABANDONED), home(8, TILE_FLAG_CONSTRUCTING),
        { ...home(5, both), is_anchor: false, building_id: 5 },
        home(4, both), home(0, TILE_FLAG_NO_POWER | TILE_FLAG_ABANDONED),
      ],
    });
    const expected = [
      { kind: "power_outage", affected_count: 2, target_index: 0 },
      { kind: "water_shortage", affected_count: 1, target_index: 4 },
      { kind: "fiscal_deficit", affected_count: 0, target_index: null },
      { kind: "residential_pollution", affected_count: 1, target_index: 4 },
      { kind: "high_unemployment", affected_count: 0, target_index: null },
      { kind: "abandoned", affected_count: 2, target_index: 0 },
    ];
    expect(frames[0]?.hud.alerts).toEqual(expected);
    expect(frames[0]?.hud.alerts_count).toBe(2);
    expect((await bridge.getFullSnapshot()).hud.alerts).toEqual(expected);

    cells[4] = 11;
    bridge.controller.setPollutionOverlay({ city_epoch, state_seq: 2, cells });
    bridge.controller.emitStateFrame({
      city_epoch, state_seq: 2, overlay_rev: 2,
      hud: { ...hud, power_outage: true, water_outage: true, unemployment_bp: 1800 },
      dirty_tiles: [tiles[0]!, tiles[12]!],
    });
    expect(frames[1]?.hud.alerts).toEqual([
      { kind: "power_outage", affected_count: 1, target_index: 4 },
      { kind: "water_shortage", affected_count: 1, target_index: 4 },
    ]);
  });

  it("污染图层缺失、损坏或属于其他城市时，不用旧检查结果触发住宅重污染", async () => {
    const { hud, tiles, city_epoch } = await bridge.getFullSnapshot();
    const home = {
      ...tiles[2]!, occupancy: "building" as const, def_id: "res_lv1", level: 1,
      building_id: 3, is_anchor: true,
    };
    bridge.controller.setBuildingInspection({
      city_epoch, state_seq: 0, index: 2, anchor_index: 2, building_id: 3,
      def_id: "res_lv1", level: 1, abandoned: false, residents: 8, resident_capacity: 10,
      jobs: 0, job_capacity: 0, powered: true, watered: true, land_value: 40, pollution: 90,
      good_days: 0, bad_days: 1, recover_days: 0, satisfaction: null,
    });
    const cells = new Uint8Array(TILE_COUNT);
    cells[2] = 90;
    const overlay = { city_epoch, state_seq: 1, cells };
    bridge.controller.setPollutionOverlay(overlay);
    bridge.controller.emitStateFrame({
      city_epoch, state_seq: 1, overlay_rev: 1, hud, dirty_tiles: [home],
    });
    expect(frames[0]?.hud.alerts).toEqual([
      { kind: "residential_pollution", affected_count: 1, target_index: 2 },
    ]);
    for (const invalid of [null, new Uint8Array(1), { ...overlay, city_epoch: city_epoch + 1 }]) {
      bridge.controller.setPollutionOverlay(invalid);
      const seq = frames.length + 1;
      bridge.controller.emitStateFrame({
        city_epoch, state_seq: seq, overlay_rev: seq, hud, dirty_tiles: [],
      });
      expect(frames.at(-1)?.hud.alerts).toEqual([]);
    }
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
