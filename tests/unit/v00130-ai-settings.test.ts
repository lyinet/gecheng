import { afterEach, describe, expect, it, vi } from "vitest";
import { MockSimBridge, type AiFallbackReason } from "@gecheng/shared-protocol";
import {
  applyAiPreset,
  createAiSettingsController,
  EMPTY_AI_SETTINGS_VIEW,
  type AiSettingsBridge,
} from "../../apps/desktop/src/ai-settings-ui";
import { validateAiConfigView, validateAiConnectionTest } from "../../apps/desktop/src/bridge/ai-validation";
import { createSimBridge } from "../../apps/desktop/src/bridge/create-bridge";
import { HttpSimBridge } from "../../apps/desktop/src/bridge/http-bridge";
import { TauriSimBridge } from "../../apps/desktop/src/bridge/tauri-bridge";

const config = {
  enabled: true,
  preset: "deepseek" as const,
  base_url: "https://example.invalid/v1",
  model: "demo-model",
  daily_limit: 50,
};

const update = { config, api_key: "demo-token-value" };
const configured = { config, key_configured: true };
const cleared = { config, key_configured: false };
const success = { ok: true, latency_ms: 12 };
const notConfigured = { ok: false, reason: "not_configured" };
const invoke = vi.fn();

function stubTauri(...payloads: unknown[]) {
  vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
  for (const body of payloads) invoke.mockResolvedValueOnce(body);
}

