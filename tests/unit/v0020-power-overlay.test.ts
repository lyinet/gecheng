import { describe, expect, it, vi } from "vitest";
import { Scene, type Mesh, type MeshBasicMaterial, type Points, type PointsMaterial } from "three";
import { collectOutageIcons, powerOverlayStyle } from "@gecheng/renderer";
import {
  TILE_COUNT,
  TILE_FLAG_NO_POWER,
  TILE_FLAG_NO_WATER,
  type PowerOverlay,
  type TileSnapshot,
} from "@gecheng/shared-protocol";
import { createPowerOverlayController } from "../../apps/desktop/src/power-ui";
import { PowerVisuals } from "../../packages/renderer/src/power-visuals";

const frame = (overlay_rev: number, city_epoch = 1) => ({ city_epoch, overlay_rev });
const overlay = (city_epoch = 1): PowerOverlay => ({
  city_epoch, state_seq: 5, cells: new Uint8Array(TILE_COUNT),
});

function setup() {
  const pending: ((result: PowerOverlay) => void)[] = [];
  const getOverlay = vi.fn(() => new Promise<PowerOverlay>((resolve) => pending.push(resolve)));
  const publish = vi.fn<(cells: Uint8Array | null) => void>();
  const controller = createPowerOverlayController({ getOverlay }, publish);
  return { controller, getOverlay, publish, pending };
}

describe("电力图层控制器", () => {
  it("关闭时只记版本，开启与版本变化各拉一次，在途、完成后均去重", async () => {
    const { controller, getOverlay, publish, pending } = setup();
    expect(controller.enabled).toBe(false);
    controller.sync(frame(0));
    controller.sync(frame(1));
    expect(getOverlay).not.toHaveBeenCalled();
    const first = controller.setEnabled(true);
    expect(controller.enabled).toBe(true);
    controller.sync(frame(1));
    controller.setEnabled(true);
    expect(getOverlay.mock.calls).toEqual([["power"]]);
    const data = overlay();
    pending[0]!(data);
    await first;
    expect(publish.mock.lastCall?.[0]).toBe(data.cells);
    controller.sync(frame(1));
    expect(getOverlay).toHaveBeenCalledTimes(1);
    const next = controller.sync(frame(2));
    controller.sync(frame(2));
    pending[1]!(overlay());
    await next;
    expect(getOverlay).toHaveBeenCalledTimes(2);

    controller.setEnabled(false);
    expect(controller.enabled).toBe(false);
    expect(publish).toHaveBeenLastCalledWith(null);
    controller.sync(frame(3));
    expect(getOverlay).toHaveBeenCalledTimes(2);
    const reopened = controller.setEnabled(true);
    expect(getOverlay).toHaveBeenCalledTimes(3);
    pending[2]!(overlay());
    await reopened;
  });

  it("后发先至、关闭后迟到和关闭再开启前的旧请求均不能回写", async () => {
    const { controller, publish, pending } = setup();
    controller.sync(frame(0));
    const old = controller.setEnabled(true);
    const current = controller.sync(frame(1));
    const data = overlay();
    pending[1]!(data);
    await current;
    pending[0]!(overlay());
    await old;
    expect(publish).toHaveBeenCalledTimes(1);
    expect(publish.mock.lastCall?.[0]).toBe(data.cells);

    const beforeClose = controller.sync(frame(2));
    const beforeReopen = controller.sync(frame(3));
    controller.setEnabled(false);
    pending[2]!(overlay());
    await beforeClose;
    const reopened = controller.setEnabled(true);
    pending[3]!(overlay());
    await beforeReopen;
    expect(publish).toHaveBeenCalledTimes(2);
    expect(publish).toHaveBeenLastCalledWith(null);
    pending[4]!(data);
    await reopened;
    expect(publish.mock.lastCall?.[0]).toBe(data.cells);
  });

  it("等首个快照再拉取，拒绝错误纪元，重置时清空并作废在途请求", async () => {
    const { controller, publish, pending, getOverlay } = setup();
    controller.setEnabled(true);
    expect(getOverlay).not.toHaveBeenCalled();
    const wrongCity = controller.sync(frame(0));
    pending[0]!(overlay(2));
    await wrongCity;
    expect(publish).not.toHaveBeenCalled();

    const old = controller.sync(frame(1));
    controller.reset();
    expect(controller.enabled).toBe(true);
    expect(publish).toHaveBeenLastCalledWith(null);
    const next = controller.sync(frame(1, 2));
    const data = overlay(2);
    pending[2]!(data);
    await next;
    pending[1]!(overlay());
    await old;
    expect(publish.mock.lastCall?.[0]).toBe(data.cells);
    const switched = controller.sync(frame(1, 3));
    expect(publish).toHaveBeenLastCalledWith(null);
    expect(getOverlay).toHaveBeenCalledTimes(4);
    pending[3]!(overlay(3));
    await switched;
  });

  it("过时的查询失败不能清空新图层，当前查询失败不按帧重试", async () => {
    const getOverlay = vi.fn<() => Promise<PowerOverlay>>()
      .mockRejectedValueOnce(new Error("过时"))
      .mockResolvedValueOnce(overlay())
      .mockRejectedValueOnce(new Error("不可用"));
    const publish = vi.fn();
    const controller = createPowerOverlayController({ getOverlay }, publish);
    controller.sync(frame(0));
    const first = controller.setEnabled(true);
    const next = controller.sync(frame(1));
    await first;
    await next;
    expect(publish).toHaveBeenCalledTimes(1);
    expect(publish).toHaveBeenCalledWith(expect.any(Uint8Array));
    await controller.sync(frame(2));
    expect(publish).toHaveBeenLastCalledWith(null);
    controller.sync(frame(2));
    expect(getOverlay).toHaveBeenCalledTimes(3);
  });
});

