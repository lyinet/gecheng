import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { OrthographicCamera, Scene, Vector3 } from "three";
import type { Line2 } from "three/addons/lines/Line2.js";
import { ADVISOR_HIGHLIGHT_COLORS, CityViewport } from "@gecheng/renderer";
import {
  MAP_HEIGHT, MAP_WIDTH, TILE_COUNT, type AdvisorHighlight, type AdvisorResponse,
} from "@gecheng/shared-protocol";
import { IsometricCameraController } from "../../packages/renderer/src/camera-controller";
import { UtilityVisuals } from "../../packages/renderer/src/power-visuals";
import { createAdvisorHighlightActions } from "../../apps/desktop/src/App";
import { AdvisorDrawer } from "../../apps/desktop/src/advisor-panel";
import { createAdvisorController, EMPTY_ADVISOR } from "../../apps/desktop/src/advisor-ui";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { Children } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

const site: AdvisorHighlight = {
  kind: "recommend", label: "算力中心选址", x: 3, y: 7, width: 2, height: 2,
};
const hotspot: AdvisorHighlight = {
  kind: "alert", label: "缺电热点", x: 51, y: 28, width: 1, height: 1,
};

function createViewport() {
  const scene = new Scene();
  const camera = new OrthographicCamera();
  const canvas = Object.assign(new EventTarget(), {
    clientWidth: 1024, clientHeight: 640, dataset: {} as DOMStringMap, parentNode: null,
  });
  const controller = new IsometricCameraController({
    camera, domElement: canvas as unknown as HTMLElement, instantTransitions: true, getMode: () => "inspect",
  });
  const heatmapUniform = { value: 0 };
  // Node 不创建 WebGL 上下文。保留真实场景、相机、叠加层和 dispose 路径。
  const unused = { dispose() {} };
  const viewport: CityViewport = Object.assign(Object.create(CityViewport.prototype), {
    scene, cameraController: controller, heatmapUniform, utilityVisuals: new UtilityVisuals(scene, () => 1),
    renderer: { domElement: canvas, dispose: vi.fn() }, rafId: null,
    handlePointerMove: vi.fn(), handlePointerLeave: vi.fn(), handleResize: vi.fn(),
    groundGeometry: unused, groundMaterials: [], buildingBuckets: new Map(),
    terrainGeometry: unused, terrainMaterial: unused, terrainInstancedMesh: unused,
    roadGeometry: unused, roadMaterial: unused, roadInstancedMesh: unused,
    zoneGeometry: unused, zoneMaterial: unused, zoneInstancedMesh: unused,
    constructingGeometry: unused, constructingMaterial: unused, constructingInstancedMesh: unused,
    hoverFillGeo: unused, hoverFillMat: unused, hoverBorderGeo: unused, hoverBorderMat: unused,
    ghostMaterial: unused, previewGeo: unused, previewMat: unused, previewInstancedMesh: unused,
  });
  return { viewport, scene, camera, controller, canvas, heatmapUniform };
}

let rig: ReturnType<typeof createViewport>;

beforeEach(() => {
  vi.stubGlobal("window", new EventTarget());
  rig = createViewport();
});

