import { describe, expect, it } from "vitest";
import { CityViewport } from "@gecheng/renderer";
import {
  MockSimBridge,
  validateCommandResultSafeIntegers,
  type CommandResult,
  type SimCommand,
} from "@gecheng/shared-protocol";

/**
 * v0.0.0.2 前端单测（接口确认 docs/ipc-v0.0.0.2.md）：
 * - getFpsStats 补齐 p95FrameMs / drawCalls / instanceCount，供浏览器验收 1 读取；
 * - CommandResult 允许负 total_cost_cents（拆除返还），安全整数复核仍生效；
 * - 薄桩对拖拽铺路与 BulldozeRect 只透传预置结果，不算规则（D-T-16）。
 */

interface ViewportStatsInternals {
  frameCount: number;
  totalFrameMs: number;
  lastFrameMs: number;
  // 前端为支持 windowSec 采样窗口已把帧样本改为 {timeMs, dtMs} 对象（v0.0.0.2-frontend），
  // 桩按新形状注入；被测口径不变：样本 1..20 的 p95 为 20。
  frameSamples: { timeMs: number; dtMs: number }[];
  lastTimeMs: number;
  lastDrawCalls: number;
  roadInstancedMesh: { count: number };
}

function makeStatsViewport() {
  const viewport = Object.create(CityViewport.prototype) as CityViewport;
  Object.assign(viewport as unknown as ViewportStatsInternals, {
    frameCount: 20,
    totalFrameMs: 400,
    lastFrameMs: 10,
    frameSamples: Array.from({ length: 20 }, (_, i) => ({ timeMs: 1000 + i, dtMs: i + 1 })),
    lastTimeMs: 2000,
    lastDrawCalls: 7,
    roadInstancedMesh: { count: 42 },
  });
  return viewport;
}

function commandResult(overrides: Partial<CommandResult> = {}): CommandResult {
  return {
    ok: true,
    command_id: 1,
    city_epoch: 1,
    state_seq: 1,
    accepted_tiles: [10 * 64 + 10],
    rejected_tiles: [],
    total_cost_cents: 10_000,
    error: null,
    ...overrides,
  };
}

const dragCommand: SimCommand = {
  type: "PlaceRoadPath",
  start: { x: 10, y: 10 },
  end: { x: 20, y: 19 },
  bend: "horizontal_first",
};

const bulldozeCommand: SimCommand = {
  type: "BulldozeRect",
  start: { x: 10, y: 10 },
  end: { x: 19, y: 10 },
};

describe("FpsStats 共享字段（接口确认 §3）", () => {
  it("getFpsStats 返回 p95FrameMs、drawCalls、instanceCount", () => {
    const stats = makeStatsViewport().getFpsStats();
    expect(stats.currentFps).toBe(100);
    expect(stats.avgFps).toBe(50);
    expect(stats.frameCount).toBe(20);
    expect(stats.lastFrameMs).toBe(10);
    expect(stats.p95FrameMs).toBe(20);
    expect(stats.drawCalls).toBe(7);
    expect(stats.instanceCount).toBe(42);
  });
});

describe("拆除返还的负费用通过安全整数复核（接口确认 §1）", () => {
  it("接受负 total_cost_cents，并拒绝超出安全范围的负值", () => {
    const refund = commandResult({
      accepted_tiles: [10 * 64 + 10, 10 * 64 + 11],
      total_cost_cents: -30_000,
    });
    expect(validateCommandResultSafeIntegers(refund)).toBeTruthy();
    expect(() =>
      validateCommandResultSafeIntegers({ ...refund, total_cost_cents: -(2 ** 53) }),
    ).toThrow(RangeError);
  });

  it("Bankrupt 与 TooManyTiles 错误码原样通过复核", () => {
    expect(
      validateCommandResultSafeIntegers(
        commandResult({ ok: false, error: { type: "Bankrupt" } }),
      ),
    ).toBeTruthy();
    expect(
      validateCommandResultSafeIntegers(
        commandResult({
          ok: false,
          error: { type: "TooManyTiles", count: 5776, max: 4096 },
        }),
      ),
    ).toBeTruthy();
  });
});

describe("薄桩对 0.0.0.2 指令只透传（D-T-16）", () => {
  it("拖拽 PlaceRoadPath 预置结果原样返回，默认不实现规则", async () => {
    const bridge = new MockSimBridge();
    const passthrough = await bridge.dispatch(dragCommand);
    expect(passthrough.ok).toBe(true);
    expect(passthrough.accepted_tiles).toEqual([]);
    expect(passthrough.total_cost_cents).toBe(0);

    const preset = commandResult({ total_cost_cents: 200_000 });
    bridge.controller.setNextCommandResult(preset);
    expect(await bridge.dispatch(dragCommand)).toEqual(preset);
    expect((await bridge.getFullSnapshot()).hud.treasury_cents).toBe(5_000_000);
  });

  it("BulldozeRect 预置负数返还结果原样返回", async () => {
    const bridge = new MockSimBridge();
    const preset = commandResult({
      accepted_tiles: [10 * 64 + 10],
      total_cost_cents: -3_000,
    });
    bridge.controller.setNextCommandResult(preset);
    expect(await bridge.dispatch(bulldozeCommand)).toEqual(preset);
    expect((await bridge.getFullSnapshot()).hud.treasury_cents).toBe(5_000_000);
  });
});