function watchDisposals(object: Mesh | Points) {
  const material = object.material as MeshBasicMaterial | PointsMaterial;
  return [object.geometry, material, material.map!].map((resource) => vi.spyOn(resource, "dispose"));
}

describe("电力着色", () => {
  it("按协议离散取色，空格与未知值透明", () => {
    expect(powerOverlayStyle(0)).toBeNull();
    expect(powerOverlayStyle(63)).toBeNull();
    expect(powerOverlayStyle(64)).toEqual({ color: 0xff411c, opacity: 0.72 });
    expect(powerOverlayStyle(192)).toEqual({ color: 0x00dcc2, opacity: 0.56 });
    expect(powerOverlayStyle(255)).toEqual({ color: 0xffd21a, opacity: 0.86 });
  });

  it("刷新原位改写纹理并擦除旧格，关闭时从场景移除且只释放一次", () => {
    const scene = new Scene();
    const visuals = new PowerVisuals(scene, () => 1);
    const cells = new Uint8Array(TILE_COUNT);
    cells.set([0, 64, 192, 255]);
    visuals.setOverlay(cells);
    const mesh = scene.children[0] as Mesh;
    const material = mesh.material as MeshBasicMaterial;
    const texture = material.map!;
    const disposals = watchDisposals(mesh);
    const pixels = texture.image.data as Uint8Array;
    expect([...pixels.slice(0, 16)]).toEqual([
      0, 0, 0, 0, 255, 65, 28, 184, 0, 220, 194, 143, 255, 210, 26, 219,
    ]);
    visuals.setOverlay(cells.fill(0));
    expect(pixels.every((value) => value === 0)).toBe(true);
    expect(scene.children).toHaveLength(1);
    visuals.setOverlay(null);
    expect(scene.children).toHaveLength(0);
    visuals.setOverlay(cells);
    disposals.push(...watchDisposals(scene.children[0] as Mesh));
    visuals.setOverlay(null);
    visuals.setOverlay(null);
    visuals.setOverlay(cells);
    disposals.push(...watchDisposals(scene.children[0] as Mesh));
    visuals.dispose();
    expect(scene.children).toHaveLength(0);
    for (const dispose of disposals) expect(dispose).toHaveBeenCalledTimes(1);
  });
});

function building(index: number, building_id: number | null, flags: number = TILE_FLAG_NO_POWER): TileSnapshot {
  return {
    index, occupancy: "building", terrain: "plain", zone: null, def_id: "res_lv1", level: 1,
    building_id, is_anchor: index === 65, flags, road_mask: 0, rotation: 0,
  };
}

