import { afterEach, describe, expect, it, vi } from "vitest";
import {
  Color, Matrix4, Object3D, Scene, Vector3, type InstancedMesh, type Mesh,
  type MeshBasicMaterial, type Points, type PointsMaterial,
} from "three";
import {
  CityViewport, ENVIRONMENT_COLORS, SCENE_COLORS, landValueOverlayStyle, pollutionOverlayStyle,
  resolvePaletteColor, resolveTileVisualKind,
} from "@gecheng/renderer";
import {
  TILE_COUNT, TILE_FLAG_ABANDONED, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
  type OverlaySnapshot, type TileSnapshot,
} from "@gecheng/shared-protocol";
import { BUILDINGS_DATA } from "../../apps/desktop/src/build-tools";
import { createUtilityOverlayController } from "../../apps/desktop/src/power-ui";
import { UtilityVisuals } from "../../packages/renderer/src/power-visuals";

describe("污染与地价图层", () => {
  it.each([
    ["pollution", pollutionOverlayStyle],
    ["land_value", landValueOverlayStyle],
  ] as const)("%s 全部字节都有顺序色阶，零、中点和满分按编码着色", (layer, style) => {
    const colors = ENVIRONMENT_COLORS[layer].map((color) => resolvePaletteColor(color));
    expect([0, 127, 255].map((value) => style(value)?.color)).toEqual(colors);
    expect(style(-1)).toBeNull();
    expect(style(256)).toBeNull();
    const scale = Array.from({ length: 256 }, (_, byte) => style(byte)!);
    expect(scale.every((item) => item.opacity > 0 && item.opacity < 1)).toBe(true);
    const luma = scale.map(({ color }) => new Color(color)).map(({ r, g, b }) => r + g + b);
    expect(luma).toEqual([...luma].sort((a, b) => b - a));
    expect(new Set(luma).size).toBeGreaterThan(150);
  });

  it("同一张纹理按格写入不同场值，切换时释放前一张，关闭清场", () => {
    const scene = new Scene();
    const visuals = new UtilityVisuals(scene, () => 1);
    const cells = new Uint8Array(TILE_COUNT);
    cells.set([0, 127, 255]);
    for (const layer of ["pollution", "land_value"] as const) {
      visuals.setOverlay(cells, layer);
      expect(scene.children).toHaveLength(1);
      const mesh = scene.children[0] as Mesh;
      const texture = (mesh.material as MeshBasicMaterial).map!;
      const pixels = texture.image.data as Uint8Array;
      expect([...pixels.slice(0, 12)]).toEqual(ENVIRONMENT_COLORS[layer].flatMap((color) => {
        const rgb = resolvePaletteColor(color);
        return [rgb >> 16, (rgb >> 8) & 255, rgb & 255, 199];
      }));
      visuals.setOverlay(new Uint8Array(TILE_COUNT), layer);
      expect(scene.children[0]).toBe(mesh);
      expect(pixels.slice(8, 12)).toEqual(pixels.slice(0, 4));
    }
    visuals.setOverlay(null);
    expect(scene.children).toHaveLength(0);
  });

  it("污染请求迟到时不覆盖地价，版本不变不重查，换城清空", async () => {
    const frame = { city_epoch: 1, overlay_rev: 5 };
    const data = { city_epoch: 1, state_seq: 6, cells: new Uint8Array(TILE_COUNT) };
    let finish!: (snapshot: OverlaySnapshot) => void;
    const getOverlay = vi.fn()
      .mockImplementationOnce(() => new Promise<OverlaySnapshot>((done) => { finish = done; }))
      .mockResolvedValue(data);
    const publish = vi.fn();
    const controller = createUtilityOverlayController({ getOverlay }, publish);
    controller.sync(frame);
    const old = controller.select("pollution");
    await controller.select("land_value");
    finish(data);
    await old;
    await controller.sync(frame);
    expect(getOverlay.mock.calls).toEqual([["pollution"], ["land_value"]]);
    expect(publish.mock.calls).toEqual([["pollution", null], ["land_value", data.cells]]);
    await controller.sync({ ...frame, city_epoch: 2 });
    expect(publish).toHaveBeenLastCalledWith("land_value", null);
  });
});

