import { describe, expect, expectTypeOf, it } from "vitest";
import {
  MAX_SAFE_INT,
  assertPlayerCommand,
  assertSafeInteger,
  validateCommandResultSafeIntegers,
  validateFullSnapshotSafeIntegers,
  validateStateFrameSafeIntegers,
  type CommandResult,
  type FullSnapshot,
  type HudSnapshot,
  type MonthRecord,
  type ReplayCommand,
  type ReplayEntry,
  type SimCommand,
  type StateFrame,
} from "@gecheng/shared-protocol";

function makeHud(overrides: Partial<HudSnapshot> = {}): HudSnapshot {
  return {
    tick: 0,
    year: 1,
    month: 1,
    day: 1,
    speed: "paused",
    treasury_cents: 5_000_000,
    last_month_net_cents: 0,
    monthly_records: [],
    tax_r: 9,
    tax_c: 9,
    tax_i: 9,
    budget_power: 100,
    budget_water: 100,
    deficit_warning: false,
    is_bankrupt: false,
    emergency_aid_available: false,
    emergency_aid_claimed: false,
    population: 0,
    jobs_industrial_raw: 0,
    displaced_jobs: 0,
    jobs_ai: 0,
    effective_jobs: 0,
    unemployment_bp: 0,
    happiness_avg: null,
    demand_r: 0,
    demand_c: 0,
    demand_i: 0,
    power_supply: 0,
    power_demand: 0,
    power_outage: false,
    water_supply: 0,
    water_demand: 0,
    water_outage: false,
    alerts_count: 0,
    alerts: [],
    milestone_mask: 0,
    pending_proposals: 0,
    ai_mode: "local_rule",
    ...overrides,
  };
}

function makeSnapshot(overrides: Partial<FullSnapshot> = {}): FullSnapshot {
  return {
    city_id: "city-unit",
    city_name: "格城",
    map_id: "plain",
    city_epoch: 1,
    state_seq: 0,
    overlay_rev: 0,
    display_version: "0.0.0.1",
    map_width: 64,
    map_height: 64,
    hud: makeHud(),
    tiles: [],
    ...overrides,
  };
}

function makeCommandResult(overrides: Partial<CommandResult> = {}): CommandResult {
  return {
    ok: true,
    command_id: 1,
    city_epoch: 1,
    state_seq: 1,
    accepted_tiles: [0],
    rejected_tiles: [],
    total_cost_cents: 10_000,
    error: null,
    ...overrides,
  };
}

it("完整回放可携带提案效果，玩家指令在类型和运行时均排除提案（D-T-04）", () => {
  expectTypeOf<ReplayEntry["command"]>().toEqualTypeOf<ReplayCommand>();
  expectTypeOf<Extract<SimCommand, { type: "ResolveProposal" }>>().toBeNever();
  const command: ReplayCommand = {
    type: "ResolveProposal", proposal_id: 1, result: "a", arrived_tick: 0,
    template_id: "city_festival", template_version: 1,
    effects: [{ type: "TreasuryDelta", amount_yuan: 500 }],
  };
  expect(() => assertPlayerCommand(command)).toThrow(TypeError);
});

