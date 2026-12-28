import { createRequire } from "node:module";
import { Color, Matrix4, Object3D, Scene, type InstancedMesh } from "three";
import { describe, expect, it, vi } from "vitest";
import { CityViewport, resolvePaletteColor } from "@gecheng/renderer";
import {
  MockSimBridge, type BuildingInspection, type HudSnapshot, type TileSnapshot,
} from "@gecheng/shared-protocol";
import { BuildToolbar, evaluateLocalHover } from "../../apps/desktop/src/App";
import {
  FACILITIES, previewBulldoze, previewFacility, toolLockHint, utilityCommand, utilityFeedback,
} from "../../apps/desktop/src/build-tools";
import { BuildingDetails } from "../../apps/desktop/src/environment-panels";
import { FinanceDrawer } from "../../apps/desktop/src/finance-panels";
import { EMPTY_FINANCE } from "../../apps/desktop/src/finance-ui";
import { MilestoneBanner } from "../../apps/desktop/src/milestone-banner";
import { EMPTY_MILESTONES, updateMilestones } from "../../apps/desktop/src/milestones-ui";
import { createTileInspector, type InspectionView } from "../../apps/desktop/src/power-ui";
import { StarterChecklistPanel } from "../../apps/desktop/src/starter-checklist-panel";
import { TileInspectorPanel } from "../../apps/desktop/src/utility-panels";
import { UtilityVisuals } from "../../packages/renderer/src/power-visuals";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");
const { hud, tiles } = await new MockSimBridge().getFullSnapshot();

function banner(mask: number): string {
  return renderToStaticMarkup(createElement(MilestoneBanner, { mask, onClose: vi.fn() }));
}

describe("人口里程碑横幅", () => {
  it("首份快照前的帧不建立基线，纪元 0 的首份快照也不补弹旧奖励", () => {
    const early = updateMilestones(EMPTY_MILESTONES, 0, 1, "frame");
    expect(early).toBe(EMPTY_MILESTONES);
    const first = updateMilestones(early, 0, 7, "snapshot");
    expect(first).toEqual({ cityEpoch: 0, mask: 7, bannerMask: 0 });
    expect(banner(first.bannerMask)).toBe("");
    expect(updateMilestones(first, 0, 7, "frame")).toBe(first);
  });

  it("仅显示同城新置位的档位，关闭后相同掩码不再弹出", () => {
    const first = updateMilestones(EMPTY_MILESTONES, 1, 1, "snapshot");
    const second = updateMilestones(first, 1, 3, "frame");
    expect(second.bannerMask).toBe(2);
    const html = banner(second.bannerMask);
    expect(html).toContain("MS2 · 人口 300 · 解锁「算力中心」");
    expect(html).toContain("补贴 ¥3,000");
    expect(html).not.toContain("MS1");
    expect(html).toContain('aria-label="关闭里程碑横幅"');
    expect(html).not.toMatch(/<dialog|role="dialog"/);
    const closed = { ...second, bannerMask: 0 };
    expect(updateMilestones(closed, 1, 3, "frame")).toBe(closed);
    expect(updateMilestones(closed, 1, 7, "snapshot").bannerMask).toBe(4);
  });

  it("同月跨档逐项列出奖励，未关闭时下一帧仍能追加晋级和称号", () => {
    const first = updateMilestones(EMPTY_MILESTONES, 1, 0, "snapshot");
    const two = updateMilestones(first, 1, 3, "frame");
    const html = banner(two.bannerMask);
    expect(html).toContain("MS1 · 人口 100 · 解锁「AI 市政顾问入口」");
    expect(html).toContain("补贴 ¥1,000");
    expect(html).toContain("MS2 · 人口 300 · 解锁「算力中心」");
    expect(html).toContain("补贴 ¥3,000");
    expect(html.match(/补贴/g)).toHaveLength(2);
    const all = banner(updateMilestones(two, 1, 15, "frame").bannerMask);
    expect(all.match(/补贴/g)).toHaveLength(4);
    expect(all).toContain("MS3 · 人口 800 · 解锁「AI 自动化工厂」");
    expect(all).toContain("补贴 ¥5,000");
    expect(all).toContain("MS4 · 人口 1,500 · 城市称号「算力都市」");
    expect(all).toContain("补贴 ¥10,000");
  });

  it("强制读档即使纪元相同也清掉旧横幅，切城等快照后才重新比较", () => {
    const first = updateMilestones(EMPTY_MILESTONES, 1, 0, "snapshot");
    const old = updateMilestones(first, 1, 1, "frame");
    for (const next of [
      updateMilestones(old, 1, 7, "load"),
      updateMilestones(old, 2, 7, "load"),
      updateMilestones(old, 2, 7, "snapshot"),
    ]) {
      expect(next).toMatchObject({ mask: 7, bannerMask: 0 });
      expect(updateMilestones(next, next.cityEpoch!, 15, "frame").bannerMask).toBe(8);
    }
    const switching = updateMilestones(old, 2, 3, "frame");
    expect(switching).toBe(EMPTY_MILESTONES);
    expect(updateMilestones(switching, 2, 15, "snapshot").bannerMask).toBe(0);
  });
});

