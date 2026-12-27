import { afterEach, describe, expect, it, vi } from "vitest";
import { OrthographicCamera, Scene, Vector3, type Mesh, type MeshBasicMaterial, type Points, type PointsMaterial } from "three";
import { collectOutageIcons, waterOverlayStyle } from "@gecheng/renderer";
import {
  TILE_COUNT,
  TILE_FLAG_NO_POWER,
  TILE_FLAG_NO_WATER,
  type OverlayLayer,
  type OverlaySnapshot,
  type TileSnapshot,
} from "@gecheng/shared-protocol";
import { createPowerOverlayController, createUtilityOverlayController } from "../../apps/desktop/src/power-ui";
import { UtilityVisuals } from "../../packages/renderer/src/power-visuals";

const frame = (overlay_rev: number, city_epoch = 1) => ({ city_epoch, overlay_rev });
const overlay = (city_epoch = 1): OverlaySnapshot => ({ city_epoch, state_seq: 5, cells: new Uint8Array(TILE_COUNT) });

function setup() {
  const pending: { resolve(value: OverlaySnapshot): void; reject(reason: Error): void }[] = [];
  const getOverlay = vi.fn((_layer: OverlayLayer) =>
    new Promise<OverlaySnapshot>((resolve, reject) => pending.push({ resolve, reject })));
  const publish = vi.fn<(layer: OverlayLayer, cells: Uint8Array | null) => void>();
  const controller = createUtilityOverlayController({ getOverlay }, publish);
  return { controller, pending, getOverlay, publish };
}

