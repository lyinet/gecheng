import { createRequire } from "node:module";
import { OrthographicCamera, Vector3 } from "three";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MAP_HEIGHT, MAP_WIDTH, TILE_COUNT, type ConditionAlert } from "@gecheng/shared-protocol";
import { AlertStrip } from "../../apps/desktop/src/alerts-panel";
import { IsometricCameraController } from "../../packages/renderer/src/camera-controller";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { Children, createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

const cases: Array<ConditionAlert & { name: string }> = [
  { kind: "power_outage", name: "缺电", affected_count: 2, target_index: 0 },
  { kind: "water_shortage", name: "缺水", affected_count: 1, target_index: 81 },
  { kind: "fiscal_deficit", name: "财政赤字", affected_count: 0, target_index: null },
  { kind: "residential_pollution", name: "住宅重污染", affected_count: 3, target_index: 156 },
  { kind: "high_unemployment", name: "高失业", affected_count: 0, target_index: null },
  { kind: "abandoned", name: "荒废", affected_count: 4, target_index: TILE_COUNT - 1 },
];

describe("条件预警条（sim-rules §15）", () => {
  function render(alerts: ConditionAlert[]): string {
    return renderToStaticMarkup(createElement(AlertStrip, {
      alerts, onFocusTile: vi.fn(), onOpenFinance: vi.fn(),
    }));
  }

  it("空列表不占用画布", () => {
    expect(render([])).toBe("");
  });

  it.each(cases)("$kind 显示「$name」及对应的栋数或全市状态", ({ name, ...alert }) => {
    const html = render([alert]);
    expect(html).toContain('data-testid="alert-strip"');
    expect(html).toContain(`data-testid="alert-item-${alert.kind}"`);
    expect(html).toContain(`>${name}</strong>`);
    if (alert.target_index !== null) {
      expect(html).toContain(`data-testid="alert-count-${alert.kind}">${alert.affected_count} 栋`);
    } else {
      expect(html).not.toContain("0 栋");
      expect(html).toContain(alert.kind === "fiscal_deficit" ? "预警中" : "超过 18%");
    }
    if (alert.kind === "high_unemployment") {
      expect(html).not.toContain("<button");
    } else {
      expect(html).toContain(`data-testid="alert-locate-${alert.kind}"`);
      expect(html).toContain(">定位</button>");
    }
  });

  it("缺少锚点的建筑预警不提供定位", () => {
    expect(render([{ kind: "abandoned", affected_count: 1, target_index: null }])).not.toContain("<button");
  });

  it("各定位按钮分别传入自己的锚点，财政赤字只打开抽屉", () => {
    const onFocusTile = vi.fn();
    const onOpenFinance = vi.fn();
    const strip = AlertStrip({ alerts: cases, onFocusTile, onOpenFinance });
    // Node 环境没有 DOM，直接调用这组按钮实际绑定的点击处理函数。
    const actions = new Map<string, () => void>();
    for (const row of Children.toArray(strip!.props.children)) {
      for (const child of Children.toArray(row.props.children)) {
        if (child.type === "button") actions.set(child.props["data-testid"], child.props.onClick);
      }
    }
    for (const alert of cases) {
      if (alert.target_index === null) continue;
      actions.get(`alert-locate-${alert.kind}`)!();
      expect(onFocusTile).toHaveBeenLastCalledWith(alert.target_index);
    }
    expect(onOpenFinance).not.toHaveBeenCalled();
    actions.get("alert-locate-fiscal_deficit")!();
    expect(onOpenFinance).toHaveBeenCalledTimes(1);
    expect(onFocusTile).toHaveBeenCalledTimes(4);
  });
});

describe("IsometricCameraController.focusTile", () => {
  let camera: OrthographicCamera;
  let canvas: HTMLElement;
  let controller: IsometricCameraController;

  beforeEach(() => {
    vi.stubGlobal("window", new EventTarget());
    canvas = Object.assign(new EventTarget(), { clientWidth: 1024, clientHeight: 640 }) as HTMLElement;
    camera = new OrthographicCamera();
    controller = new IsometricCameraController({
      camera, domElement: canvas, instantTransitions: true, getMode: () => "inspect",
    });
  });

  afterEach(() => {
    controller.dispose();
    vi.unstubAllGlobals();
  });

  function expectCentered(x: number, z: number) {
    const projected = new Vector3(x, 0, z).project(camera);
    expect(projected.x).toBeCloseTo(0, 8);
    expect(projected.y).toBeCloseTo(0, 8);
  }

  it("按行主序把地面格心投影到画布中心，包括两个边角", () => {
    controller.focusTile(0);
    expectCentered(0.5, 0.5);
    controller.focusTile(7 * MAP_WIDTH + 23);
    expectCentered(23.5, 7.5);
    controller.focusTile(TILE_COUNT - 1);
    expectCentered(MAP_WIDTH - 0.5, MAP_HEIGHT - 0.5);
  });

  it("非法下标不移动镜头，也不留下待执行的平移", () => {
    controller.focusTile(12);
    const position = camera.position.clone();
    for (const index of [-1, TILE_COUNT, 3.5, NaN, Infinity]) {
      controller.focusTile(index);
      expect(controller.update(1 / 60)).toBe(false);
      expect(camera.position.equals(position)).toBe(true);
    }
  });

  it("定位保留滚轮缩放，回正恢复默认缩放和地图中心", () => {
    const initial = camera.projectionMatrix.clone();
    canvas.dispatchEvent(Object.assign(new Event("wheel", { cancelable: true }), { deltaY: -200 }));
    const zoomed = camera.projectionMatrix.clone();
    expect(zoomed.equals(initial)).toBe(false);
    controller.focusTile(MAP_WIDTH + 9);
    expectCentered(9.5, 1.5);
    expect(camera.projectionMatrix.equals(zoomed)).toBe(true);
    controller.resetView();
    expectCentered(MAP_WIDTH / 2, MAP_HEIGHT / 2);
    expect(camera.projectionMatrix.equals(initial)).toBe(true);
  });

  it("开启缓动时逐帧移向目标", () => {
    controller.setInstantTransitions(false);
    controller.focusTile(0);
    expectCentered(MAP_WIDTH / 2, MAP_HEIGHT / 2);
    const start = camera.position.x;
    controller.update(1 / 60);
    const first = camera.position.x;
    expect(first).toBeLessThan(start);
    for (let i = 0; i < 90; i += 1) controller.update(1 / 60);
    expect(camera.position.x).toBeLessThan(first);
    expectCentered(0.5, 0.5);
  });
});
