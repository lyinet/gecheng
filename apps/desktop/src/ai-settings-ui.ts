import { AI_PRESETS } from "../../../packages/shared-protocol/src/ai-presets";
import type { DiagExportResult, SimBridge } from "../../../packages/shared-protocol/src/bridge";
import type {
  AiConfigView,
  AiConnectionTestResult,
  AiFallbackReason,
  AiProviderConfig,
  AiUsageToday,
} from "../../../packages/shared-protocol/src/generated";

export type AiSettingsBridge = Pick<
  SimBridge,
  "aiGetConfig" | "aiSetConfig" | "aiClearKey" | "aiTestConnection" | "aiUsageToday"
>;

export type SettingsDrawerBridge = AiSettingsBridge & Pick<SimBridge, "diagExport">;

function isScanAbort(error: unknown): boolean {
  const fields = typeof error === "object" && error !== null ? error : null;
  const code = fields && "code" in fields ? fields.code : undefined;
  const message = fields && "message" in fields ? fields.message : error;
  if (typeof code === "string" && /^(?:diag_(?:export_)?)?scan_aborted$/i.test(code)) return true;
  return typeof message === "string" && (
    message === "城市名" || message === "已配置密钥" || message.includes("扫描中止")
  );
}

export function diagExportNotice(
  outcome: DiagExportResult | { status: "failed"; error: unknown },
): { role: "status" | "alert"; text: string } {
  if (outcome.status === "saved") return { role: "status", text: "诊断包已导出" };
  if (outcome.status === "cancelled") return { role: "status", text: "已取消导出诊断包" };
  return {
    role: "alert",
    text: isScanAbort(outcome.error) ? "诊断包未通过安全检查，已停止导出" : "诊断包导出失败",
  };
}

export interface AiSettingsView {
  config: AiProviderConfig | null;
  keyConfigured: boolean;
  usage: AiUsageToday | null;
  phase: "loading" | "ready" | "saving" | "testing" | "clearing" | "error";
  notice: string;
  error: string;
}

export const EMPTY_AI_SETTINGS_VIEW: AiSettingsView = {
  config: null,
  keyConfigured: false,
  usage: null,
  phase: "loading",
  notice: "",
  error: "",
};

const testFailures: Record<AiFallbackReason, string> = {
  not_configured: "未配置",
  auth_failed: "鉴权失败",
  daily_quota_exhausted: "今日额度用完",
  city_quota_exhausted: "本城额度用完",
  connection_failed: "连接失败",
  timeout: "超时",
  format_error: "格式错误",
};

export function connectionMessage(result: AiConnectionTestResult): string {
  if (result.ok && result.latency_ms !== undefined) return `连接成功 · 延迟 ${result.latency_ms} ms`;
  return result.reason ? testFailures[result.reason] : "连接失败";
}

export function applyAiPreset(config: AiProviderConfig, preset: AiProviderConfig["preset"]): AiProviderConfig {
  const previous = AI_PRESETS[config.preset];
  const next = AI_PRESETS[preset];
  const { base_url, model } = config;
  return {
    ...config,
    preset,
    base_url: !base_url.trim() || base_url === previous.base_url ? next.base_url : base_url,
    model: !model.trim() || model === previous.model ? next.model : model,
  };
}

function sameConfig(a: AiProviderConfig, b: AiProviderConfig): boolean {
  return a.preset === b.preset && a.base_url === b.base_url && a.model === b.model &&
    a.enabled === b.enabled && a.daily_limit === b.daily_limit;
}

function saveFailure(error: unknown): string {
  const message = error instanceof Error ? error.message : typeof error === "string" ? error : "";
  // 不展示可能含请求原文的桥接异常。
  const reasons = [
    "API Key 不能为空或全为空白",
    "每日限额应在 0–200 之间",
    "本机 AI 密钥文件无效",
    "本机 AI 密钥文件读写失败",
    "无法取得本机 AI 密钥文件写锁",
  ];
  return reasons.find((reason) => message.includes(reason)) ?? "保存失败";
}