describe("断电图标", () => {
  it("2×2 四格同 ID 只在中心绘制一次，单格有标志时仍按完整占地居中", () => {
    const tiles = [65, 66, 129, 130].map((index) => building(index, 0));
    const centered = [{ x: 2, z: 2, defId: "res_lv1" }];
    expect(collectOutageIcons(tiles)).toEqual(centered);
    expect(collectOutageIcons(tiles.map((tile) => tile.is_anchor ? tile : { ...tile, flags: 0 }))).toEqual(centered);
  });

  it("没有断电标志、仅缺水、空地均不显示，1×1 缺电建筑只产出一个图标", () => {
    expect(collectOutageIcons([
      building(65, 1, 0), building(66, 2, TILE_FLAG_NO_WATER), { ...building(67, null), occupancy: "empty" },
    ])).toEqual([]);
    expect(collectOutageIcons([building(65, 1, TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER)])).toEqual([
      { x: 1.5, z: 1.5, defId: "res_lv1" },
    ]);
  });

  it("无 ID 时回退到格索引，不能与同值的建筑 ID 合并", () => {
    expect(collectOutageIcons([building(65, null), building(66, null), building(67, 65)])).toHaveLength(3);
  });

  it("2D 上下文不可用时跳过图标，其他图层仍可正常清场", () => {
    vi.stubGlobal("document", { createElement: () => ({ getContext: () => null }) });
    try {
      const scene = new Scene();
      const visuals = new PowerVisuals(scene, () => 1);
      visuals.setOverlay(overlay().cells);
      const disposals = watchDisposals(scene.children[0] as Mesh);
      visuals.applyTiles([building(65, 1)], false);
      visuals.animate(300);
      expect(scene.children).toHaveLength(1);
      visuals.applyTiles([], true);
      expect(scene.children).toHaveLength(0);
      visuals.dispose();
      for (const dispose of disposals) expect(dispose).toHaveBeenCalledTimes(1);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("图标在占地中心上方平滑闪烁，复电、清场和销毁各释放一次", () => {
    const context = { beginPath() {}, arc() {}, fill() {}, stroke() {} };
    vi.stubGlobal("document", { createElement: () => ({ getContext: () => context }) });
    vi.stubGlobal("Path2D", class {});
    try {
      const scene = new Scene();
      const visuals = new PowerVisuals(scene, () => 3);
      visuals.applyTiles([65, 66, 129, 130].map((index) => building(index, 5, 0)), true);
      expect(scene.children).toHaveLength(0);
      visuals.applyTiles([building(130, 5)], false);
      const points = scene.children[0] as Points;
      const material = points.material as PointsMaterial;
      expect(points.geometry.drawRange.count).toBe(1);
      const position = points.geometry.getAttribute("position");
      expect([position.getX(0), position.getZ(0)]).toEqual([2, 2]);
      expect(position.getY(0)).toBeGreaterThan(3);
      visuals.animate(0);
      const peak = material.opacity;
      visuals.animate(300);
      const middle = material.opacity;
      visuals.animate(600);
      expect(peak).toBeGreaterThan(middle);
      expect(middle).toBeGreaterThan(material.opacity);
      const disposals = watchDisposals(points);
      visuals.applyTiles([building(130, 5, 0)], false);
      expect(scene.children).toHaveLength(0);
      for (const dispose of disposals) expect(dispose).toHaveBeenCalledTimes(1);
      visuals.applyTiles([building(130, 5)], false);
      disposals.push(...watchDisposals(scene.children[0] as Points));
      visuals.applyTiles([], true);
      expect(scene.children).toHaveLength(0);
      visuals.applyTiles([building(65, 5)], false);
      const next = scene.children[0] as Points;
      expect(next.geometry.getAttribute("position").getX(0)).toBe(1.5);
      disposals.push(...watchDisposals(next));
      visuals.dispose();
      visuals.dispose();
      expect(scene.children).toHaveLength(0);
      for (const released of disposals) expect(released).toHaveBeenCalledTimes(1);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