describe("供水与电力图层共用开关", () => {
  it("旧电力包装保持同步关闭、禁用时同步版本及重置和换城的清空通知", async () => {
    const getOverlay = vi.fn(async () => overlay());
    const publish = vi.fn();
    const legacy = createPowerOverlayController({ getOverlay }, publish);
    expect(legacy.sync(frame(0))).toBeUndefined();
    expect(legacy.sync(frame(0, 2))).toBeUndefined();
    expect(publish.mock.calls).toEqual([[null]]);
    legacy.reset();
    expect(publish.mock.calls).toEqual([[null], [null]]);
    expect(getOverlay).not.toHaveBeenCalled();
    legacy.sync(frame(1));
    await legacy.setEnabled(true);
    expect(publish).toHaveBeenCalledWith(expect.any(Uint8Array));
    publish.mockImplementationOnce(() => expect(legacy.enabled).toBe(false));
    expect(legacy.setEnabled(false)).toBeUndefined();
    expect(legacy.setEnabled(false)).toBeUndefined();
    expect(publish).toHaveBeenLastCalledWith(null);
    expect(publish).toHaveBeenCalledTimes(4);
    expect(getOverlay.mock.calls).toEqual([["power"]]);
  });

  it("重同步中快速切换只清空旧图层，快照版本未变时也只拉最终选择一次", async () => {
    const { controller, pending, getOverlay, publish } = setup();
    controller.reset();
    controller.select(null);
    expect(publish).not.toHaveBeenCalled();
    controller.sync(frame(1));
    const old = controller.select("power");
    const waiting = { deferUntilSnapshot: true };
    controller.select("water", waiting);
    controller.select("power", waiting);
    controller.select(null, waiting);
    controller.select("water", waiting);
    expect(controller.activeLayer).toBe("water");
    expect(getOverlay.mock.calls).toEqual([["power"]]);
    pending[0]!.resolve(overlay());
    await old;
    expect(publish.mock.calls).toEqual([["power", null], ["water", null], ["power", null]]);
    const fresh = controller.sync(frame(1));
    controller.sync(frame(1));
    expect(getOverlay.mock.calls).toEqual([["power"], ["water"]]);
    const data = overlay();
    pending[1]!.resolve(data);
    await fresh;
    expect(publish.mock.lastCall?.[1]).toBe(data.cells);
  });

  it("关闭时只记版本，开启和版本变化各请求一次，重复帧和在途请求均去重", async () => {
    const { controller, pending, getOverlay, publish } = setup();
    controller.sync(frame(0));
    controller.sync(frame(1));
    expect(controller.activeLayer).toBeNull();
    expect(getOverlay).not.toHaveBeenCalled();
    const first = controller.select("water");
    controller.select("water");
    controller.sync(frame(1));
    expect(controller.activeLayer).toBe("water");
    expect(getOverlay.mock.calls).toEqual([["water"]]);
    const data = overlay();
    pending[0]!.resolve(data);
    await first;
    expect(publish.mock.lastCall?.[1]).toBe(data.cells);
    controller.sync(frame(1));
    const next = controller.sync(frame(2));
    controller.sync(frame(2));
    expect(getOverlay.mock.calls).toEqual([["water"], ["water"]]);
    controller.select(null);
    pending[1]!.resolve(overlay());
    await next;
    controller.sync(frame(3));
    expect(getOverlay).toHaveBeenCalledTimes(2);
    expect(publish.mock.calls).toEqual([["water", data.cells], ["water", null]]);
  });

  it("水电双向切换立即清空，切回后上一次的响应及过时失败都不能覆盖当前图层", async () => {
    const { controller, pending, getOverlay, publish } = setup();
    controller.sync(frame(0));
    const oldWater = controller.select("water");
    const power = controller.select("power");
    expect(publish.mock.calls).toEqual([["water", null]]);
    expect(controller.activeLayer).toBe("power");
    const water = controller.select("water");
    expect(publish).toHaveBeenLastCalledWith("power", null);
    const current = controller.sync(frame(1));
    const data = overlay();
    pending[3]!.resolve(data);
    await current;
    pending[2]!.resolve(overlay());
    await water;
    pending[1]!.reject(new Error("电力查询迟到"));
    await power;
    pending[0]!.resolve(overlay());
    await oldWater;
    expect(getOverlay.mock.calls).toEqual([["water"], ["power"], ["water"], ["water"]]);
    expect(publish).toHaveBeenCalledTimes(3);
    expect(publish.mock.lastCall?.[0]).toBe("water");
    expect(publish.mock.lastCall?.[1]).toBe(data.cells);
  });

  it("等快照确认纪元，拒绝跨城响应，重置和直接换城均清除旧色并按相同版本重拉", async () => {
    const { controller, pending, getOverlay, publish } = setup();
    controller.select("water");
    expect(getOverlay).not.toHaveBeenCalled();
    const wrongCity = controller.sync(frame(0));
    pending[0]!.resolve(overlay(2));
    await wrongCity;
    expect(publish).not.toHaveBeenCalled();
    const old = controller.sync(frame(1));
    controller.reset();
    expect(publish).toHaveBeenLastCalledWith("water", null);
    expect(controller.activeLayer).toBe("water");
    const next = controller.sync(frame(1, 2));
    const data = overlay(2);
    pending[2]!.resolve(data);
    await next;
    pending[1]!.resolve(overlay());
    await old;
    expect(publish.mock.lastCall?.[1]).toBe(data.cells);
    const changed = controller.sync(frame(1, 3));
    expect(publish).toHaveBeenLastCalledWith("water", null);
    expect(getOverlay).toHaveBeenCalledTimes(4);
    const latest = overlay(3);
    pending[3]!.resolve(latest);
    await changed;
    expect(publish.mock.lastCall?.[1]).toBe(latest.cells);
  });

  it("当前查询失败移除旧着色，同版本不重试，重新开启可恢复", async () => {
    const { controller, pending, getOverlay, publish } = setup();
    controller.sync(frame(0));
    const first = controller.select("water");
    pending[0]!.resolve(overlay());
    await first;
    const failed = controller.sync(frame(1));
    pending[1]!.reject(new Error("查询失败"));
    await failed;
    expect(publish).toHaveBeenLastCalledWith("water", null);
    controller.sync(frame(1));
    expect(getOverlay).toHaveBeenCalledTimes(2);
    controller.select(null);
    const reopened = controller.select("water");
    const data = overlay();
    pending[2]!.resolve(data);
    await reopened;
    expect(publish.mock.lastCall?.[1]).toBe(data.cells);
  });
});

function watchDisposals(object: Mesh | Points) {
  const material = object.material as MeshBasicMaterial | PointsMaterial;
  return [
    vi.spyOn(object, "removeFromParent"),
    ...[object.geometry, material, material.map!].map((resource) => vi.spyOn(resource, "dispose")),
  ];
}

