import { describe, expect, it } from "vitest";
import { BoxGeometry, Color, InstancedMesh, MeshLambertMaterial, Object3D } from "three";
import {
  CityViewport,
  SCENE_COLORS,
  describeTerrain,
  expandRectTiles,
  previewZoneCost,
  terrainSurfaceKind,
  unbuildableTerrainHint,
  updateTerrainIndex,
} from "@gecheng/renderer";
import { MockSimBridge, type TerrainKind, type TileSnapshot } from "@gecheng/shared-protocol";
import { evaluateLocalHover } from "../../apps/desktop/src/App";
import {
  LINE_COST_CENTS,
  ROAD_COST_CENTS,
  ZONE_COST_CENTS,
  formatBuildPreviewBanner,
  previewFacility,
  previewPath,
} from "../../apps/desktop/src/build-tools";

const start = { x: 0, y: 0 };
const end = { x: 2, y: 0 };
const treasury = 5_000_000;
const obstacles = [
  { terrain: "water", label: "水域", hint: "水域不可建造" },
  { terrain: "mountain", label: "山地", hint: "山地不可建造" },
] as const;

function tile(index: number, terrain: TerrainKind = "plain"): TileSnapshot {
  return {
    index, terrain, occupancy: "empty", zone: null, level: 0, def_id: null,
    building_id: null, is_anchor: false, flags: 0, road_mask: 0, rotation: 0,
  };
}

function tileMap(...tiles: TileSnapshot[]) {
  return new Map<number, TileSnapshot>(tiles.map((t) => [t.index, t]));
}

describe("地形表面与快照索引", () => {
  it("平地沿用草地，不增加地表实例或不可建提示", () => {
    expect(terrainSurfaceKind(tile(0))).toBeNull();
    expect(describeTerrain("plain")).toBe("空地（平原）");
    expect(unbuildableTerrainHint("plain")).toBeNull();
  });

  it.each(obstacles)("$label 的表面、名称和不可建提示", ({ terrain, label, hint }) => {
    expect(terrainSurfaceKind(tile(0, terrain))).toBe(terrain);
    expect(describeTerrain(terrain)).toBe(label);
    expect(unbuildableTerrainHint(terrain)).toBe(hint);
  });

  it("增量增删只影响对应格，地形未变时复用索引", () => {
    const water = updateTerrainIndex(new Map(), [tile(1, "water")]);
    const both = updateTerrainIndex(water, [tile(2, "mountain")]);
    expect([...water]).toEqual([[1, "water"]]);
    expect([...both]).toEqual([[1, "water"], [2, "mountain"]]);
    expect(updateTerrainIndex(both, [tile(0), tile(1, "water")])).toBe(both);
    expect([...updateTerrainIndex(both, [tile(1)])]).toEqual([[2, "mountain"]]);
  });

  it("全量替换不保留旧城地形，空快照也清空", () => {
    const old = updateTerrainIndex(new Map(), [tile(1, "water"), tile(2, "mountain")]);
    const next = updateTerrainIndex(old, [tile(3, "mountain"), tile(4)], true);
    expect([...next]).toEqual([[3, "mountain"]]);
    expect(updateTerrainIndex(next, [], true).size).toBe(0);
  });

  it.each([
    { map_id: "coastal_plain", water: 716, mountain: 164 },
    { map_id: "river_valley", water: 192, mountain: 360 },
  ])("$map_id 的渲染分类覆盖预设水域和山地", async ({ map_id, water, mountain }) => {
    const { snapshot } = await new MockSimBridge().newCity({ city_name: "地形测试城", map_id });
    const counts = { water: 0, mountain: 0 };
    for (const t of snapshot.tiles) {
      const kind = terrainSurfaceKind(t);
      if (kind) counts[kind] += 1;
    }
    expect(counts).toEqual({ water, mountain });
  });

  it("视口写入两种实例色，切城时清空并隐藏地形网格", () => {
    // 只驱动实例缓冲，无需 WebGL 上下文。
    const mesh = new InstancedMesh(new BoxGeometry(), new MeshLambertMaterial(), 2);
    const viewport: CityViewport = Object.assign(Object.create(CityViewport.prototype), {
      utilityVisuals: { applyTiles() {} }, dummyObject: new Object3D(),
      terrainTiles: new Map(), terrainInstancedMesh: mesh,
      roadTiles: new Map(), zoneTiles: new Map(), constructingTiles: new Set(),
      buildingTileDefMap: new Map(),
    });
    viewport.applyTiles([tile(0), tile(1, "water"), tile(2, "mountain")], true);
    expect(mesh.count).toBe(2);
    expect(mesh.visible).toBe(true);
    const color = new Color();
    mesh.getColorAt(0, color);
    expect(color.getHex()).toBe(SCENE_COLORS.terrainWater);
    mesh.getColorAt(1, color);
    expect(color.getHex()).toBe(SCENE_COLORS.terrainMountain);
    viewport.applyTiles([], true);
    expect(mesh.count).toBe(0);
    expect(mesh.visible).toBe(false);
  });
});

