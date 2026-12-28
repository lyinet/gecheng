import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";
import {
  AlwaysStencilFunc, EqualStencilFunc, KeepStencilOp, ReplaceStencilOp, Scene, ShaderLib,
  type InstancedMesh, type Mesh, type MeshBasicMaterial, type MeshLambertMaterial, type WebGLRenderer,
} from "three";
import {
  CityViewport, ENVIRONMENT_COLORS, landValueOverlayStyle, pollutionOverlayStyle,
  powerOverlayStyle, waterOverlayStyle,
} from "@gecheng/renderer";
import { TILE_COUNT, type OverlayLayer } from "@gecheng/shared-protocol";
import { BUILDINGS_DATA } from "../../apps/desktop/src/build-tools";
import { OverlayControls } from "../../apps/desktop/src/environment-panels";
import { createUtilityOverlayController } from "../../apps/desktop/src/power-ui";
import { UtilityVisuals } from "../../packages/renderer/src/power-visuals";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

function controls(active: OverlayLayer | null): string {
  return renderToStaticMarkup(createElement(OverlayControls, { active, onSelect: vi.fn() }));
}

function activeLegend(layer: OverlayLayer): string {
  const html = controls(layer);
  expect(html.match(/aria-pressed="true"/g)).toHaveLength(1);
  expect(html).toContain(`data-testid="toggle-${layer.replace("_", "-")}-overlay" data-active="true" aria-pressed="true"`);
  expect(html).toContain(`data-testid="overlay-legend" data-layer="${layer}"`);
  return html.slice(html.indexOf('data-testid="overlay-legend"'));
}

describe("热力图左侧窄条", () => {
  it("窄条宽度不超过 48px，旁侧图例不拦截画布点击", () => {
    const css = readFileSync(new URL("../../apps/desktop/src/styles.css", import.meta.url), "utf8");
    const width = Number(css.match(/\.overlay-buttons\s*\{[^}]*?\bwidth:\s*([\d.]+)px/)?.[1]);
    expect(width).toBeGreaterThan(0);
    expect(width).toBeLessThanOrEqual(48);
    expect(css).toMatch(/\.overlay-legend\s*\{[^}]*pointer-events:\s*none/);
  });

  it("四个开关初始均关闭，无图例", () => {
    const html = controls(null);
    expect(html).toContain('data-testid="overlay-strip"');
    expect(html.match(/<button /g)).toHaveLength(4);
    for (const layer of ["power", "water", "pollution", "land-value"]) {
      expect(html).toContain(`data-testid="toggle-${layer}-overlay" data-active="false" aria-pressed="false"`);
    }
    expect(html).not.toContain('data-testid="overlay-legend"');
  });

  it.each([
    ["power", "不在电网", "足额供电", "#00dcc2", "#ffd21a"],
    ["water", "不在管网", "足额供水", "#2196f3", "#0d47a1"],
  ] as const)("%s 图例逐档标出编码、含义和颜色", (layer, none, supplied, main, source) => {
    const html = activeLegend(layer);
    const text = html.replace(/<[^>]*>/g, "");
    for (const step of [`0 ${none}`, "64 容量不足", `192 ${supplied}`, "255 源设施"]) {
      expect(text).toContain(step);
    }
    for (const color of ["#f1f2f4", "#ff411c", main, source]) expect(html).toContain(color);
  });

  it.each(["pollution", "land_value"] as const)("%s 保留原有色带和三处刻度", (layer) => {
    const html = activeLegend(layer);
    expect(html).toContain(ENVIRONMENT_COLORS[layer].join(", "));
    expect(html).toContain(layer === "pollution" ? "污染轻 0" : "地价低 0");
    expect(html).toContain(">50<");
    expect(html).toContain(layer === "pollution" ? "100 污染重" : "100 地价高");
  });
});

it("所有成品建筑共享白模开关，保留各桶的网格、几何和实例矩阵", () => {
  const buckets = new Map<string, { mesh: InstancedMesh; material: MeshLambertMaterial }>();
  const heatmapUniform = { value: 0 };
  const viewport: CityViewport = Object.assign(Object.create(CityViewport.prototype), {
    scene: new Scene(), buildingBuckets: buckets, heatmapUniform,
  });
  viewport["initBuildingBuckets"](BUILDINGS_DATA.buildings);
  expect([...buckets.keys()]).toEqual(expect.arrayContaining([
    "res_lv1", "com_lv1", "ind_lv1", "power_coal_s", "water_tower_s", "park_small",
  ]));
  const before = [...buckets].map(([id, { mesh, material }]) => {
    const shader = { ...ShaderLib.lambert, uniforms: {} } as Parameters<typeof material.onBeforeCompile>[0];
    material.onBeforeCompile(shader, {} as WebGLRenderer);
    expect(shader.uniforms.uHeatmap).toBe(heatmapUniform);
    expect(shader.uniforms.uHeatmapWhite!.value.getHex()).toBe(0xf2f2f0);
    expect(shader.vertexShader).toContain("mix(transformed.y, transformed.y * 0.35, uHeatmap)");
    expect(shader.fragmentShader).toContain("if (uHeatmap > 0.5)");
    expect(shader.fragmentShader).toContain("float faceLight = max(dot(normal, vec3(");
    expect(shader.fragmentShader).toContain("outgoingLight = uHeatmapWhite * (0.82 + 0.18 * faceLight);");
    expect(material).toMatchObject({
      transparent: false, opacity: 1, stencilWrite: true, stencilFunc: AlwaysStencilFunc,
      stencilRef: 1, stencilZPass: ReplaceStencilOp,
    });
    return {
      id, mesh, material, geometry: mesh.geometry, matrix: mesh.instanceMatrix,
      version: mesh.instanceMatrix.version, uniform: shader.uniforms.uHeatmap!,
    };
  });
  for (const enabled of [true, false]) {
    viewport.setHeatmapMode(enabled);
    expect(buckets.size).toBe(before.length);
    for (const original of before) {
      const { mesh, material } = buckets.get(original.id)!;
      expect(original.uniform.value).toBe(enabled ? 1 : 0);
      expect(mesh).toBe(original.mesh);
      expect(mesh.geometry).toBe(original.geometry);
      expect(mesh.material).toBe(original.material);
      expect(material).toMatchObject({ transparent: false, opacity: 1 });
      expect(mesh.instanceMatrix).toBe(original.matrix);
      expect(mesh.instanceMatrix.version).toBe(original.version);
    }
  }
});

