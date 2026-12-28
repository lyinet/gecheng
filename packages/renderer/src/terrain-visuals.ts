import type { TerrainKind, TileSnapshot } from "@gecheng/shared-protocol";

export type TerrainSurfaceKind = Exclude<TerrainKind, "plain">;

export function terrainSurfaceKind(tile: Pick<TileSnapshot, "terrain">): TerrainSurfaceKind | null {
  return tile.terrain === "plain" ? null : tile.terrain;
}

/** 增量无变化时复用原索引，避免普通建筑更新也重写地形实例。 */
export function updateTerrainIndex(
  current: ReadonlyMap<number, TerrainSurfaceKind>,
  tiles: readonly Pick<TileSnapshot, "index" | "terrain">[],
  replaceAll = false,
): ReadonlyMap<number, TerrainSurfaceKind> {
  let next = replaceAll ? new Map<number, TerrainSurfaceKind>() : undefined;
  for (const tile of tiles) {
    const kind = terrainSurfaceKind(tile);
    if (((next ?? current).get(tile.index) ?? null) === kind) continue;
    next ??= new Map(current);
    if (kind === null) next.delete(tile.index);
    else next.set(tile.index, kind);
  }
  return next ?? current;
}

export function describeTerrain(terrain: TerrainKind): string {
  if (terrain === "water") return "水域";
  if (terrain === "mountain") return "山地";
  return "空地（平原）";
}

export function unbuildableTerrainHint(terrain: TerrainKind): string | null {
  return terrain === "plain" ? null : `${describeTerrain(terrain)}不可建造`;
}