describe("供水图层纹理", () => {
  it("空格及保留值透明，容量不足橙红、供水蓝、水塔深蓝，沿用电力的方向和透明度", () => {
    expect(waterOverlayStyle(0)).toBeNull();
    expect(waterOverlayStyle(193)).toBeNull();
    expect(waterOverlayStyle(64)).toEqual({ color: 0xff411c, opacity: 0.72 });
    expect(waterOverlayStyle(192)).toEqual({ color: 0x2196f3, opacity: 0.56 });
    expect(waterOverlayStyle(255)).toEqual({ color: 0x0d47a1, opacity: 0.86 });
    const scene = new Scene();
    const visuals = new UtilityVisuals(scene, () => 1);
    const cells = new Uint8Array(TILE_COUNT);
    cells.set([0, 64, 192, 255]);
    visuals.setOverlay(cells, "water");
    const mesh = scene.children[0] as Mesh;
    const material = mesh.material as MeshBasicMaterial;
    expect(mesh.rotation.x).toBe(-Math.PI / 2);
    expect(mesh.renderOrder).toBe(-1);
    expect(material).toMatchObject({ transparent: true, alphaTest: 0.01, depthTest: false, depthWrite: false });
    expect(material.map!.flipY).toBe(true);
    const pixels = material.map!.image.data as Uint8Array;
    expect([...pixels.slice(0, 16)]).toEqual([
      0, 0, 0, 0, 255, 65, 28, 184, 33, 150, 243, 143, 13, 71, 161, 219,
    ]);
    visuals.setOverlay(cells.fill(0), "water");
    expect(scene.children[0]).toBe(mesh);
    expect(pixels.every((value) => value === 0)).toBe(true);
    visuals.dispose();
  });

  it("双向切换只留一个网格，关闭、清场和销毁均只释放一次几何、材质和纹理", () => {
    const scene = new Scene();
    const visuals = new UtilityVisuals(scene, () => 1);
    const cells = new Uint8Array(TILE_COUNT);
    const disposals = [];
    for (const layer of ["water", "power", "water"] as const) {
      visuals.setOverlay(cells, layer);
      expect(scene.children).toHaveLength(1);
      for (const dispose of disposals) expect(dispose).toHaveBeenCalledTimes(1);
      disposals.push(...watchDisposals(scene.children[0] as Mesh));
    }
    visuals.setOverlay(null, "water");
    visuals.setOverlay(null, "water");
    expect(scene.children).toHaveLength(0);
    visuals.setOverlay(cells, "water");
    disposals.push(...watchDisposals(scene.children[0] as Mesh));
    visuals.applyTiles([], true);
    expect(scene.children).toHaveLength(0);
    visuals.setOverlay(cells, "water");
    disposals.push(...watchDisposals(scene.children[0] as Mesh));
    visuals.dispose();
    visuals.dispose();
    expect(scene.children).toHaveLength(0);
    for (const dispose of disposals) expect(dispose).toHaveBeenCalledTimes(1);
  });
});

function building(index: number, building_id: number | null, flags: number = TILE_FLAG_NO_WATER): TileSnapshot {
  return {
    index, building_id, flags, occupancy: "building", terrain: "plain", zone: null, def_id: "res_lv1",
    level: 1, is_anchor: index === 65, road_mask: 0, rotation: 0,
  };
}

function setupIcons() {
  const ctx = { beginPath() {}, arc() {}, fill() {}, stroke() {} };
  vi.stubGlobal("document", { createElement: () => ({ getContext: () => ctx }) });
  vi.stubGlobal("Path2D", class {});
  const scene = new Scene();
  const visuals = new UtilityVisuals(scene, (id) => id === "res_lv1" ? 3 : 1);
  const points = (layer: OverlayLayer) => scene.getObjectByName(`${layer}-outage`) as Points;
  const position = (layer: OverlayLayer) => new Vector3().fromBufferAttribute(points(layer).geometry.getAttribute("position"), 0);
  return { scene, visuals, points, position };
}