describe("Bridge 安全整数边界（D-T-02）", () => {
  it("接受 ±(2^53−1) 边界值", () => {
    expect(assertSafeInteger(MAX_SAFE_INT, "v")).toBe(MAX_SAFE_INT);
    expect(assertSafeInteger(-MAX_SAFE_INT, "v")).toBe(-MAX_SAFE_INT);
    expect(assertSafeInteger(0, "v")).toBe(0);
  });

  it("拒绝越界与非整数", () => {
    expect(() => assertSafeInteger(MAX_SAFE_INT + 1, "v")).toThrow(RangeError);
    expect(() => assertSafeInteger(-MAX_SAFE_INT - 1, "v")).toThrow(RangeError);
    expect(() => assertSafeInteger(Number.NaN, "v")).toThrow(RangeError);
    expect(() => assertSafeInteger(Number.POSITIVE_INFINITY, "v")).toThrow(RangeError);
    expect(() => assertSafeInteger(1.5, "v")).toThrow(RangeError);
  });

  it("全量快照中的国库 / 时间戳越界时被拒绝", () => {
    expect(validateFullSnapshotSafeIntegers(makeSnapshot())).toBeTruthy();
    expect(() =>
      validateFullSnapshotSafeIntegers(
        makeSnapshot({ hud: makeHud({ treasury_cents: MAX_SAFE_INT + 1 }) }),
      ),
    ).toThrow(RangeError);
    expect(() =>
      validateFullSnapshotSafeIntegers(makeSnapshot({ hud: makeHud({ tick: MAX_SAFE_INT + 1 }) })),
    ).toThrow(RangeError);
  });

  it.each(["jobs_industrial_raw", "displaced_jobs", "jobs_ai", "effective_jobs"] as const)(
    "快照和状态帧拒绝越界的岗位字段 %s",
    (field) => {
      const hud = makeHud({ [field]: MAX_SAFE_INT + 1 });
      expect(() => validateFullSnapshotSafeIntegers(makeSnapshot({ hud }))).toThrow(RangeError);
      expect(() =>
        validateStateFrameSafeIntegers({
          city_epoch: 1,
          state_seq: 1,
          hud,
          dirty_tiles: [],
          overlay_rev: 0,
        }),
      ).toThrow(RangeError);
    },
  );

  it("状态帧中的 state_seq 与脏地块 ID 越界时被拒绝", () => {
    const frame: StateFrame = {
      city_epoch: 1,
      state_seq: 1,
      hud: makeHud(),
      dirty_tiles: [],
      overlay_rev: 0,
    };
    expect(validateStateFrameSafeIntegers(frame)).toBeTruthy();
    expect(() =>
      validateStateFrameSafeIntegers({ ...frame, state_seq: MAX_SAFE_INT + 1 }),
    ).toThrow(RangeError);
    expect(() =>
      validateStateFrameSafeIntegers({
        ...frame,
        dirty_tiles: [
          {
            index: 0,
            terrain: "plain",
            occupancy: "road",
            zone: null,
            def_id: "road_basic",
            level: 1,
            building_id: MAX_SAFE_INT + 1,
            is_anchor: true,
            road_mask: 0,
            flags: 0,
            rotation: 0,
          },
        ],
      }),
    ).toThrow(RangeError);
  });

  it("月度记录兼容缺省的一次性收支，并复核各项金额的安全范围", () => {
    const frame: StateFrame = {
      city_epoch: 1,
      state_seq: 1,
      hud: makeHud(),
      dirty_tiles: [],
      overlay_rev: 0,
    };
    const record = {
      year: 1,
      month: 1,
      residential_tax_cents: 15_180,
      commercial_tax_cents: 8_208,
      industrial_tax_cents: 11_880,
      ai_tax_cents: 0,
      road_upkeep_cents: 12_000,
      net_cents: 23_268,
    };
    expect(
      validateStateFrameSafeIntegers({ ...frame, hud: makeHud({ monthly_records: [record] }) }),
    ).toBeTruthy();
    expectTypeOf<MonthRecord["one_time_cents"]>().toEqualTypeOf<number | undefined>();
    for (const one_time_cents of [-MAX_SAFE_INT, 0, MAX_SAFE_INT]) {
      const hud = makeHud({ monthly_records: [{ ...record, one_time_cents }] });
      expect(validateStateFrameSafeIntegers({ ...frame, hud }).hud).toBe(hud);
    }
    for (const one_time_cents of [-MAX_SAFE_INT - 1, MAX_SAFE_INT + 1, 0.5]) {
      const hud = makeHud({ monthly_records: [{ ...record, one_time_cents }] });
      expect(() => validateFullSnapshotSafeIntegers(makeSnapshot({ hud }))).toThrow(/one_time_cents/);
      expect(() => validateStateFrameSafeIntegers({ ...frame, hud })).toThrow(/one_time_cents/);
    }
    expect(() =>
      validateStateFrameSafeIntegers({
        ...frame,
        hud: makeHud({
          monthly_records: [{ ...record, commercial_tax_cents: MAX_SAFE_INT + 1 }],
        }),
      }),
    ).toThrow(/commercial_tax_cents/);
    expect(() =>
      validateStateFrameSafeIntegers({
        ...frame,
        hud: makeHud({
          monthly_records: [{ ...record, industrial_tax_cents: MAX_SAFE_INT + 1 }],
        }),
      }),
    ).toThrow(/industrial_tax_cents/);
    expect(() =>
      validateStateFrameSafeIntegers({
        ...frame,
        hud: makeHud({
          monthly_records: [{ ...record, ai_tax_cents: MAX_SAFE_INT + 1 }],
        }),
      }),
    ).toThrow(/ai_tax_cents/);
    expect(() =>
      validateFullSnapshotSafeIntegers(
        makeSnapshot({
          hud: makeHud({
            monthly_records: [{ ...record, commercial_tax_cents: MAX_SAFE_INT + 1 }],
          }),
        }),
      ),
    ).toThrow(/commercial_tax_cents/);
  });

  it("CommandResult 的费用与 InsufficientFunds 明细越界时被拒绝", () => {
    expect(validateCommandResultSafeIntegers(makeCommandResult())).toBeTruthy();
    expect(() =>
      validateCommandResultSafeIntegers(makeCommandResult({ total_cost_cents: MAX_SAFE_INT + 1 })),
    ).toThrow(RangeError);
    expect(() =>
      validateCommandResultSafeIntegers(
        makeCommandResult({
          ok: false,
          error: {
            type: "InsufficientFunds",
            needed_cents: MAX_SAFE_INT + 1,
            available_cents: 0,
          },
        }),
      ),
    ).toThrow(RangeError);
  });
});