const facilities = [
  {
    tool: "ai_compute_center", id: "tool-ai-compute-center", name: "算力中心", bit: 2,
    hint: "人口达到 300 解锁", price: "¥15,000", cost: 1_500_000, refund: 450_000,
    requirements: "维护 ¥500/月 · 耗电 450 · 耗水 20", jobs: 20,
  },
  {
    tool: "ai_auto_factory", id: "tool-ai-auto-factory", name: "AI 自动化工厂", bit: 4,
    hint: "人口达到 800 解锁", price: "¥12,000", cost: 1_200_000, refund: 360_000,
    requirements: "维护 ¥400/月 · 耗电 250 · 耗水 30", jobs: 10,
  },
] as const;

describe.each(facilities)("$name 建造与检查", ({ tool, id, name, bit, hint, price, cost, refund, requirements, jobs }) => {
  const anchor = { x: 1, y: 1 };
  const footprint = [65, 66, 129, 130];
  const bend = "horizontal_first";
  const building: BuildingInspection = {
    city_epoch: 1, state_seq: 0, index: 130, anchor_index: 65, building_id: 4097,
    def_id: tool, level: 1, abandoned: false, residents: 0, resident_capacity: 0,
    jobs, job_capacity: jobs, powered: true, watered: true, land_value: 50, pollution: 2,
    good_days: 0, bad_days: 0, recover_days: 0, satisfaction: null,
  };

  function button(milestoneMask: number): string {
    const html: string = renderToStaticMarkup(createElement(BuildToolbar, {
      activeTool: tool, milestoneMask, onSelect: vi.fn(),
    }));
    const buttons = html.match(/<button\b[^>]*>.*?<\/button>/g) ?? [];
    return buttons.find((entry) => entry.includes(`data-testid="${id}"`))!;
  }

  it("只认对应位，灰显时条件直接可见且有可访问名称，已解锁后正常选中", () => {
    const locked = 15 ^ bit;
    expect(toolLockHint(tool, locked)).toBe(hint);
    const html = button(locked);
    expect(html).toContain('data-active="false"');
    expect(html).toContain("disabled");
    expect(html).toContain(`>${name}（${price}）<small>${hint}</small>`);
    for (const attr of ["aria-label", "title"]) {
      expect(html).toContain(`${attr}="${name}（${price}） · ${hint} · 2×2 · ${requirements}"`);
    }
    expect(toolLockHint(tool, bit)).toBeNull();
    const enabled = button(bit);
    expect(enabled).toContain('data-active="true"');
    expect(enabled).not.toContain("disabled");
    expect(enabled).not.toContain(hint);
    expect(enabled).toContain(requirements);
    expect(utilityCommand(tool, anchor, anchor, bend, 0, false, locked)).toBeNull();
    expect(utilityCommand(tool, anchor, anchor, bend, 3, false, bit)).toEqual({
      type: "PlaceBuilding", def_id: tool, anchor, rotation: 3,
    });
    expect(utilityCommand(tool, anchor, anchor, bend, 3, true, bit)).toBeNull();
  });

  it("解锁后整座预览，占地冲突、越界或余额不足时四格都标红", () => {
    const map = new Map(footprint.map((index) => [index, tiles[index]!]));
    expect(FACILITIES[tool].cost_cents).toBe(cost);
    const preview = previewFacility(tool, anchor, 1, map, cost);
    expect(preview.text).toContain(`${name} 2×2 · 朝向 90°（R 旋转） · ${price} · ${requirements}`);
    expect(preview.items.map(({ coord }) => coord.y * 64 + coord.x)).toEqual(footprint);
    expect(preview.items.every(({ status }) => status === "valid")).toBe(true);
    const edge = previewFacility(tool, { x: 63, y: 1 }, 0, map, cost);
    expect(edge.text).toContain("超出地图边界");
    const poor = previewFacility(tool, anchor, 0, map, cost - 100);
    expect(poor.text).toContain("还差 ¥1");
    map.set(130, { ...tiles[130]!, occupancy: "road" });
    const occupied = previewFacility(tool, anchor, 0, map, cost);
    expect(occupied.text).toContain("地块已占用");
    for (const invalid of [edge, poor, occupied]) {
      expect(invalid.items).toHaveLength(4);
      expect(invalid.items.every(({ status }) => status === "invalid")).toBe(true);
    }
  });

  it("内核 locked 拒绝优先提示建筑和解锁人口", () => {
    expect(utilityFeedback(tool, {
      ok: false, city_epoch: 1, state_seq: 1, command_id: 1, accepted_tiles: [], total_cost_cents: 0,
      error: { type: "InvalidArgument", message: "尚未解锁" },
      rejected_tiles: [{ index: 65, coord: anchor, reason: "locked" }],
    })).toEqual({ tone: "error", text: `${name}尚未解锁，${hint}` });
  });

  it("非锚点格支持悬停检查和整座拆除预览，按建筑 ID 只返款一次", () => {
    const map = new Map<number, TileSnapshot>();
    for (const index of footprint) {
      map.set(index, {
        ...tiles[index]!, occupancy: "building", def_id: tool, building_id: 4097, is_anchor: index === 65,
      });
    }
    const corner = { x: 2, y: 2 };
    expect(evaluateLocalHover(corner, "none", map, hud)?.summary).toContain(name);
    for (const start of [anchor, corner]) {
      expect(previewBulldoze(start, corner, map)).toMatchObject({
        needsConfirm: true, removableCount: 4, refundCents: refund,
      });
    }
  });

  it("运转、断供、停滞和未分配状态按检查结果区分", () => {
    function panel(change: Partial<BuildingInspection>): string {
      const view = { index: 130, rows: [], waterRows: [], building: { ...building, ...change } };
      return renderToStaticMarkup(createElement(TileInspectorPanel, { view, hud, onClose: vi.fn() }));
    }
    const running = panel({});
    for (const label of [name, "运行中", "已供电", "已供水", `岗位</dt><dd>${jobs} / ${jobs}`]) {
      expect(running).toContain(label);
    }
    const stopped = panel({ powered: false, watered: false, jobs: 0 });
    for (const label of ["已停运", "缺电", "缺水", `岗位</dt><dd>0 / ${jobs}`]) expect(stopped).toContain(label);
    expect(panel({ jobs: 0 })).toContain("已停运");
    expect(panel({ powered: null, jobs: 0 })).toContain("等待水电分配");
  });

  it("检查时岗位三项、AI 岗位和替代压力随 HUD 更新，不因就业变化追加桥接查询", async () => {
    const bridge = new MockSimBridge();
    bridge.controller.setBuildingInspection(building);
    const inspectTile = vi.spyOn(bridge, "inspectTile");
    const inspectBuilding = vi.spyOn(bridge, "inspectBuilding");
    const publish = vi.fn<(view: InspectionView | null) => void>();
    const inspector = createTileInspector(bridge, () => 1, publish);
    await inspector.select(130, {
      ...tiles[130]!, occupancy: "building", def_id: tool, building_id: 4097, is_anchor: false,
    });
    function panel(current: HudSnapshot): string {
      return renderToStaticMarkup(createElement(TileInspectorPanel, {
        view: publish.mock.lastCall![0], hud: current, onClose: inspector.clear,
      }));
    }
    expect(panel(hud)).toContain(name);
    expect(panel(hud)).not.toContain("替代压力");
    const tight = {
      ...hud, population: 1000, jobs_industrial_raw: 400, displaced_jobs: 60,
      jobs_ai: 10, effective_jobs: 550, unemployment_bp: 833,
    };
    const frame = { city_epoch: 1, state_seq: 1, dirty_tiles: [], overlay_rev: 0, hud: tight };
    await inspector.syncFrame(frame, hud, false);
    expect(panel(tight)).toContain("原始 400 / 被替代 60 / 有效 550");
    expect(panel(tight)).toContain("AI 岗位 10");
    expect(panel(tight)).toContain("失业率 8.3% · 替代压力 60");
    const surplus = { ...tight, jobs_industrial_raw: 600, effective_jobs: 850, unemployment_bp: 0 };
    await inspector.syncFrame({ ...frame, state_seq: 2, hud: surplus }, tight, false);
    expect(panel(surplus)).toContain("原始 600 / 被替代 60 / 有效 850");
    expect(panel(surplus)).toContain("失业率 0.0% · 仅替代压力 60");
    expect(inspectTile).toHaveBeenCalledExactlyOnceWith(130);
    expect(inspectBuilding).toHaveBeenCalledExactlyOnceWith(130);
  });
});

