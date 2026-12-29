import { afterEach, describe, expect, it, vi } from "vitest";
import { MockSimBridge } from "@gecheng/shared-protocol";
import { diagExportNotice } from "../../apps/desktop/src/ai-settings-ui";
import { HttpSimBridge } from "../../apps/desktop/src/bridge/http-bridge";
import { TauriSimBridge } from "../../apps/desktop/src/bridge/tauri-bridge";

const path = "/tmp/gecheng-diagnostics.zip";
const saved = { status: "saved", bytes: 1024 } as const;
const cancelled = { status: "cancelled" } as const;
const scanAlert = { role: "alert", text: "诊断包未通过安全检查，已停止导出" };
const failureAlert = { role: "alert", text: "诊断包导出失败" };

function failureNotice(error: unknown) {
  return diagExportNotice({ status: "failed", error });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("diagExportNotice", () => {
  it("成功与取消使用固定状态文案", () => {
    expect(diagExportNotice(saved)).toEqual({ role: "status", text: "诊断包已导出" });
    expect(diagExportNotice(cancelled)).toEqual({ role: "status", text: "已取消导出诊断包" });
  });

  it("按类别、错误码或扫描中止文案显示安全检查提示", () => {
    for (const error of [
      "城市名",
      new Error("已配置密钥"),
      { code: "diag_scan_aborted", message: path },
      new Error(`诊断包扫描中止（sample-setting-value） ${path}`),
    ]) {
      const notice = diagExportNotice({ status: "failed", error });
      expect(notice).toEqual(scanAlert);
      expect(notice.text).not.toContain(path);
      expect(notice.text).not.toContain("sample-setting-value");
    }
  });

  it("其他错误不回显路径和后端原文", () => {
    for (const error of [new Error(`${path} sample-setting-value`), null, { message: path }]) {
      const notice = diagExportNotice({ status: "failed", error });
      expect(notice).toEqual({ role: "alert", text: "诊断包导出失败" });
      expect(notice.text).not.toContain(path);
      expect(notice.text).not.toContain("sample-setting-value");
    }
  });
});

describe("MockSimBridge.diagExport", () => {
  it("默认成功，可切换取消和扫描中止", async () => {
    const bridge = new MockSimBridge();
    await expect(bridge.diagExport()).resolves.toEqual(saved);
    bridge.setDiagExportOutcome("cancelled");
    await expect(bridge.diagExport()).resolves.toEqual(cancelled);
    bridge.setDiagExportOutcome("scan_aborted");
    await expect(bridge.diagExport()).rejects.toMatchObject({ code: "diag_scan_aborted" });
    bridge.setDiagExportOutcome("saved");
    await expect(bridge.diagExport()).resolves.toEqual(saved);
  });

  it("Mock 扫描中止显示安全检查提示", async () => {
    const bridge = new MockSimBridge();
    bridge.setDiagExportOutcome("scan_aborted");
    const notice = await bridge.diagExport().then(diagExportNotice, failureNotice);
    expect(notice).toEqual(scanAlert);
  });
});

describe("HttpSimBridge.diagExport", () => {
  it("向本机服务提交空对象，解析成功与取消", async () => {
    const fetch = vi.fn()
      .mockResolvedValueOnce({ ok: true, json: async () => saved })
      .mockResolvedValueOnce({ ok: true, json: async () => cancelled });
    vi.stubGlobal("fetch", fetch);
    const bridge = new HttpSimBridge();
    await expect(bridge.diagExport()).resolves.toEqual(saved);
    await expect(bridge.diagExport()).resolves.toEqual(cancelled);
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(fetch).toHaveBeenCalledWith(
      "/api/diag_export",
      expect.objectContaining({ method: "POST", body: "{}" }),
    );
  });

  it("HTTP 500 对话框不可用显示导出失败", async () => {
    const fetch = vi.fn().mockResolvedValueOnce({
      ok: false,
      status: 500,
      json: async () => ({ code: "diag_dialog_unavailable", message: "系统保存对话框不可用" }),
    });
    vi.stubGlobal("fetch", fetch);
    const request = new HttpSimBridge().diagExport();
    await expect(request).rejects.toMatchObject({ code: "diag_dialog_unavailable" });
    const notice = await request.then(diagExportNotice, failureNotice);
    expect(notice).toEqual(failureAlert);
  });

  it("保留扫描中止错误码并拒绝无效响应", async () => {
    const fetch = vi.fn().mockResolvedValueOnce({
      ok: false,
      status: 422,
      json: async () => ({ code: "diag_scan_aborted", message: "sample-setting-value" }),
    });
    vi.stubGlobal("fetch", fetch);
    const bridge = new HttpSimBridge();
    await expect(bridge.diagExport()).rejects.toMatchObject({ code: "diag_scan_aborted" });
    for (const body of [null, {}, { status: "saved" }, { ...saved, bytes: -1 }, { ...saved, bytes: 1.5 }]) {
      fetch.mockResolvedValueOnce({ ok: true, json: async () => body });
      await expect(bridge.diagExport()).rejects.toThrow("诊断包导出响应无效");
    }
  });
});

describe("TauriSimBridge.diagExport", () => {
  it("取消时只调用保存位置命令", async () => {
    const invoke = vi.fn().mockResolvedValueOnce(cancelled);
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    await expect(new TauriSimBridge().diagExport()).resolves.toEqual(cancelled);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke.mock.calls[0]?.[0]).toBe("diag_choose_export_path");
  });

  it("只把选中的路径交给导出命令，返回字节数", async () => {
    const invoke = vi.fn()
      .mockResolvedValueOnce({ status: "chosen", path })
      .mockResolvedValueOnce(saved.bytes);
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    await expect(new TauriSimBridge().diagExport()).resolves.toEqual(saved);
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke.mock.calls[0]?.[0]).toBe("diag_choose_export_path");
    expect(invoke.mock.calls[1]?.slice(0, 2)).toEqual(["diag_export", { targetPath: path }]);
  });

  it("对话框失败或路径无效时不调用导出命令", async () => {
    const invoke = vi.fn()
      .mockRejectedValueOnce({ message: "sample-setting-value" })
      .mockResolvedValueOnce({ status: "chosen", path: "" });
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    const bridge = new TauriSimBridge();
    await expect(bridge.diagExport()).rejects.toThrow();
    await expect(bridge.diagExport()).rejects.toThrow();
    expect(invoke.mock.calls.map(([command]) => command)).toEqual([
      "diag_choose_export_path",
      "diag_choose_export_path",
    ]);
  });

  it("Tauri 导出命令普通错误显示导出失败", async () => {
    const invoke = vi.fn()
      .mockResolvedValueOnce({ status: "chosen", path })
      .mockRejectedValueOnce({ code: "internal_error", message: "无法写入诊断包" });
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    const notice = await new TauriSimBridge().diagExport().then(diagExportNotice, failureNotice);
    expect(invoke.mock.calls[1]?.[0]).toBe("diag_export");
    expect(notice).toEqual(failureAlert);
  });

  it("将壳层扫描中止转换为固定告警", async () => {
    const invoke = vi.fn()
      .mockResolvedValueOnce({ status: "chosen", path })
      .mockRejectedValueOnce({ code: "internal_error", message: "诊断包扫描中止" });
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    const notice = await new TauriSimBridge().diagExport().then(diagExportNotice, failureNotice);
    expect(notice).toEqual(scanAlert);
  });
});