function stubHttp(...payloads: unknown[]) {
  const fetch = vi.fn();
  for (const body of payloads) fetch.mockResolvedValueOnce({ ok: true, json: async () => body });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

afterEach(() => {
  invoke.mockReset();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function settings() {
  const bridge = new MockSimBridge({ cityId: "mock-settings" });
  const input = { value: "" };
  let view = EMPTY_AI_SETTINGS_VIEW;
  const controller = createAiSettingsController(bridge, (next) => { view = next; }, {
    read: () => input.value,
    clear: () => { input.value = ""; },
  });
  await controller.refresh();
  return { bridge, controller, input, view: () => view };
}

describe("AI 模型设置", () => {
  it("拒绝含密钥字段的配置和连接测试响应", () => {
    const field = { api_key: "sample-setting-value" };
    expect(() => validateAiConfigView({ ...configured, ...field })).toThrow();
    expect(() => validateAiConfigView({ ...configured, config: { ...config, ...field } })).toThrow();
    expect(() => validateAiConnectionTest({ ok: true, latency_ms: 12, ...field })).toThrow();
  });

  it("先保存再测试，测试前清空输入，后续留空保存省略密钥字段", async () => {
    const { bridge, controller, input, view } = await settings();
    expect(view().config?.enabled).toBe(false);
    const save = vi.spyOn(bridge, "aiSetConfig");
    const probe = bridge.aiTestConnection.bind(bridge);
    let emptyAtProbe = false;
    vi.spyOn(bridge, "aiTestConnection").mockImplementationOnce(() => {
      emptyAtProbe = input.value === "";
      return probe();
    });
    input.value = update.api_key;
    await controller.testConnection();
    expect(emptyAtProbe).toBe(true);
    expect(save).toHaveBeenCalledWith({ config: expect.objectContaining({ enabled: true }), api_key: update.api_key });
    expect(view().config?.enabled).toBe(true);
    expect(view().keyConfigured).toBe(true);
    expect(view().notice).toBe("连接成功 · 延迟 12 ms");
    expect(view().usage?.used_today).toBe(1);
    await controller.testConnection();
    expect(save).toHaveBeenCalledTimes(1);
    controller.edit({ enabled: false });
    await controller.save();
    expect(save).toHaveBeenLastCalledWith({ config: expect.objectContaining({ enabled: false }) });
    expect(save.mock.calls[1]?.[0]).not.toHaveProperty("api_key");
    expect(view().keyConfigured).toBe(true);
    expect(view().config?.enabled).toBe(false);
  });

  it("保存新 Key 时自动启用，清除时重置输入和已配置标记", async () => {
    const { controller, input, view } = await settings();
    input.value = update.api_key;
    await controller.save();
    expect(input.value).toBe("");
    expect(view().keyConfigured).toBe(true);
    expect(view().config?.enabled).toBe(true);
    expect(JSON.stringify(view())).not.toContain(update.api_key);
    input.value = "sample-setting-value";
    await controller.clearKey();
    expect(view().keyConfigured).toBe(false);
    expect(input.value).toBe("");
    expect(view().config?.enabled).toBe(true);
  });

  it("只修改配置也先保存再测试，并刷新每日上限", async () => {
    const { bridge, controller, view } = await settings();
    controller.edit({ daily_limit: 27 });
    await controller.testConnection();
    expect((await bridge.aiGetConfig()).config.daily_limit).toBe(27);
    expect(view().usage?.daily_limit).toBe(27);
    expect(view().notice).toBe("未配置");
  });

  const failures: Array<[AiFallbackReason, string]> = [
    ["not_configured", "未配置"],
    ["auth_failed", "鉴权失败"],
    ["daily_quota_exhausted", "今日额度用完"],
    ["city_quota_exhausted", "本城额度用完"],
    ["connection_failed", "连接失败"],
    ["timeout", "超时"],
    ["format_error", "格式错误"],
  ];

  it.each(failures)("测试连接将 %s 显示为「%s」", async (reason, message) => {
    const { bridge, controller, view } = await settings();
    vi.spyOn(bridge, "aiTestConnection").mockResolvedValueOnce({ ok: false, reason });
    await controller.testConnection();
    expect(view().notice).toBe(message);
  });

  it("测试抛错时显示连接失败并刷新用量", async () => {
    const { bridge, controller, view } = await settings();
    const usage = vi.spyOn(bridge, "aiUsageToday");
    vi.spyOn(bridge, "aiTestConnection").mockRejectedValueOnce(new Error("请求中断"));
    await controller.testConnection();
    expect(view().error).toBe("连接失败");
    expect(usage).toHaveBeenCalledTimes(1);
  });

  it.each([-1, 201, 1.5, NaN])("每日上限 %s 非法时阻止保存和测试", async (daily_limit) => {
    const { bridge, controller, view } = await settings();
    const save = vi.spyOn(bridge, "aiSetConfig");
    const test = vi.spyOn(bridge, "aiTestConnection");
    controller.edit({ daily_limit });
    await controller.save();
    await controller.testConnection();
    expect(save).not.toHaveBeenCalled();
    expect(test).not.toHaveBeenCalled();
    expect(view().error).toBe("每日上限须为 0–200 的整数");
  });

  it.each([0, 200])("允许保存每日上限边界值 %s", async (daily_limit) => {
    const { controller, view } = await settings();
    controller.edit({ daily_limit });
    await controller.save();
    expect(view().usage?.daily_limit).toBe(daily_limit);
    expect(view().notice).toBe("已保存");
  });

  it("空白 Key 被拒绝，未配置时不会误启用模型", async () => {
    const { controller, input, view } = await settings();
    input.value = "   ";
    await controller.save();
    expect(view().error).toBe("API Key 不能为空或全为空白");
    expect(view().keyConfigured).toBe(false);
    expect(view().config?.enabled).toBe(false);
  });

  it.each(["API Key 不能为空或全为空白", "每日限额应在 0–200 之间"])(
    "保存失败显示后端原因「%s」且不继续测试",
    async (message) => {
      const { bridge, controller, input, view } = await settings();
      const test = vi.spyOn(bridge, "aiTestConnection");
      vi.spyOn(bridge, "aiSetConfig").mockRejectedValueOnce(new Error(message));
      input.value = "test-credential";
      await controller.testConnection();
      expect(view().error).toBe(message);
      expect(view().phase).toBe("ready");
      expect(test).not.toHaveBeenCalled();
    },
  );

  it("切换厂商逐项替换空值和默认值，保留自定义端点及模型", () => {
    const deepseek = { ...config, base_url: "https://api.deepseek.com/v1", model: "deepseek-chat" };
    const qwen = applyAiPreset(deepseek, "qwen");
    expect(qwen).toEqual({
      ...deepseek,
      preset: "qwen",
      base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
      model: "qwen-plus",
    });
    expect(applyAiPreset({ ...deepseek, base_url: config.base_url }, "qwen"))
      .toEqual({ ...qwen, base_url: config.base_url });
    expect(applyAiPreset({ ...deepseek, model: config.model }, "qwen"))
      .toEqual({ ...qwen, model: config.model });
    expect(applyAiPreset(config, "custom")).toEqual({ ...config, preset: "custom" });
    const doubao = applyAiPreset(qwen, "doubao");
    expect(doubao).toMatchObject({ base_url: "", model: "" });
    expect(applyAiPreset(doubao, "gemini")).toMatchObject({
      base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
      model: "gemini-2.5-flash",
    });
  });
});

async function checkSettingsCalls(bridge: AiSettingsBridge) {
  expect(await bridge.aiGetConfig()).toEqual(cleared);
  expect(await bridge.aiSetConfig(update)).toEqual(configured);
  expect(await bridge.aiTestConnection()).toEqual(success);
  expect(await bridge.aiClearKey()).toEqual(cleared);
}

describe("AI 配置桥接", () => {
  it("Mock 只返回配置状态，保留或清除 Key，离线测试成功才增加用量", async () => {
    const fetch = stubHttp();
    const bridge = new MockSimBridge({ cityId: "mock-settings" });
    expect(await bridge.aiTestConnection()).toEqual(notConfigured);
    const disabled = { ...config, enabled: false, daily_limit: 19 };
    const saved = await bridge.aiSetConfig({ config: disabled, api_key: update.api_key });
    expect(saved).toStrictEqual({ config: disabled, key_configured: true });
    expect(await bridge.aiGetConfig()).toStrictEqual(saved);
    expect(JSON.stringify(saved)).not.toContain(update.api_key);
    expect(await bridge.aiTestConnection()).toEqual(notConfigured);
    expect(await bridge.aiUsageToday()).toMatchObject({ daily_limit: 19, used_today: 0 });
    expect(await bridge.aiSetConfig({ config })).toStrictEqual(configured);
    expect(await bridge.aiTestConnection()).toEqual(success);
    expect(await bridge.aiUsageToday()).toMatchObject({ daily_limit: 50, used_today: 1 });
    expect(await bridge.aiClearKey()).toStrictEqual(cleared);
    expect(await bridge.aiGetConfig()).toStrictEqual(cleared);
    expect(await bridge.aiTestConnection()).toEqual(notConfigured);
    expect((await bridge.aiUsageToday()).used_today).toBe(1);
    expect(fetch).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("createSimBridge 的 Mock 包装为四个方法各计一次调用", async () => {
    vi.stubGlobal("window", { location: { search: "?e2e=1" } });
    vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "0.0.13.0");
    const { bridge, getIpcStats } = createSimBridge();
    expect(getIpcStats().mode).toBe("mock");
    const before = getIpcStats().invokeCount;
    await bridge.aiGetConfig();
    expect(getIpcStats().invokeCount).toBe(before + 1);
    expect(await bridge.aiSetConfig(update)).toEqual(configured);
    expect(getIpcStats().invokeCount).toBe(before + 2);
    expect(await bridge.aiTestConnection()).toEqual(success);
    expect(getIpcStats().invokeCount).toBe(before + 3);
    expect(await bridge.aiClearKey()).toEqual(cleared);
    expect(getIpcStats().invokeCount).toBe(before + 4);
  });

  it("HTTP 四个配置接口使用 POST，保存直接发送请求对象", async () => {
    const fetch = stubHttp(cleared, configured, success, cleared);
    const bridge = new HttpSimBridge();
    await checkSettingsCalls(bridge);
    expect(fetch.mock.calls.map(([path, init]) => [path, init.method, JSON.parse(init.body)])).toEqual([
      ["/api/ai_get_config", "POST", {}],
      ["/api/ai_set_config", "POST", update],
      ["/api/ai_test_connection", "POST", {}],
      ["/api/ai_clear_key", "POST", {}],
    ]);
    expect(bridge.getStats().invokeCount).toBe(4);
  });

  it("Tauri 四个配置命令仅保存时传入 { request }", async () => {
    stubTauri(cleared, configured, success, cleared);
    const bridge = new TauriSimBridge();
    await checkSettingsCalls(bridge);
    expect(invoke.mock.calls.map(([command, args]) => [command, args ?? {}])).toEqual([
      ["ai_get_config", {}],
      ["ai_set_config", { request: update }],
      ["ai_test_connection", {}],
      ["ai_clear_key", {}],
    ]);
    expect(bridge.getStats().invokeCount).toBe(4);
  });

  it("HTTP 与 Tauri 拒绝四个接口返回的密钥字段", async () => {
    const field = { api_key: "sample-setting-value" };
    const payloads = [
      { ...configured, ...field },
      { ...configured, config: { ...config, ...field } },
      { ...success, ...field },
      { ...cleared, ...field },
    ];
    stubHttp(...payloads);
    stubTauri(...payloads);
    for (const bridge of [new HttpSimBridge(), new TauriSimBridge()]) {
      await expect(bridge.aiGetConfig()).rejects.toThrow("AI 配置响应格式不合法");
      await expect(bridge.aiSetConfig(update)).rejects.toThrow("AI 配置响应格式不合法");
      await expect(bridge.aiTestConnection()).rejects.toThrow("AI 连接测试响应格式不合法");
      await expect(bridge.aiClearKey()).rejects.toThrow("AI 配置响应格式不合法");
    }
  });

  it("拒绝异常配置和自相矛盾的测试结果", () => {
    for (const invalid of [{ daily_limit: 201 }, { preset: "unknown" }, { enabled: 1 }]) {
      expect(() => validateAiConfigView({ ...configured, config: { ...config, ...invalid } })).toThrow();
    }
    for (const invalid of [
      { ok: true },
      { ok: true, latency_ms: -1 },
      { ok: false, reason: "unknown" },
      { ...success, reason: "timeout" },
    ]) {
      expect(() => validateAiConnectionTest(invalid)).toThrow();
    }
  });
});