it("两种 AI 建筑各占一个 2×2 实例，保留独立轮廓、配色和白模开关", () => {
  // 直接检查视口实际使用的合并几何，确保装饰灯带也进入实例桶。
  const scene = new Scene();
  const buckets = new Map<string, { mesh: InstancedMesh }>();
  const heatmapUniform = { value: 0 };
  const viewport: CityViewport = Object.assign(Object.create(CityViewport.prototype), {
    scene, heatmapUniform, utilityVisuals: new UtilityVisuals(scene, () => 1),
    buildingBuckets: buckets, buildingTileDefMap: new Map(), roadTiles: new Map(),
    zoneTiles: new Map(), constructingTiles: new Set(), dummyObject: new Object3D(), identityMatrix: new Matrix4(),
  });
  viewport["initBuildingBuckets"]([FACILITIES.ai_compute_center, FACILITIES.ai_auto_factory]);
  for (const [i, { tool }] of facilities.entries()) {
    const anchor = 65 + 2 * i;
    viewport.applyTiles([0, 1, 64, 65].map((offset): TileSnapshot => ({
      ...tiles[anchor + offset]!, occupancy: "building", def_id: tool, level: 1,
      building_id: 4097 + i, is_anchor: offset === 0,
    })));
    const { mesh } = buckets.get(tool)!;
    expect(mesh.count).toBe(1);
    const { min, max } = mesh.geometry.boundingBox!;
    for (const axis of ["x", "z"] as const) {
      expect(min[axis]).toBeGreaterThanOrEqual(-0.5);
      expect(max[axis]).toBeLessThanOrEqual(1.5);
      expect(max[axis] - min[axis]).toBeGreaterThan(1.7);
    }
    expect(max.y).toBeGreaterThan(1.9);
    const colors = mesh.geometry.getAttribute("color");
    const palette = new Set<number>();
    const color = new Color();
    for (let vertex = 0; vertex < colors.count; vertex++) {
      palette.add(color.setRGB(colors.getX(vertex), colors.getY(vertex), colors.getZ(vertex)).getHex());
    }
    const accents = tool === "ai_compute_center"
      ? ["ai_slate", "ai_cooling_steel", "ai_blue_glass", "ai_cyan_glow"]
      : ["ai_graphite", "ai_safety_orange", "ai_cyan_glow", "ai_violet_glow"];
    for (const key of accents) expect(palette.has(resolvePaletteColor(key)), key).toBe(true);
  }
  const center = buckets.get("ai_compute_center")!.mesh;
  const factory = buckets.get("ai_auto_factory")!.mesh;
  expect(factory.geometry.boundingBox!.max.y).toBeGreaterThan(center.geometry.boundingBox!.max.y);
  viewport.setHeatmapMode(true);
  viewport.setOverlay("power", null);
  expect(heatmapUniform.value).toBe(1);
  viewport.setHeatmapMode(false);
  expect(heatmapUniform.value).toBe(0);
  viewport.applyTiles([], true);
  expect([center.count, factory.count]).toEqual([0, 0]);
});

