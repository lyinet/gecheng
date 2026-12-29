import { afterEach, describe, expect, it, vi } from "vitest";
import { MockSimBridge } from "@gecheng/shared-protocol";
import { createSimBridge } from "../../apps/desktop/src/bridge/create-bridge";
import { HttpSimBridge } from "../../apps/desktop/src/bridge/http-bridge";
import { TauriSimBridge } from "../../apps/desktop/src/bridge/tauri-bridge";

const invoke = vi.fn();

// 让桌面包自己的 core.invoke 转发到测试窗口，避免在仓库根目录重复解析 Tauri 包。
function stubTauri() {
  vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
}

const request = { question: "应该优先改善什么？", city_epoch: 7 };
const remote = { city_epoch: 7, mode: "remote_llm", answer: "先改善供水。" };
const usage = { date: "2026-12-29", used_today: 1, daily_limit: 50 };
const quota = { city_id: "test-city", tokens_used: 25, token_limit: 200_000, exhausted: false };

function stubHttp(...payloads: unknown[]) {
  const fetch = vi.fn();
  for (const body of payloads) {
    fetch.mockResolvedValueOnce({ ok: true, json: async () => body });
  }
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

afterEach(() => {
  invoke.mockReset();
  vi.unstubAllGlobals();
});

describe("0.0.13.0 顾问自由提问与配额", () => {
  it("Mock 使用请求纪元、当前城市和本地默认额度，不发网络请求", async () => {
    const fetch = stubHttp();
    const mock = new MockSimBridge({ cityId: "mock-harbor" });
    const answer = await mock.advisorFreeQuestion(request);
    expect(answer).toEqual({
      mode: "local_rules",
      fallback_reason: "not_configured",
      city_epoch: request.city_epoch,
      answer: expect.any(String),
    });
    expect(answer.answer.trim()).not.toBe("");
    expect(await mock.aiUsageToday()).toEqual({
      date: expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/),
      used_today: 0,
      daily_limit: 50,
    });
    expect(await mock.aiCityQuotaStatus()).toEqual({
      city_id: "mock-harbor",
      tokens_used: 0,
      token_limit: 200_000,
      exhausted: false,
    });
    expect(fetch).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("createSimBridge 的 Mock 包装为每次调用单独计数", async () => {
    vi.stubGlobal("window", { location: { search: "?e2e=1" } });
    vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "0.0.13.0");
    const { bridge, getIpcStats } = createSimBridge();
    const before = getIpcStats().invokeCount;
    expect(getIpcStats().mode).toBe("mock");
    await bridge.advisorFreeQuestion(request);
    expect(getIpcStats().invokeCount).toBe(before + 1);
    await bridge.aiUsageToday();
    expect(getIpcStats().invokeCount).toBe(before + 2);
    await bridge.aiCityQuotaStatus();
    expect(getIpcStats().invokeCount).toBe(before + 3);
  });

  it("HTTP 使用三个 POST 路径，自由提问直接发送请求对象", async () => {
    const fetch = stubHttp(remote, usage, quota);
    const bridge = new HttpSimBridge();
    expect(await bridge.advisorFreeQuestion(request)).toEqual(remote);
    expect(await bridge.aiUsageToday()).toEqual(usage);
    expect(await bridge.aiCityQuotaStatus()).toEqual(quota);
    expect(fetch).toHaveBeenCalledTimes(3);
    expect(fetch).toHaveBeenNthCalledWith(
      1,
      "/api/advisor_free_question",
      expect.objectContaining({ method: "POST", body: JSON.stringify(request) }),
    );
    expect(fetch).toHaveBeenNthCalledWith(
      2,
      "/api/ai_usage_today",
      expect.objectContaining({ method: "POST" }),
    );
    expect(fetch).toHaveBeenNthCalledWith(
      3,
      "/api/ai_city_quota_status",
      expect.objectContaining({ method: "POST" }),
    );
    expect(bridge.getStats().invokeCount).toBe(3);
  });

  it("Tauri 自由提问传入 { request }，额度查询不传参数", async () => {
    stubTauri();
    invoke.mockResolvedValueOnce(remote).mockResolvedValueOnce(usage).mockResolvedValueOnce(quota);
    const bridge = new TauriSimBridge();
    expect(await bridge.advisorFreeQuestion(request)).toEqual(remote);
    expect(await bridge.aiUsageToday()).toEqual(usage);
    expect(await bridge.aiCityQuotaStatus()).toEqual(quota);
    expect(invoke.mock.calls.map(([command, args]) => [command, args ?? {}])).toEqual([
      ["advisor_free_question", { request }],
      ["ai_usage_today", {}],
      ["ai_city_quota_status", {}],
    ]);
    expect(bridge.getStats().invokeCount).toBe(3);
  });

  it("允许保留请求纪元的空答案通过，交由调用方丢弃", async () => {
    const discarded = { city_epoch: request.city_epoch, mode: "local_rules", answer: "" };
    stubHttp(discarded);
    stubTauri();
    invoke.mockResolvedValueOnce(discarded);
    for (const bridge of [new HttpSimBridge(), new TauriSimBridge()]) {
      expect(await bridge.advisorFreeQuestion(request)).toEqual(discarded);
    }
  });

  it.each([
    { invalid: null },
    { invalid: { ...remote, mode: "unknown" } },
    { invalid: { ...remote, answer: 3 } },
    { invalid: { ...remote, city_epoch: "7" } },
    { invalid: { ...remote, city_epoch: -1 } },
    { invalid: { ...remote, city_epoch: 1.5 } },
    { invalid: { ...remote, city_epoch: 2 ** 32 } },
  ])("HTTP 与 Tauri 均拒绝非法响应 $invalid", async ({ invalid }) => {
    stubHttp(invalid);
    stubTauri();
    invoke.mockResolvedValueOnce(invalid);
    for (const bridge of [new HttpSimBridge(), new TauriSimBridge()]) {
      await expect(bridge.advisorFreeQuestion(request)).rejects.toThrow("响应格式不合法");
    }
  });
});
