import { fileURLToPath } from "node:url";
import path from "node:path";
import { defineConfig } from "vitest/config";

const rootDir = path.dirname(fileURLToPath(import.meta.url));

/**
 * 前端单测配置（tech-architecture §4.1 第 9 步）。
 * 用例统一放在 tests/unit，通过别名直接引用各 workspace 包的 TS 源码，
 * 避免为测试单独增加运行时依赖。
 */
export default defineConfig({
  resolve: {
    alias: {
      "@gecheng/shared-protocol": path.join(rootDir, "packages/shared-protocol/src/index.ts"),
      "@gecheng/renderer": path.join(rootDir, "packages/renderer/src/index.ts"),
    },
  },
  test: {
    include: ["tests/unit/**/*.test.ts"],
    environment: "node",
    reporters: ["default"],
  },
});