it("住宅详情同时展示满意度和全市就业时，唯一的 h3 仍为满意度标题", () => {
  const building: BuildingInspection = {
    city_epoch: 1, state_seq: 1, index: 65, anchor_index: 65, building_id: 9001,
    def_id: "res_lv1", level: 1, abandoned: false, residents: 8, resident_capacity: 10,
    jobs: 0, job_capacity: 0, powered: true, watered: true, land_value: 72, pollution: 13,
    good_days: 7, bad_days: 2, recover_days: 3,
    satisfaction: { tax: 11, utilities: 22, pollution: -3, employment: 44, park: 5, policy: 6, total: 85 },
  };
  const html: string = renderToStaticMarkup(createElement(BuildingDetails, { building, hud }));
  expect(html.match(/<h3\b[^>]*>/g)).toHaveLength(1);
  expect(html).toContain("<h3>满意度 · 总分 85 / 100</h3>");
  expect(html).toMatch(/<section\b[^>]*data-testid="inspector-employment"[^>]*>\s*<h4>全市就业 · AI 岗位 0<\/h4>/);
});

it("月报按时间倒序展示 AI 附加税的分值，净额独立照抄", () => {
  const monthly_records = [0, 105_000, 150_000].map((ai_tax_cents, i) => ({
    year: 1, month: i + 1, residential_tax_cents: 0, commercial_tax_cents: 0,
    industrial_tax_cents: 6700, ai_tax_cents, road_upkeep_cents: 800, net_cents: 99900,
  }));
  const html: string = renderToStaticMarkup(createElement(FinanceDrawer, {
    hud: { ...hud, monthly_records }, view: EMPTY_FINANCE, onChange: vi.fn(), onOpenAid: vi.fn(), onClose: vi.fn(),
  }));
  expect(html).toContain('data-testid="finance-col-ai-tax">AI 附加税');
  const rows = html.match(/<tr data-testid="finance-row".*?<\/tr>/g) ?? [];
  expect(rows.map((row) => row.replace(/<[^>]+>/g, " ").trim().split(/\s+/).slice(-4))).toEqual([
    ["¥67", "¥1,500", "¥8", "+¥999"],
    ["¥67", "¥1,050", "¥8", "+¥999"],
    ["¥67", "¥0", "¥8", "+¥999"],
  ]);
});

describe("起步完成的下一目标", () => {
  it.each([
    [0, 99, "MS1 · 人口 100", "AI 市政顾问入口", "还差 1"],
    [1, 310, "MS2 · 人口 300", "算力中心", "等待月结"],
    [3, 210, "MS3 · 人口 800", "AI 自动化工厂", "还差 590"],
    [7, 1000, "MS4 · 人口 1,500", "城市称号「算力都市」", "还差 500"],
    [15, 1300, "全部人口里程碑已达成 · 算力都市", "算力都市", "起步完成"],
  ] as const)("掩码 %i，当前人口 %i", (milestoneMask, population, target, content, detail) => {
    const progress = { road: true, utilities: true, zones: true, population: true, profit: true };
    const html: string = renderToStaticMarkup(createElement(StarterChecklistPanel, {
      progress, population, milestoneMask, collapsed: false, onToggleCollapsed: vi.fn(), onSkip: vi.fn(),
    }));
    for (const label of ["起步完成", target, content, detail]) expect(html).toContain(label);
    expect(html.includes("下一里程碑")).toBe(milestoneMask !== 15);
  });
});