export function createAiSettingsController(
  bridge: AiSettingsBridge,
  publish: (view: AiSettingsView) => void,
  keyInput: { read(): string; clear(): void },
) {
  let view = EMPTY_AI_SETTINGS_VIEW;
  let saved: AiProviderConfig | null = null;
  let generation = 0;

  function update(patch: Partial<AiSettingsView>) {
    view = { ...view, ...patch };
    publish(view);
  }

  function invalidate() {
    generation += 1;
    keyInput.clear();
  }

  async function refresh() {
    invalidate();
    const id = generation;
    saved = null;
    update(EMPTY_AI_SETTINGS_VIEW);
    const [config, usage] = await Promise.allSettled([bridge.aiGetConfig(), bridge.aiUsageToday()]);
    if (id !== generation) return;
    if (config.status === "rejected") {
      update({ phase: "error", error: "读取 AI 配置失败" });
      return;
    }
    saved = config.value.config;
    update({
      config: saved,
      keyConfigured: config.value.key_configured,
      usage: usage.status === "fulfilled" ? usage.value : null,
      phase: "ready",
    });
  }

  function edit(patch: Partial<AiProviderConfig>) {
    if (view.phase !== "ready" || !view.config) return;
    update({ config: { ...view.config, ...patch }, notice: "", error: "" });
  }

  // 密码只在提交时读取。保存完成后立即释放输入，不等连接测试或用量查询。
  function writeConfig(config: AiProviderConfig): Promise<AiConfigView> {
    const key = keyInput.read();
    if (!key) return bridge.aiSetConfig({ config });
    // 提交新 Key 时自动启用，之后留空保存仍可单独关闭。空白 Key 交给后端拒绝。
    return bridge.aiSetConfig({
      config: key.trim() ? { ...config, enabled: true } : config,
      api_key: key,
    });
  }

  async function submit(test: boolean) {
    const { config } = view;
    if (view.phase !== "ready" || !config || !saved) return;
    if (!Number.isInteger(config.daily_limit) || config.daily_limit < 0 || config.daily_limit > 200) {
      update({ error: "每日上限须为 0–200 的整数", notice: "" });
      return;
    }
    const id = generation;
    if (!test || !sameConfig(saved, config) || keyInput.read() !== "") {
      update({ phase: "saving", notice: "", error: "" });
      let result: AiConfigView;
      try {
        result = await writeConfig(config);
      } catch (error) {
        if (id === generation) update({ phase: "ready", error: saveFailure(error) });
        return;
      }
      if (id !== generation) return;
      keyInput.clear();
      saved = result.config;
      update({ config: saved, keyConfigured: result.key_configured, notice: "已保存" });
    }
    if (test) {
      update({ phase: "testing", notice: "", error: "" });
      try {
        const result = await bridge.aiTestConnection();
        if (id !== generation) return;
        update({ notice: connectionMessage(result) });
      } catch {
        if (id !== generation) return;
        update({ error: "连接失败" });
      }
    }
    const usage = await bridge.aiUsageToday().catch(() => null);
    if (id === generation) update({ usage, phase: "ready" });
  }

  async function clearKey() {
    if (view.phase !== "ready") return;
    const id = generation;
    update({ phase: "clearing", notice: "", error: "" });
    try {
      const result = await bridge.aiClearKey();
      if (id !== generation) return;
      keyInput.clear();
      saved = result.config;
      // 清除密钥时保留尚未提交的表单编辑。
      update({ keyConfigured: result.key_configured, phase: "ready", notice: "已清除 Key" });
    } catch {
      if (id === generation) update({ phase: "ready", error: "清除 Key 失败" });
    }
  }

  return { refresh, invalidate, edit, save: () => submit(false), testConnection: () => submit(true), clearKey };
}
