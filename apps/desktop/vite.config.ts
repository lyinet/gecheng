import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..", "..");

function loadVersionInfo(): { displayVersion: string; semver: string } {
  const raw = readFileSync(path.join(repoRoot, "VERSION"), "utf8").trim();
  const parts = raw.split(".");
  if (parts.length !== 4 || parts.some((p) => !/^\d+$/.test(p))) {
    throw new Error(`根 VERSION 文件格式不合法，应为四段版本号：${raw}`);
  }
  const nums = parts.map(Number);
  const major = nums[0] ?? 0;
  const minor = nums[1] ?? 0;
  const patch = nums[2] ?? 0;
  const build = nums[3] ?? 0;
  const semver = `${major}.${minor}.${patch * 10 + build}`;
  return { displayVersion: raw, semver };
}

const { displayVersion, semver } = loadVersionInfo();

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  define: {
    __SIMCITY_DISPLAY_VERSION__: JSON.stringify(displayVersion),
    __SIMCITY_SEMVER__: JSON.stringify(semver),
  },
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
    // 浏览器模式真内核：/api/* 转发本机 sim_http（只绑回环；pnpm dev:browser 同时拉起两者）
    proxy: {
      "/api": `http://127.0.0.1:${process.env.SIMCITY_HTTP_PORT ?? "8787"}`,
    },
  },
  build: {
    sourcemap: false,
    target: "es2022",
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes("node_modules/three")) {
            return "three";
          }
          if (id.includes("node_modules/react") || id.includes("node_modules/react-dom")) {
            return "react";
          }
          return undefined;
        },
      },
    },
  },
});
