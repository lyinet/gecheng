import { readFile, stat, unlink, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { expect, test as base, type APIRequestContext, type Page } from "@playwright/test";
import { getIpcStats, openApp } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const DIAG_MODE_FILE = process.env.GECHENG_E2E_DIAG_MODE_FILE;
const DIAG_TARGET = process.env.GECHENG_E2E_DIAG_TARGET;
const AI_DIR = process.env.SIMCITY_AI_DIR ?? process.env.SIMCITY_SAVE_DIR;

type DiagMode = "saved" | "cancelled" | "unavailable";
type MockOutcome = "saved" | "cancelled" | "scan_aborted";

async function openMockApp(page: Page): Promise<void> {
  await openApp(page);
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  expect((await getIpcStats(page)).mode).toBe("mock");
}

async function openRealApp(page: Page): Promise<void> {
  await page.goto("index.html?backend=http");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
}

async function setMockOutcome(page: Page, outcome: MockOutcome): Promise<void> {
  await page.evaluate((nextOutcome) => {
    type DebugWindow = {
      __SIMCITY_DEBUG__?: {
        mock?: { setDiagExportOutcome: (value: MockOutcome) => void };
      };
    };
    const debug = (window as unknown as DebugWindow).__SIMCITY_DEBUG__;
    if (!debug?.mock) throw new Error("Mock 调试接口不可用");
    debug.mock.setDiagExportOutcome(nextOutcome);
  }, outcome);
}

async function clickExport(page: Page, expected: string, role: "status" | "alert"): Promise<void> {
  await page.getByTestId("settings-toggle").click();
  const drawer = page.getByTestId("settings-drawer");
  await expect(drawer).toBeVisible();
  const button = drawer.getByRole("button", { name: "导出诊断包" });
  await expect(button).toHaveText("导出诊断包");
  await button.click();
  const notice = drawer.getByText(expected, { exact: true });
  await expect(notice).toHaveAttribute("role", role);
  await expect(notice).toHaveText(expected);
  const text = (await notice.textContent()) ?? "";
  expect(text).not.toContain("/");
  expect(text).not.toContain(".zip");
  expect(text).not.toContain("诊断包扫描中止");
  expect(text).not.toContain("系统保存对话框不可用");
}

async function removeFile(filePath: string): Promise<void> {
  try {
    await unlink(filePath);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
  }
}

async function fileExists(filePath: string): Promise<boolean> {
  try {
    await stat(filePath);
    return true;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return false;
    throw error;
  }
}

async function setDiagMode(mode: DiagMode): Promise<void> {
  if (!DIAG_MODE_FILE) throw new Error("缺少 GECHENG_E2E_DIAG_MODE_FILE");
  await writeFile(DIAG_MODE_FILE, `${mode}\n`, "utf8");
}

async function readCurrentCity(request: APIRequestContext): Promise<string> {
  const response = await request.get(`${KERNEL_API}/snapshot`);
  expect(response.ok()).toBeTruthy();
  const body = (await response.json()) as { city_name?: unknown };
  expect(typeof body.city_name).toBe("string");
  return body.city_name as string;
}

function metricsPath(): string | undefined {
  return AI_DIR ? join(AI_DIR, "playtest-metrics.json") : undefined;
}

base.describe("v00140 诊断包导出 Mock", () => {
  base.beforeEach(async ({ page }) => {
    base.skip(RUN_REAL, "真内核模式跳过 Mock 用例");
    await openMockApp(page);
  });

  base("默认导出显示固定成功提示", async ({ page }) => {
    await clickExport(page, "诊断包已导出", "status");
  });

  base("取消导出显示固定取消提示", async ({ page }) => {
    await setMockOutcome(page, "cancelled");
    await clickExport(page, "已取消导出诊断包", "status");
  });

  base("扫描中止显示固定安全提示", async ({ page }) => {
    await setMockOutcome(page, "scan_aborted");
    await clickExport(page, "诊断包未通过安全检查，已停止导出", "alert");
  });
});

base.describe("v00140 诊断包导出真内核", () => {
  base.describe.configure({ mode: "serial" });

  base.beforeEach(async ({ page }) => {
    base.skip(!RUN_REAL, "Mock 模式跳过真内核用例");
    base.skip(!DIAG_MODE_FILE, "未设置 GECHENG_E2E_DIAG_MODE_FILE，跳过真内核对话框用例");
    await openRealApp(page);
  });

  base.afterEach(async () => {
    if (RUN_REAL && DIAG_MODE_FILE) await setDiagMode("saved");
  });

  base("saved 导出生成 ZIP 并隐藏城市名", async ({ page, request }) => {
    if (!DIAG_TARGET) {
      base.skip(true, "未设置 GECHENG_E2E_DIAG_TARGET，跳过文件导出用例");
      return;
    }
    await setDiagMode("saved");
    await removeFile(DIAG_TARGET);
    const cityName = await readCurrentCity(request);
    const metrics = metricsPath();
    const hadMetrics = metrics ? await fileExists(metrics) : false;

    await clickExport(page, "诊断包已导出", "status");

    const archive = await readFile(DIAG_TARGET);
    expect(archive.subarray(0, 4)).toEqual(Buffer.from([0x50, 0x4b, 0x03, 0x04]));
    expect(archive.includes(Buffer.from("manifest.json"))).toBe(true);
    expect(archive.includes(Buffer.from("saves-checksums.json"))).toBe(true);
    expect(archive.includes(Buffer.from(cityName))).toBe(false);
    if (hadMetrics) expect(archive.includes(Buffer.from("playtest-metrics.json"))).toBe(true);
  });

  base("cancelled 取消导出不生成目标文件", async ({ page }) => {
    if (!DIAG_TARGET) {
      base.skip(true, "未设置 GECHENG_E2E_DIAG_TARGET，跳过文件导出用例");
      return;
    }
    await setDiagMode("cancelled");
    await removeFile(DIAG_TARGET);
    await clickExport(page, "已取消导出诊断包", "status");
    expect(await fileExists(DIAG_TARGET)).toBe(false);
  });

  base("扫描中止不生成目标文件并恢复统计文件", async ({ page, request }) => {
    if (!DIAG_TARGET || !AI_DIR) {
      base.skip(true, "未设置 GECHENG_E2E_DIAG_TARGET 或统计目录，跳过扫描中止用例");
      return;
    }
    const metrics = metricsPath();
    if (!metrics) {
      base.skip(true, "无法确定试玩统计文件位置，跳过扫描中止用例");
      return;
    }
    await setDiagMode("saved");
    await removeFile(DIAG_TARGET);
    const cityName = await readCurrentCity(request);
    let original: Buffer | undefined;
    try {
      try {
        original = await readFile(metrics);
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
      }
      await writeFile(metrics, Buffer.from(`${cityName}\u0000`, "utf8"));
      await clickExport(page, "诊断包未通过安全检查，已停止导出", "alert");
      expect(await fileExists(DIAG_TARGET)).toBe(false);
    } finally {
      if (original !== undefined) await writeFile(metrics, original);
      else await removeFile(metrics);
      await removeFile(DIAG_TARGET);
    }
  });

  base("unavailable 显示固定失败提示", async ({ page }) => {
    await setDiagMode("unavailable");
    await clickExport(page, "诊断包导出失败", "alert");
  });

  base("HTTP 导出只接受空对象并返回固定结果", async ({ request }) => {
    if (!DIAG_TARGET) {
      base.skip(true, "未设置 GECHENG_E2E_DIAG_TARGET，跳过 HTTP 导出用例");
      return;
    }
    await setDiagMode("saved");
    await removeFile(DIAG_TARGET);
    const savedResponse = await request.post(`${KERNEL_API}/diag_export`, { data: {} });
    expect(savedResponse.status()).toBe(200);
    const savedText = await savedResponse.text();
    const savedBody = JSON.parse(savedText) as { status?: unknown; bytes?: unknown };
    expect(Object.keys(savedBody).sort()).toEqual(["bytes", "status"]);
    expect(savedBody.status).toBe("saved");
    expect(typeof savedBody.bytes).toBe("number");
    expect(savedBody.bytes).toBe((await stat(DIAG_TARGET)).size);
    expect(savedText).not.toContain(DIAG_TARGET);

    const invalidResponse = await request.post(`${KERNEL_API}/diag_export`, {
      data: { target_path: DIAG_TARGET },
    });
    expect(invalidResponse.status()).toBe(400);
    const invalidText = await invalidResponse.text();
    expect((JSON.parse(invalidText) as { code?: unknown }).code).toBe("invalid_argument");
    expect(invalidText).not.toContain(DIAG_TARGET);

    await setDiagMode("cancelled");
    await removeFile(DIAG_TARGET);
    const cancelledResponse = await request.post(`${KERNEL_API}/diag_export`, { data: {} });
    expect(cancelledResponse.status()).toBe(200);
    const cancelledText = await cancelledResponse.text();
    expect(JSON.parse(cancelledText)).toEqual({ status: "cancelled" });
    expect(cancelledText).not.toContain(DIAG_TARGET);
  });
});
