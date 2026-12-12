import { defineConfig, devices } from "@playwright/test";

/**
 * 浏览器 E2E（tech-architecture §10.1、§10.2；接口文档 §3.6）。
 *
 * - Vite 开发服务器由 webServer 自起：pnpm --filter @gecheng/desktop dev
 * - 页面统一带 ?e2e=1，Bridge 切到 MockSimBridge
 * - macOS 不用 tauri-driver；壳层与打包由真包冒烟覆盖
 */
export default defineConfig({
  testDir: "./tests/e2e/specs",
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  retries: 0,
  workers: 1,
  timeout: 30_000,
  expect: { timeout: 5_000 },
  reporter: [["list"]],
  use: {
    baseURL: "http://127.0.0.1:1420",
    trace: "off",
    screenshot: "only-on-failure",
  },
  webServer: {
    command: "pnpm --filter @gecheng/desktop dev",
    url: "http://127.0.0.1:1420",
    reuseExistingServer: !process.env.CI,
    timeout: 90_000,
  },
  projects: [
    {
      name: "chromium",
      use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 760 } },
    },
  ],
});