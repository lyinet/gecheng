import { createRequire } from "node:module";
import { expect, it, vi } from "vitest";
import { App } from "../../apps/desktop/src/App";

// 复用桌面包的 React，服务端静态渲染不挂载视口或触发 IPC。
const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

it("保留建造工具和速度按钮的测试 ID 以及字符串激活标记", () => {
  vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
  try {
    const markup: string = renderToStaticMarkup(createElement(App));
    const buttons = markup.match(/<button\b[^>]*>/g) ?? [];
    for (const id of [
      "tool-road", "tool-zone-residential", "tool-zone-commercial", "tool-zone-industrial",
      "tool-bulldoze", "tool-power-coal", "tool-power-line", "tool-inspect",
      "tool-water-tower", "tool-park-small", "tool-ai-compute-center", "tool-ai-auto-factory",
      "speed-paused", "speed-x1", "speed-x2", "speed-x4",
    ]) {
      const matching = buttons.filter((button) => button.includes(`data-testid="${id}"`));
      expect(matching, id).toHaveLength(1);
      const active = id === "tool-road" || id === "speed-paused";
      expect(matching[0], id).toContain(`data-active="${active}"`);
      expect(matching[0]!.includes("disabled"), id).toBe(id.startsWith("tool-ai-"));
    }
  } finally {
    vi.unstubAllGlobals();
  }
});