afterEach(() => {
  rig.viewport.dispose();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function currentFrame() {
  const layers = rig.scene.children.filter((child) => child.type === "Group");
  expect(layers).toHaveLength(1);
  const layer = layers[0]!;
  expect(layer.children).toHaveLength(2);
  const lines = [...layer.children] as Line2[];
  lines.sort((a, b) => a.renderOrder - b.renderOrder);
  const outline = lines[0]!;
  const stroke = lines[1]!;
  expect(stroke.geometry).toBe(outline.geometry);
  return { layer, outline, stroke, geometry: stroke.geometry };
}

function watchDisposal() {
  const { layer, geometry, outline, stroke } = currentFrame();
  const disposals = [geometry, outline.material, stroke.material].map((part) => vi.spyOn(part, "dispose"));
  return () => {
    expect(layer.parent).toBeNull();
    for (const dispose of disposals) expect(dispose).toHaveBeenCalledTimes(1);
  };
}

function expectCentered(x: number, z: number) {
  const point = new Vector3(x, 0, z).project(rig.camera);
  expect(point.x).toBeCloseTo(0, 8);
  expect(point.y).toBeCloseTo(0, 8);
}

describe("T6 顾问地块框", () => {
  it.each([
    { target: site, color: 0x00e5ff },
    { target: hotspot, color: 0xff4d24 },
    { target: { ...site, width: 3, height: 1 }, color: 0x00e5ff },
  ])("$target.kind $target.width × $target.height 沿四条外边界闭合，建筑不遮挡", ({ target, color }) => {
    expect(rig.viewport.showAdvisorHighlight(target)).toBe(true);
    const { layer, stroke, outline, geometry } = currentFrame();
    expect(ADVISOR_HIGHLIGHT_COLORS[target.kind]).toBe(color);
    expect(stroke.material.color.getHex()).toBe(color);
    expect(layer.renderOrder).toBeGreaterThan(1);
    expect(outline.renderOrder).toBeLessThan(stroke.renderOrder);
    for (const line of [outline, stroke]) {
      expect(line.material).toMatchObject({ transparent: true, depthTest: false, depthWrite: false });
    }
    const { x, y, width, height } = target;
    const corners = [[x, 0, y], [x + width, 0, y], [x + width, 0, y + height], [x, 0, y + height]];
    const starts = geometry.getAttribute("instanceStart");
    const ends = geometry.getAttribute("instanceEnd");
    expect(starts.count).toBe(4);
    expect(ends.count).toBe(4);
    for (let i = 0; i < 4; i++) {
      expect(new Vector3().fromBufferAttribute(starts, i).toArray()).toEqual(corners[i]);
      expect(new Vector3().fromBufferAttribute(ends, i).toArray()).toEqual(corners[(i + 1) % 4]);
    }
  });

  it("切卡替换唯一的框和画布标记，反复清除只释放每份资源一次", () => {
    const { viewport, canvas, scene } = rig;
    viewport.showAdvisorHighlight(site);
    const firstReleased = watchDisposal();
    expect(JSON.parse(canvas.dataset.advisorHighlight!)).toEqual({
      kind: "recommend", x: 3, y: 7, width: 2, height: 2,
    });
    viewport.showAdvisorHighlight(hotspot);
    firstReleased();
    expect(scene.children).toHaveLength(1);
    expect(JSON.parse(canvas.dataset.advisorHighlight!)).toEqual({
      kind: "alert", x: 51, y: 28, width: 1, height: 1,
    });
    const secondReleased = watchDisposal();
    viewport.clearAdvisorHighlight();
    viewport.clearAdvisorHighlight();
    expect(scene.children).toHaveLength(0);
    expect(canvas.dataset).not.toHaveProperty("advisorHighlight");
    firstReleased();
    secondReleased();
  });

  it("切换白模和四种叠加层保留高亮，单独清除高亮保留白模和当前纹理", () => {
    const { viewport, canvas, heatmapUniform, scene } = rig;
    viewport.showAdvisorHighlight(hotspot);
    const { layer } = currentFrame();
    const marker = canvas.dataset.advisorHighlight;
    const cells = new Uint8Array(TILE_COUNT).fill(64);
    for (const name of ["power", "water", "pollution", "land_value"] as const) {
      viewport.setHeatmapMode(true);
      viewport.setOverlay(name, cells);
      expect(scene.children).toHaveLength(2);
      expect(heatmapUniform.value).toBe(1);
      expect(currentFrame().layer).toBe(layer);
      expect(layer.visible).toBe(true);
    }
    viewport.setOverlay("land_value", null);
    viewport.setHeatmapMode(false);
    expect(heatmapUniform.value).toBe(0);
    expect(currentFrame().layer).toBe(layer);
    expect(canvas.dataset.advisorHighlight).toBe(marker);
    viewport.setHeatmapMode(true);
    viewport.setOverlay("water", cells);
    const overlay = scene.children.find((object) => object !== layer)!;
    viewport.clearAdvisorHighlight();
    expect(scene.children).toHaveLength(1);
    expect(scene.children[0]).toBe(overlay);
    expect(heatmapUniform.value).toBe(1);
    expect(canvas.dataset.heatmap).toBe("on");
  });

  it("无 renderer 仍可定位、切换白模、清除和销毁", () => {
    const { viewport, scene } = rig;
    Object.assign(viewport, { renderer: null });
    expect(viewport.showAdvisorHighlight(site)).toBe(true);
    viewport.setHeatmapMode(true);
    expectCentered(4, 8);
    viewport.clearAdvisorHighlight();
    expect(scene.children).toHaveLength(0);
    viewport.dispose();
  });

  it("销毁视口释放当前框，后续定位不创建几何或移动镜头", () => {
    const { viewport, camera, canvas, scene } = rig;
    viewport.showAdvisorHighlight(site);
    const released = watchDisposal();
    const position = camera.position.clone();
    viewport.dispose();
    viewport.dispose();
    expect(viewport.showAdvisorHighlight(hotspot)).toBe(false);
    expect(camera.position.equals(position)).toBe(true);
    expect(scene.children).toHaveLength(0);
    expect(canvas.dataset).not.toHaveProperty("advisorHighlight");
    released();
  });
});

describe("T6 区域定位", () => {
  function zoomIn() {
    const initial = rig.camera.projectionMatrix.clone();
    rig.canvas.dispatchEvent(Object.assign(new Event("wheel", { cancelable: true }), { deltaY: -200 }));
    const zoomed = rig.camera.projectionMatrix.clone();
    expect(zoomed.equals(initial)).toBe(false);
    return zoomed;
  }

  it("普通模式逐帧飞向四格交点并停稳，保留玩家缩放", () => {
    const { camera, controller, viewport } = rig;
    const zoomed = zoomIn();
    controller.setInstantTransitions(false);
    const distance = () => {
      const point = new Vector3(4, 0, 8).project(camera);
      return Math.hypot(point.x, point.y);
    };
    const start = distance();
    expect(viewport.showAdvisorHighlight(site)).toBe(true);
    expect(distance()).toBe(start);
    expect(controller.update(1 / 60)).toBe(true);
    const first = distance();
    expect(first).toBeGreaterThan(0);
    expect(first).toBeLessThan(start);
    controller.update(1 / 60);
    expect(distance()).toBeLessThan(first);
    for (let i = 0; i < 90; i++) controller.update(1 / 60);
    expect(controller.update(1 / 60)).toBe(false);
    expectCentered(4, 8);
    expect(camera.projectionMatrix.equals(zoomed)).toBe(true);
  });

  it.each([
    [0, 0], [MAP_WIDTH - 2, 0], [0, MAP_HEIGHT - 2], [MAP_WIDTH - 2, MAP_HEIGHT - 2],
  ])("instantTransitions 立即定位贴边的 2×2 区域 (%i, %i)", (x, y) => {
    const zoomed = zoomIn();
    expect(rig.viewport.showAdvisorHighlight({ ...site, x, y })).toBe(true);
    expectCentered(x + 1, y + 1);
    expect(rig.controller.update(1 / 60)).toBe(false);
    expect(rig.camera.projectionMatrix.equals(zoomed)).toBe(true);
  });

  it("单格定位与原有 focusTile 一致，普通预警定位不改顾问框", () => {
    const { viewport } = rig;
    viewport.showAdvisorHighlight(hotspot);
    expectCentered(51.5, 28.5);
    const { layer } = currentFrame();
    viewport.focusTile(7 * MAP_WIDTH + 23);
    expectCentered(23.5, 7.5);
    viewport.focusTile(TILE_COUNT);
    expectCentered(23.5, 7.5);
    expect(currentFrame().layer).toBe(layer);
  });

  it.each([
    ["负 x", { ...hotspot, x: -1 }],
    ["负 y", { ...hotspot, y: -1 }],
    ["小数 x", { ...hotspot, x: 0.25 }],
    ["小数 y", { ...hotspot, y: 2.5 }],
    ["NaN", { ...hotspot, x: NaN }],
    ["Infinity", { ...hotspot, y: Infinity }],
    ["零宽", { ...hotspot, width: 0 }],
    ["零高", { ...hotspot, height: 0 }],
    ["负宽", { ...hotspot, width: -1 }],
    ["负高", { ...hotspot, height: -1 }],
    ["小数宽", { ...hotspot, width: 1.5 }],
    ["小数高", { ...hotspot, height: 1.5 }],
    ["宽度 NaN", { ...hotspot, width: NaN }],
    ["高度 Infinity", { ...hotspot, height: Infinity }],
    ["右边越界", { ...site, x: MAP_WIDTH - 1 }],
    ["下边越界", { ...site, y: MAP_HEIGHT - 1 }],
    ["未知 kind", { ...hotspot, kind: "unknown" }],
    ["缺失 highlight", undefined],
    ["空 highlight", null],
  ] as const)("%s 不移动镜头或留下待执行平移，保留原框", (_, invalid) => {
    const { viewport, controller, camera, canvas } = rig;
    viewport.showAdvisorHighlight(site);
    const { layer } = currentFrame();
    const position = camera.position.clone();
    const marker = canvas.dataset.advisorHighlight;
    controller.setInstantTransitions(false);
    expect(viewport.showAdvisorHighlight(invalid as AdvisorHighlight)).toBe(false);
    expect(controller.update(1 / 60)).toBe(false);
    expect(camera.position.equals(position)).toBe(true);
    expect(currentFrame().layer).toBe(layer);
    expect(canvas.dataset.advisorHighlight).toBe(marker);
  });
});

// 抽屉和卡片均为无 Hook 的展示组件。展开片段和子组件，触发按钮实际绑定的回调。
function drawerButtons(tree: ReturnType<typeof AdvisorDrawer>) {
  const buttons = new Map<string, { disabled?: boolean; onClick: () => void }>();
  function visit(nodes: unknown) {
    for (const child of Children.toArray(nodes)) {
      if (child.type === "button") buttons.set(child.props["data-testid"], child.props);
      else if (typeof child.type === "function") visit(child.type(child.props));
      else if (child.props) visit(child.props.children);
    }
  }
  visit(tree);
  return buttons;
}

const query = "diagnose_bottleneck";

async function setupAdvisor(first: AdvisorHighlight = site) {
  const response: AdvisorResponse = {
    city_epoch: 4,
    diagnosis: {
      mode: "local_rules", query, state_tick: 0, summary: "诊断结果",
      items: [
        { rule_id: "A18", summary: "建议选址", detail: "可建算力中心",
          action: { label: "查看选址", patch: { type: "HighlightTile", highlight: first } } },
        { rule_id: "A04", summary: "供电不足", detail: "检查缺电地块",
          action: { label: "查看缺电", patch: { type: "HighlightTile", highlight: hotspot } } },
        { rule_id: "A01", summary: "调整税率", detail: "提高住宅税率",
          action: { label: "调整税率", patch: { type: "AdjustFinances", taxes: { residential: 10 } } } },
      ],
    },
    drafts: [{
      city_epoch: 4, draft_id: 17, rule_id: "A01", label: "调整税率", status: "pending",
      created_tick: 0, expires_at_tick: 900, actions: { taxes: { residential: 10 } },
    }],
  };
  const api = {
    advisorDiagnose: vi.fn(async () => response),
    advisorPreviewDraft: vi.fn(async (draft_id: number) => ({
      draft_id, status: "pending" as const, changes: [{ field: "tax_r" as const, before: 9, after: 10 }],
    })),
    advisorApplyDraft: vi.fn(), advisorIgnoreDraft: vi.fn(),
  };
  const viewportRef: { current: CityViewport | null } = { current: rig.viewport };
  const show = vi.spyOn(rig.viewport, "showAdvisorHighlight");
  const toast = vi.fn();
  let selected: { ruleKey: string; label: string } | null = null;
  const actions = createAdvisorHighlightActions(viewportRef, (next) => { selected = next; }, toast);
  const onHighlight = vi.spyOn(actions, "onHighlight");
  let view = EMPTY_ADVISOR;
  const controller = createAdvisorController(api, (next) => { view = next; }, actions.onClear);
  await controller.diagnose(query, 4);
  const onDecide = vi.fn();
  function drawer() {
    return AdvisorDrawer({
      view, tick: 1, highlightControls: { ...actions, activeRuleKey: selected?.ruleKey ?? null },
      onDiagnose: (next) => controller.diagnose(next, 4), onDecide,
      onRefresh: controller.refresh, onClose: vi.fn(),
    });
  }
  return {
    api, viewportRef, controller, actions, onDecide, onHighlight, show, toast,
    selection: () => selected,
    html: (): string => renderToStaticMarkup(drawer()),
    button: (id: string) => drawerButtons(drawer()).get(id)!,
  };
}

describe("T6 顾问抽屉与 App 视口接线", () => {
  it("定位按钮逐卡传递规则键和原始位置，只选中当前卡，清除后恢复且不请求桥接", async () => {
    const ui = await setupAdvisor();
    expect(ui.html().match(/>定位查看<\/button>/g)).toHaveLength(2);
    expect(ui.html()).not.toContain("advisor-clear-highlight");
    for (const [key, target] of [["A18", site], ["A04", hotspot]] as const) {
      const button = ui.button(`advisor-highlight-${key}`);
      expect(button.disabled).toBeFalsy();
      button.onClick();
      expect(ui.onHighlight).toHaveBeenLastCalledWith(key, target);
      expect(ui.show.mock.lastCall?.[0]).toBe(target);
      expect(ui.selection()).toEqual({ ruleKey: key, label: target.label });
      const html = ui.html();
      expect(html).toContain(`data-testid="advisor-highlight-${key}" aria-pressed="true"`);
      expect(html.match(/aria-pressed="false"/g)).toHaveLength(1);
      expect(html.match(/>清除高亮<\/button>/g)).toHaveLength(1);
      expectCentered(target.x + target.width / 2, target.y + target.height / 2);
    }
    ui.button("advisor-clear-highlight").onClick();
    expect(ui.selection()).toBeNull();
    expect(ui.html()).not.toContain('aria-pressed="true"');
    expect(ui.html()).not.toContain("advisor-clear-highlight");
    expect(rig.scene.children).toHaveLength(0);
    expect(ui.api.advisorDiagnose).toHaveBeenCalledTimes(1);
    expect(ui.api.advisorPreviewDraft).toHaveBeenCalledTimes(1);
    expect(ui.api.advisorApplyDraft).not.toHaveBeenCalled();
    expect(ui.api.advisorIgnoreDraft).not.toHaveBeenCalled();
    expect(ui.onDecide).not.toHaveBeenCalled();
  });

  it("缺少位置时提示并禁用按钮，不向视口发送空目标", async () => {
    const ui = await setupAdvisor(null as unknown as AdvisorHighlight);
    const button = ui.button("advisor-highlight-A18");
    expect(ui.html()).toContain("缺少高亮位置");
    expect(button.disabled).toBe(true);
    button.onClick();
    expect(ui.onHighlight).not.toHaveBeenCalled();
    expect(ui.show).not.toHaveBeenCalled();
    expect(ui.selection()).toBeNull();
  });

  it("财政卡仍按草案预览并确认或忽略，没有定位按钮", async () => {
    const ui = await setupAdvisor();
    ui.button("advisor-highlight-A18").onClick();
    expect(ui.html()).toContain("9% → 10%");
    expect(ui.html()).not.toContain("advisor-highlight-A01");
    ui.button("advisor-apply-A01").onClick();
    ui.button("advisor-ignore-A01").onClick();
    expect(ui.onDecide.mock.calls).toEqual([[17, "apply"], [17, "ignore"]]);
    expect(ui.show).toHaveBeenCalledTimes(1);
  });

  it("视口尚未创建时安全返回，非法位置给出提示并保留原选中卡", async () => {
    const ui = await setupAdvisor({ ...site, x: -1 });
    ui.viewportRef.current = null;
    ui.button("advisor-highlight-A04").onClick();
    expect(ui.show).not.toHaveBeenCalled();
    expect(ui.toast).not.toHaveBeenCalled();
    expect(ui.selection()).toBeNull();
    ui.viewportRef.current = rig.viewport;
    ui.button("advisor-highlight-A04").onClick();
    ui.button("advisor-highlight-A18").onClick();
    expect(ui.toast).toHaveBeenCalledWith({ tone: "error", text: "高亮位置无效，请重新诊断。" });
    expect(ui.selection()?.ruleKey).toBe("A04");
    expectCentered(51.5, 28.5);
  });

  it("无城市纪元或正在刷新预览时拒绝诊断并保留高亮，真正发起时立即清除", async () => {
    const ui = await setupAdvisor();
    ui.button("advisor-highlight-A18").onClick();
    const { layer } = currentFrame();
    await ui.controller.diagnose(query, null);
    expect(currentFrame().layer).toBe(layer);
    const preview = ui.controller.refresh();
    await ui.controller.diagnose(query, 4);
    await preview;
    expect(ui.api.advisorDiagnose).toHaveBeenCalledTimes(1);
    expect(currentFrame().layer).toBe(layer);
    expect(ui.selection()?.ruleKey).toBe("A18");
    const next = ui.controller.diagnose(query, 4);
    expect(ui.api.advisorDiagnose).toHaveBeenCalledTimes(2);
    expect(ui.selection()).toBeNull();
    expect(rig.canvas.dataset).not.toHaveProperty("advisorHighlight");
    expect(layer.parent).toBeNull();
    await next;
    expect(ui.html()).not.toContain("advisor-clear-highlight");
  });

  it.each(["reset", "dispose"] as const)("%s 同步清理视口与 React 选中状态", async (method) => {
    const ui = await setupAdvisor();
    ui.button("advisor-highlight-A04").onClick();
    const released = watchDisposal();
    ui.controller[method]();
    expect(ui.selection()).toBeNull();
    expect(rig.canvas.dataset).not.toHaveProperty("advisorHighlight");
    released();
  });

  it("返回大厅只清除地图选择，恢复同城时不需要重复诊断", async () => {
    const ui = await setupAdvisor();
    ui.button("advisor-highlight-A18").onClick();
    ui.actions.onClear();
    expect(ui.selection()).toBeNull();
    expect(rig.scene.children).toHaveLength(0);
    expect(ui.html()).not.toContain("advisor-clear-highlight");
    ui.button("advisor-highlight-A04").onClick();
    expect(ui.selection()?.ruleKey).toBe("A04");
    expect(ui.api.advisorDiagnose).toHaveBeenCalledTimes(1);
  });

  it("App 将切城、强制读档、返回大厅和视口 effect 清理接到对应入口", () => {
    // Node 不挂载浏览器 effect。此处只核对入口，回调和真实场景的联动由上面的用例执行。
    const app = readFileSync(new URL("../../apps/desktop/src/App.tsx", import.meta.url), "utf8");
    expect(app).toContain("createAdvisorController(bundle.bridge, setAdvisor, highlightActions.onClear)");
    expect(app).toMatch(/const resetTransientUi = [\s\S]*?advisorController\.reset\(\)/);
    expect(app).toMatch(/if \(frame\.city_epoch !== sync\.cityEpoch\)\s*\{\s*resetTransientUi\(\)/);
    expect(app).toContain("if (force || sync.cityEpoch !== snapshot.city_epoch) resetTransientUi(force)");
    expect(app).toMatch(/onLoadSnapshot: \(snapshot\) => applyFullSnapshot\(snapshot, true\)/);
    expect(app).toMatch(/const returnToLobby = \(\) => \{\s*highlightActions\.onClear\(\)/);
    expect(app).toMatch(/advisorController\.dispose\(\)[\s\S]*?viewportRef\.current\?\.dispose\(\)/);
  });
});