describe("热力图地面着色", () => {
  it.each([
    ["power", powerOverlayStyle],
    ["water", waterOverlayStyle],
    ["pollution", pollutionOverlayStyle],
    ["land_value", landValueOverlayStyle],
  ] as const)("%s 按编码查色并跳过建筑，清空纹理不关闭白模", (layer, styleFor) => {
    const scene = new Scene();
    const heatmapUniform = { value: 0 };
    const viewport: CityViewport = Object.assign(Object.create(CityViewport.prototype), {
      heatmapUniform, utilityVisuals: new UtilityVisuals(scene, () => 1),
    });
    const samples = [0, 64, 127, 192, 255];
    const cells = new Uint8Array(TILE_COUNT);
    cells.set(samples);
    viewport.setHeatmapMode(true);
    viewport.setOverlay(layer, cells);
    const material = (scene.children[0] as Mesh).material as MeshBasicMaterial;
    expect(material).toMatchObject({
      stencilWrite: true, stencilFunc: EqualStencilFunc, stencilRef: 0,
      stencilFail: KeepStencilOp, stencilZFail: KeepStencilOp, stencilZPass: KeepStencilOp,
    });
    const pixels = material.map!.image.data as Uint8Array;
    expect([...pixels.slice(0, samples.length * 4)]).toEqual(samples.flatMap((value) => {
      const style = styleFor(value);
      if (!style) return [0, 0, 0, 0];
      const { color, opacity } = style;
      return [color >> 16, (color >> 8) & 255, color & 255, Math.round(opacity * 255)];
    }));
    viewport.setOverlay(layer, null);
    expect(scene.children).toHaveLength(0);
    expect(heatmapUniform.value).toBe(1);
  });
});

describe("热力图选择与城市纪元", () => {
  it("切层清除旧纹理，拒绝异城响应，纪元重置保留选择直到主动关闭", async () => {
    let city = 1;
    const getOverlay = vi.fn(async (_layer: OverlayLayer) => ({
      city_epoch: city, state_seq: 1, cells: new Uint8Array(TILE_COUNT),
    }));
    const events: [OverlayLayer, boolean][] = [];
    const controller = createUtilityOverlayController({ getOverlay }, (layer, cells) => {
      events.push([layer, cells !== null]);
    });
    await controller.sync({ city_epoch: 1, overlay_rev: 0 });
    await controller.select("power");
    city = 2;
    const pending = controller.select("water");
    expect(controller.activeLayer).toBe("water");
    expect(events).toEqual([["power", true], ["power", false]]);
    await pending;
    expect(events).toHaveLength(2);

    controller.reset();
    expect(controller.activeLayer).toBe("water");
    await controller.sync({ city_epoch: 2, overlay_rev: 0 });
    expect(events.slice(2)).toEqual([["water", false], ["water", true]]);
    controller.select(null);
    expect(controller.activeLayer).toBeNull();
    await controller.sync({ city_epoch: 2, overlay_rev: 1 });
    expect(events.slice(4)).toEqual([["water", false]]);
    expect(getOverlay.mock.calls).toEqual([["power"], ["water"], ["water"]]);
  });

  it("未选择图层时读档不查询也不发布，带选择读档只清除一次", async () => {
    const getOverlay = vi.fn(async () => ({
      city_epoch: 2, state_seq: 1, cells: new Uint8Array(TILE_COUNT),
    }));
    const publish = vi.fn();
    const controller = createUtilityOverlayController({ getOverlay }, publish);
    const load = async (city_epoch: number) => {
      controller.select(null);
      controller.reset();
      await controller.sync({ city_epoch, overlay_rev: 0 });
    };
    await controller.sync({ city_epoch: 1, overlay_rev: 0 });
    await load(2);
    expect(getOverlay).not.toHaveBeenCalled();
    expect(publish).not.toHaveBeenCalled();

    await controller.select("pollution");
    expect(publish).toHaveBeenCalledTimes(1);
    await load(3);
    expect(controller.activeLayer).toBeNull();
    expect(getOverlay).toHaveBeenCalledTimes(1);
    expect(publish).toHaveBeenCalledTimes(2);
    expect(publish).toHaveBeenLastCalledWith("pollution", null);
  });
});
