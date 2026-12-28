import { createRequire } from "node:module";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { TileSnapshot } from "@gecheng/shared-protocol";
import { App } from "../../apps/desktop/src/App";
import {
  createStarterChecklistState,
  readStarterCollapsed,
  readStarterSkipped,
  updateStarterChecklist,
  writeStarterCollapsed,
  writeStarterSkipped,
  type StarterChecklistProgress,
  type StarterSettingsStorage,
} from "../../apps/desktop/src/starter-checklist";
import {
  StarterChecklistPanel,
  shouldShowStarterChecklist,
} from "../../apps/desktop/src/starter-checklist-panel";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

afterEach(() => vi.unstubAllGlobals());

const partial = { ...createStarterChecklistState().progress, road: true, population: true };
const complete = { road: true, utilities: true, zones: true, population: true, profit: true };

function render(progress: StarterChecklistProgress, collapsed = false): string {
  return renderToStaticMarkup(createElement(StarterChecklistPanel, {
    progress, collapsed, population: 125, milestoneMask: 1, onToggleCollapsed: vi.fn(), onSkip: vi.fn(),
  }));
}

describe("起步清单面板", () => {
  const road: TileSnapshot = {
    index: 0, terrain: "plain", occupancy: "road", zone: null, def_id: null, level: 0,
    building_id: null, is_anchor: false, road_mask: 0, flags: 0, rotation: 0,
  };

  it("按五步顺序显示标签、完成状态和进度，未全部完成时没有完成提示", () => {
    const html = render(partial);
    expect(html).toContain('data-testid="starter-checklist"');
    expect(html).toContain('aria-label="起步清单"');
    expect(html).toContain('data-collapsed="false"');
    expect(html).toContain('data-testid="starter-toggle"');
    expect(html).toContain('aria-expanded="true"');
    expect(html).toContain('aria-controls="starter-steps"');
    expect(html).toContain('<ol id="starter-steps">');
    expect(html).toContain('data-testid="starter-skip"');
    expect(html).toMatch(/data-testid="starter-progress"[^>]*>2\/5</);
    expect(html).not.toContain('data-testid="starter-done"');
    expect(html).not.toContain('data-testid="starter-milestone"');

    const steps = html.match(/<li\b[^>]*>.*?<\/li>/g) ?? [];
    expect(steps).toHaveLength(5);
    const labels = ["铺路", "建电站与水塔", "划 R / C / I", "人口破 100", "首次月度盈利"];
    labels.forEach((label, index) => {
      const done = index === 0 || index === 3;
      expect(steps[index]).toContain(`data-testid="starter-step-${index + 1}"`);
      expect(steps[index]).toContain(`data-done="${done}"`);
      expect(steps[index]).toContain(`aria-label="${label}，${done ? "已完成" : "未完成"}"`);
      expect(steps[index]).toContain(`aria-hidden="true">${done ? "✓" : "○"}</span>${label}`);
    });
  });

  it("完成后保留五个勾，收起后仍能看见起步完成和下一里程碑", () => {
    const html = render(complete);
    expect(html.match(/data-done="true"/g)).toHaveLength(5);
    expect(html.match(/aria-hidden="true">✓/g)).toHaveLength(5);
    for (const markup of [html, render(complete, true)]) {
      expect(markup).toMatch(/data-testid="starter-progress"[^>]*>5\/5</);
      expect(markup).toMatch(/data-testid="starter-done"[^>]*>起步完成</);
      expect(markup).toContain("下一里程碑 MS2 · 人口 300");
      expect(markup).toContain("当前人口 125 · 还差 175");
      expect(markup).toContain("解锁「算力中心」");
    }
  });

  it("全部完成后仍可跳过，收起时只保留展开按钮", () => {
    const expanded = render(complete);
    expect(expanded).toContain('data-testid="starter-done"');
    expect(expanded).toContain('data-testid="starter-skip"');
    expect(expanded.match(/<button\b[^>]*type="button"/g)).toHaveLength(2);
    const collapsed = render(complete, true);
    expect(collapsed).toContain('data-testid="starter-toggle"');
    expect(collapsed).not.toContain('data-testid="starter-skip"');
  });

  it("收起后隐藏受控列表与跳过按钮，保留标题、计数和展开按钮", () => {
    const html = render(partial, true);
    expect(html).toContain('data-collapsed="true"');
    expect(html).toContain(">起步清单</h2>");
    expect(html).toMatch(/data-testid="starter-progress"[^>]*>2\/5</);
    expect(html).toContain('aria-label="展开起步清单"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toContain('aria-controls="starter-steps"');
    expect(html).toContain('<ol id="starter-steps" hidden');
    expect(html).not.toContain('data-testid="starter-skip"');
    expect(html).not.toContain('data-testid="starter-done"');
  });

  it("同一纪元拆路后仍保留铺路勾选与 1/5 进度", () => {
    const hud = { population: 0 };
    const paved = updateStarterChecklist(createStarterChecklistState(), 1, hud, [road]);
    const emptyTile: TileSnapshot = { ...road, occupancy: "empty" };
    const cleared = updateStarterChecklist(paved, 1, hud, [emptyTile]);
    const html = render(cleared.progress);
    expect(html).toMatch(/data-testid="starter-step-1"[^>]*data-done="true"/);
    expect(html).toContain(">1/5<");
  });

  it("地块没有变化时，仅凭 HUD 新增的盈利月报也能点亮第五步", () => {
    const tiles = new Map([[road.index, road]]);
    const first = updateStarterChecklist(createStarterChecklistState(), 1, { population: 0 }, tiles.values());
    const next = updateStarterChecklist(first, 1, {
      population: 0,
      monthly_records: [{
        year: 1, month: 1, residential_tax_cents: 100, commercial_tax_cents: 0,
        industrial_tax_cents: 0, ai_tax_cents: 0, road_upkeep_cents: 80, net_cents: 20,
      }],
    }, tiles.values());
    const html = render(next.progress);
    expect(html).toMatch(/data-testid="starter-step-5"[^>]*data-done="true"/);
    expect(html).toContain(">2/5<");
  });

  it("铺路后显示 1/5，切换到空城后重新显示 0/5", () => {
    const hud = { population: 0 };
    const first = updateStarterChecklist(createStarterChecklistState(), 1, hud, [road]);
    expect(render(first.progress)).toContain(">1/5<");
    const next = updateStarterChecklist(first, 2, hud, []);
    const html = render(next.progress);
    expect(html).toContain(">0/5<");
    expect(html).not.toContain('data-done="true"');
  });
});

describe("起步清单显示与本机设置", () => {
  const inGame = { lobbyMode: null, skipped: false, cityEpoch: 0, hasHud: true };

  it("仅在游戏内有 HUD 且已绑定城市时显示", () => {
    expect(shouldShowStarterChecklist(inGame)).toBe(true);
    for (const lobbyMode of ["launch", "return", "confirm"] as const) {
      expect(shouldShowStarterChecklist({ ...inGame, lobbyMode })).toBe(false);
    }
    expect(shouldShowStarterChecklist({ ...inGame, cityEpoch: null })).toBe(false);
    expect(shouldShowStarterChecklist({ ...inGame, hasHud: false })).toBe(false);
    expect(shouldShowStarterChecklist({ ...inGame, skipped: true })).toBe(false);
  });

  it("收起和展开可从本机恢复，跳过后新建或读档也不再显示", () => {
    const values = new Map<string, string>();
    const storage: StarterSettingsStorage = {
      getItem: (key) => values.get(key) ?? null,
      setItem: (key, value) => values.set(key, value),
      removeItem: (key) => values.delete(key),
    };
    for (const collapsed of [true, false]) {
      writeStarterCollapsed(collapsed, storage);
      expect(render(partial, readStarterCollapsed(storage))).toContain(`aria-expanded="${!collapsed}"`);
    }
    writeStarterSkipped(true, storage);
    const skipped = readStarterSkipped(storage);
    expect(skipped).toBe(true);
    for (const cityEpoch of [1, 2, 0]) {
      expect(shouldShowStarterChecklist({ ...inGame, cityEpoch, skipped })).toBe(false);
    }
  });

  it("存储抛错时读写不抛出异常，读取回退为未收起、未跳过", () => {
    function fail(): never {
      throw new Error("storage unavailable");
    }
    const storage = { getItem: fail, setItem: fail, removeItem: fail };
    expect(writeStarterCollapsed(true, storage)).toBe(false);
    expect(writeStarterCollapsed(false, storage)).toBe(false);
    expect(writeStarterSkipped(true, storage)).toBe(false);
    expect(readStarterCollapsed(storage)).toBe(false);
    expect(readStarterSkipped(storage)).toBe(false);
  });

  it("App 初始没有 HUD 时仅保留应用外壳和已有控件", () => {
    vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
    const html: string = renderToStaticMarkup(createElement(App));
    expect(html).toContain('data-testid="app-root"');
    expect(html).not.toContain('data-testid="starter-checklist"');
  });
});