describe("缺水图标", () => {
  afterEach(() => { vi.unstubAllGlobals(); });

  it("只认建筑缺水位，部分格缺水仍按整栋居中，零 ID 和无 ID 的独立格不混淆", () => {
    expect(collectOutageIcons([building(0, null), building(1, 0)], "water")).toEqual([
      { x: 0.5, z: 0.5, defId: "res_lv1" }, { x: 1.5, z: 0.5, defId: "res_lv1" },
    ]);
    const tiles = [65, 66, 129, 130].map((index) => building(index, 0));
    const centered = [{ x: 2, z: 2, defId: "res_lv1" }];
    expect(collectOutageIcons(tiles, "water")).toEqual(centered);
    expect(collectOutageIcons(tiles.map((t) => t.index === 130 ? t : { ...t, flags: 0 }), "water")).toEqual(centered);
    expect(collectOutageIcons([
      building(65, 1, 0), building(66, 2, TILE_FLAG_NO_POWER), { ...building(67, 3), occupancy: "road" },
    ], "water")).toEqual([]);
    expect(collectOutageIcons([building(65, null), building(66, null), building(67, 65)], "water"))
      .toEqual([1.5, 2.5, 3.5].map((x) => ({ x, z: 1.5, defId: "res_lv1" })));
  });

  it("首次绘制前按相机比例分开同格的两种告警", () => {
    const { visuals, position } = setupIcons();
    visuals.applyTiles([building(0, 0, TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER)], true);
    visuals.animate(0, 0.05);
    expect(position("power").distanceTo(position("water")) / 0.05).toBeCloseTo(24);
    visuals.dispose();
  });

  it("不同格的双告警共用屋顶中心，缩放时保持并排，单独出现时都回到原位", () => {
    const { scene, visuals, points, position } = setupIcons();
    const tiles = [65, 66, 129, 130].map((index) => building(index, 5, index === 65 ? TILE_FLAG_NO_POWER : 0));
    visuals.applyTiles(tiles, true);
    visuals.animate(0, 0.05);
    const center = position("power");
    expect([center.x, center.z]).toEqual([2, 2]);
    expect(center.y).toBeCloseTo(3.65);
    visuals.applyTiles([building(130, 5)], false);
    expect(scene.children).toHaveLength(2);
    const camera = new OrthographicCamera(-20, 20, 20, -20);
    camera.position.set(40, 42, 40);
    camera.lookAt(0, 0, 0);
    camera.updateMatrixWorld();
    for (const zoom of [1, 0.5, 2]) {
      camera.zoom = zoom;
      camera.updateProjectionMatrix();
      visuals.animate(0, 40 / (800 * zoom));
      const left = position("power").project(camera);
      const right = position("water").project(camera);
      expect((right.x - left.x) * 400).toBeCloseTo(24);
      expect(left.y).toBeCloseTo(right.y);
      expect((left.x + right.x) / 2).toBeCloseTo(center.clone().project(camera).x);
      expect(position("water").y).toBe(center.y);
    }
    visuals.applyTiles([building(65, 5, 0)], false);
    expect(position("water")).toEqual(center);
    visuals.applyTiles([building(130, 5, TILE_FLAG_NO_POWER)], false);
    expect(position("power")).toEqual(center);
    visuals.applyTiles([building(130, 5, TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER)], false);
    expect(position("water").x).toBeGreaterThan(position("power").x);
    expect(points("water").geometry.drawRange.count).toBe(1);
    visuals.dispose();
  });

  it("多栋缺水只用一批闪烁点，替换、拆除、全量快照和重复销毁均正确清场", () => {
    const { scene, visuals, points } = setupIcons();
    const both = TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER;
    visuals.applyTiles([building(65, 1, both), building(66, 2), building(67, 3)], true);
    const water = points("water");
    expect(scene.children).toHaveLength(2);
    expect(water.geometry.drawRange.count).toBe(3);
    const material = water.material as PointsMaterial;
    expect(material).toMatchObject({ size: 22, sizeAttenuation: false, depthTest: false, transparent: true });
    visuals.animate(0);
    const peak = material.opacity;
    visuals.animate(600);
    expect(material.opacity).toBeLessThan(peak);
    const disposals = [...watchDisposals(water), ...watchDisposals(points("power"))];
    visuals.applyTiles([building(65, 4, 0), { ...building(66, null), occupancy: "empty" }], false);
    expect(water.geometry.drawRange.count).toBe(1);
    expect(scene.children).toHaveLength(1);
    visuals.applyTiles([{ ...building(67, null), occupancy: "empty" }], false);
    expect(scene.children).toHaveLength(0);
    for (const dispose of disposals) expect(dispose).toHaveBeenCalledTimes(1);
    visuals.applyTiles([building(65, 5)], false);
    disposals.push(...watchDisposals(points("water")));
    visuals.applyTiles([building(66, 6, 0)], true);
    expect(scene.children).toHaveLength(0);
    visuals.applyTiles([building(67, 7, both)], true);
    disposals.push(...watchDisposals(points("power")), ...watchDisposals(points("water")));
    visuals.dispose();
    visuals.dispose();
    expect(scene.children).toHaveLength(0);
    for (const dispose of disposals) expect(dispose).toHaveBeenCalledTimes(1);
  });
});