const tile: TileSnapshot = {
  index: 0, occupancy: "building", terrain: "plain", zone: "residential", level: 1, def_id: "res_lv1",
  building_id: 0, is_anchor: true, flags: 0, road_mask: 0, rotation: 0,
};

describe("建筑等级和荒废", () => {
  afterEach(() => vi.unstubAllGlobals());

  it.each(["res", "com", "ind"])("%s 以快照等级选模型，市政建筑保持原型号", (kind) => {
    for (const level of [1, 2, 3]) {
      expect(resolveTileVisualKind({ ...tile, def_id: kind + "_lv1", level }).defId).toBe(kind + "_lv" + level);
    }
    expect(resolveTileVisualKind({ ...tile, def_id: "park_small" }).defId).toBe("park_small");
  });

  it("真实实例桶随升级切换，仅荒废实例变冷灰，同等级复苏和全量清场不残留", () => {
    // 不创建 WebGL 上下文，在 Node 里直接驱动视口的实例缓冲。
    const scene = new Scene();
    const buckets = new Map<string, { mesh: InstancedMesh }>();
    const viewport: CityViewport = Object.assign(Object.create(CityViewport.prototype), {
      scene, utilityVisuals: new UtilityVisuals(scene, () => 1),
      buildingBuckets: buckets, buildingTileDefMap: new Map(), roadTiles: new Map(),
      zoneTiles: new Map(), constructingTiles: new Set(), dummyObject: new Object3D(), identityMatrix: new Matrix4(),
    });
    viewport["initBuildingBuckets"](BUILDINGS_DATA.buildings);
    const levels = [1, 2, 3].map((level) => buckets.get("res_lv" + level)!.mesh);
    const heights = levels.map((mesh) => mesh.geometry.boundingBox!.max.y);
    expect(heights[2]!).toBeGreaterThan(heights[1]!);
    expect(heights[1]!).toBeGreaterThan(heights[0]!);
    for (const level of [1, 2, 3]) {
      viewport.applyTiles([{ ...tile, level }]);
      expect(levels.map((mesh) => mesh.count)).toEqual([1, 2, 3].map((n) => Number(n === level)));
    }
    const mesh = levels[2]!;
    const tint = (index: number) => {
      const color = new Color();
      mesh.getColorAt(index, color);
      return color;
    };
    const high = { ...tile, level: 3 };
    viewport.applyTiles([{ ...high, flags: TILE_FLAG_ABANDONED }, { ...high, index: 1, building_id: 1 }]);
    expect(mesh.count).toBe(2);
    expect(tint(0).multiply(new Color(resolvePaletteColor("res_warm"))).getHex()).toBe(SCENE_COLORS.abandonedBody);
    expect(tint(1).getHex()).toBe(0xffffff);
    viewport.applyTiles([high]);
    expect(tint(0).getHex()).toBe(0xffffff);
    viewport.applyTiles([], true);
    expect(mesh.count).toBe(0);
  });

  it("荒废徽标与缺水缺电并排，不闪烁，恢复后移除", () => {
    const ctx = { beginPath() {}, arc() {}, fill() {}, stroke() {} };
    vi.stubGlobal("document", { createElement: () => ({ getContext: () => ctx }) });
    vi.stubGlobal("Path2D", class {});
    const scene = new Scene();
    const visuals = new UtilityVisuals(scene, (id) => id === "res_lv3" ? 3 : 1);
    const flags = TILE_FLAG_ABANDONED | TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER;
    visuals.applyTiles([{ ...tile, level: 3, flags }], true);
    visuals.animate(600, 0.05);
    const points = (kind: string) => scene.getObjectByName(kind + "-outage") as Points;
    const position = (kind: string) => new Vector3().fromBufferAttribute(points(kind).geometry.getAttribute("position"), 0);
    expect(position("abandoned").y).toBeCloseTo(3.65);
    expect(position("abandoned").distanceTo(position("water")) / 0.05).toBeCloseTo(24);
    expect((points("abandoned").material as PointsMaterial).opacity).toBe(1);
    visuals.applyTiles([tile], false);
    expect(scene.children).toHaveLength(0);
    visuals.dispose();
  });
});
