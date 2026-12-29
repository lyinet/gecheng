import { useEffect, useMemo, useRef, useState } from "react";
import { AI_PRESETS, isAiPreset } from "../../../packages/shared-protocol/src/ai-presets";
import {
  applyAiPreset,
  createAiSettingsController,
  diagExportNotice,
  EMPTY_AI_SETTINGS_VIEW,
  type SettingsDrawerBridge,
} from "./ai-settings-ui";

function DiagExportButton({ bridge }: { bridge: Pick<SettingsDrawerBridge, "diagExport"> }) {
  const [result, setResult] = useState<ReturnType<typeof diagExportNotice> | "pending" | null>(null);
  const inFlight = useRef(false);

  useEffect(() => () => {
    inFlight.current = false;
  }, []);

  async function exportDiagnostics() {
    if (inFlight.current) return;
    inFlight.current = true;
    setResult("pending");
    try {
      const outcome = await bridge.diagExport();
      if (inFlight.current) setResult(diagExportNotice(outcome));
    } catch (error) {
      if (inFlight.current) setResult(diagExportNotice({ status: "failed", error }));
    } finally {
      inFlight.current = false;
    }
  }

  return (
    <div>
      <button type="button" className="hud-action-button" data-testid="diag-export"
        disabled={result === "pending"} onClick={() => void exportDiagnostics()}>
        {result === "pending" ? "导出中…" : "导出诊断包"}
      </button>
      {result && result !== "pending" && <p role={result.role}>{result.text}</p>}
    </div>
  );
}

export function AiSettingsDrawer({ bridge, onClose }: { bridge: SettingsDrawerBridge; onClose: () => void }) {
  const [view, setView] = useState(EMPTY_AI_SETTINGS_VIEW);
  const password = useRef<HTMLInputElement>(null);
  const controller = useMemo(() => createAiSettingsController(bridge, setView, {
    read: () => password.current?.value ?? "",
    clear: () => {
      if (password.current) password.current.value = "";
    },
  }), [bridge]);

  useEffect(() => {
    void controller.refresh();
    return controller.invalidate;
  }, [controller]);

  const { config, keyConfigured, usage, phase, notice, error } = view;
  const busy = phase !== "ready" && phase !== "error";
  return (
    <aside className="advisor-drawer" id="settings-drawer" data-testid="settings-drawer" aria-label="AI 模型">
      <div className="advisor-drawer-header">
        <h2>AI 模型</h2>
        <button type="button" className="hud-action-button" data-testid="settings-close"
          aria-label="关闭设置抽屉" onClick={onClose}>
          关闭
        </button>
      </div>
      <div className="advisor-drawer-body ai-settings-body">
        {phase === "loading" && <p role="status">正在读取 AI 配置…</p>}
        {phase === "error" && (
          <button type="button" className="hud-action-button" onClick={() => void controller.refresh()}>
            重新读取
          </button>
        )}
        {config && (
          <fieldset className="ai-settings-fields" disabled={busy} aria-busy={busy}>
            <label className="ai-settings-switch">
              <input type="checkbox" role="switch" checked={config.enabled}
                onChange={(event) => controller.edit({ enabled: event.currentTarget.checked })} />
              启用大模型
            </label>
            <label>
              厂商
              <select value={config.preset} onChange={(event) => {
                const preset = event.currentTarget.value;
                if (isAiPreset(preset)) controller.edit(applyAiPreset(config, preset));
              }}>
                {Object.entries(AI_PRESETS).map(([preset, info]) => (
                  <option key={preset} value={preset}>{info.label}</option>
                ))}
              </select>
            </label>
            <label>
              端点（base_url）
              <input type="text" value={config.base_url} spellCheck={false}
                onChange={(event) => controller.edit({ base_url: event.currentTarget.value })} />
            </label>
            <label>
              模型名
              <input type="text" value={config.model} spellCheck={false}
                onChange={(event) => controller.edit({ model: event.currentTarget.value })} />
            </label>
            <label>
              每日上限（0–200）
              <input type="number" min={0} max={200} step={1} required
                value={Number.isNaN(config.daily_limit) ? "" : config.daily_limit}
                onChange={(event) => controller.edit({ daily_limit: event.currentTarget.valueAsNumber })} />
            </label>
            <span data-testid="ai-usage-today">
              {usage ? `今日已用 ${usage.used_today} / ${usage.daily_limit} 次` : "今日用量读取失败"}
            </span>
            <div>
              <label htmlFor="ai-settings-key">API Key</label>{" "}
              <span className="advisor-badge" data-testid="ai-key-status">
                {keyConfigured ? "已配置" : "未配置"}
              </span>
            </div>
            <input id="ai-settings-key" ref={password} type="password" autoComplete="off"
              aria-describedby="ai-key-warning" placeholder={keyConfigured ? "留空则保留已保存的 Key" : "请输入 API Key"}
              onInput={() => controller.edit({})} />
            <small id="ai-key-warning">Key 以明文保存在本机，公用电脑请勿填写</small>
            <div className="ai-settings-actions">
              <button type="button" className="hud-action-button" data-testid="ai-save-config"
                onClick={() => void controller.save()}>
                {phase === "saving" ? "保存中…" : "保存"}
              </button>
              <button type="button" className="hud-action-button" data-testid="ai-test-connection"
                onClick={() => void controller.testConnection()}>
                {phase === "testing" ? "测试中…" : "测试连接"}
              </button>
              <button type="button" className="hud-action-button" data-testid="ai-clear-key"
                onClick={() => void controller.clearKey()}>
                {phase === "clearing" ? "清除中…" : "清除 Key"}
              </button>
            </div>
          </fieldset>
        )}
        {notice && <p role="status">{notice}</p>}
        {error && <p role="alert">{error}</p>}
        <DiagExportButton bridge={bridge} />
      </div>
    </aside>
  );
}