describe("地形悬停与建造预览", () => {
  it.each(obstacles)("检查模式显示$label，道路悬停标红", ({ terrain, label, hint }) => {
    const tiles = tileMap(tile(0, terrain));
    expect(evaluateLocalHover(start, "none", tiles, null)).toMatchObject({
      status: "inspect", summary: `(0, 0) · ${label}`,
    });
    expect(evaluateLocalHover(start, "road", tiles, null)).toMatchObject({
      status: "invalid", summary: `(0, 0) · ${hint}`,
    });
  });

  it.each([
    { middle: "plain", last: "plain", hint: "", count: 3 },
    { middle: "water", last: "plain", hint: "水域不可建造", count: 2 },
    { middle: "mountain", last: "plain", hint: "山地不可建造", count: 2 },
    { middle: "water", last: "mountain", hint: "水域/山地不可建造", count: 1 },
  ] as const)("经过 $middle 和 $last 时只向可建格计费，横幅提示跳过的地形", ({
    middle, last, hint, count,
  }) => {
    const tiles = tileMap(tile(0), tile(1, middle), tile(2, last));
    for (const tool of ["road", "power_line"] as const) {
      const path = previewPath(tool, start, end, "horizontal_first", tiles, treasury);
      expect(path.items.map((item) => item.status)).toEqual([
        "valid", middle === "plain" ? "valid" : "invalid", last === "plain" ? "valid" : "invalid",
      ]);
      expect(path.costCents).toBe(count * (tool === "road" ? ROAD_COST_CENTS : LINE_COST_CENTS));
      expect(path.text).toContain(`${count} 格`);
      if (hint) expect(path.text).toContain(hint);
      else expect(path.text).not.toContain("不可建造");
    }
    const zone = previewZoneCost(expandRectTiles(start, end), tiles, treasury, ZONE_COST_CENTS);
    expect(zone.buildableCount).toBe(count);
    expect(zone.costCents).toBe(count * ZONE_COST_CENTS);
    expect(formatBuildPreviewBanner("住宅区划", zone, tiles, treasury))
      .toBe(hint ? `住宅区划 · ${hint}` : "住宅区划");
  });

  it.each(obstacles)("水塔落在$label时标红并说明地形", ({ terrain, hint }) => {
    const preview = previewFacility("water_tower_s", start, 0, tileMap(tile(0, terrain)), treasury);
    expect(preview.invalid).toBe(true);
    expect(preview.items).toEqual([{ coord: start, status: "invalid" }]);
    expect(preview.text).toContain(hint);
  });

  it("电站占地同时含水域和山地时整座标红", () => {
    const tiles = tileMap(tile(0), tile(1, "mountain"), tile(64), tile(65, "water"));
    const preview = previewFacility("power_coal_s", start, 0, tiles, treasury);
    expect(preview.invalid).toBe(true);
    expect(preview.items.filter((item) => item.status === "invalid")).toHaveLength(4);
    expect(preview.text).toContain("水域/山地不可建造");
  });
});
