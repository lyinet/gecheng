import {
  MAP_HEIGHT,
  MAP_WIDTH,
  type BendDirection,
  type TileCoord,
  type TileSnapshot,
} from "@gecheng/shared-protocol";

/**
 * 2×2 核心设施 def_id 名单（命中任一即触发推土机轻确认，v0.0.0.2 §2.3 第 5 条）
 */
export const CORE_2X2_BUILDING_IDS = [
  "power_coal_s",
  "ai_compute_center",
  "ai_auto_factory",
] as const;

export type Core2x2BuildingId = (typeof CORE_2X2_BUILDING_IDS)[number];

const CORE_2X2_SET: ReadonlySet<string> = new Set(CORE_2X2_BUILDING_IDS);

/** 普通道路单格造价（分，¥100） */
export const ROAD_UNIT_COST_CENTS = 10_000;

/** 推土机拆除返还比例分子（30%，sim-rules §4 补充规则 2） */
export const ROAD_REFUND_RATE_PERCENT = 30;

/** 推土机触发轻确认的可拆格数阈值（≥ 5 格） */
export const BULLDOZE_CONFIRM_THRESHOLD = 5;

/** 国库为 ¥0 时内核返回 Bankrupt 对应的界面提示文案（12-12 裁定） */
export const BANKRUPT_MESSAGE = "国库已用完，无法建造";

/**
 * 支持传入全量/增量 Map 或 TileSnapshot 数组（含稀疏脏地块数组）
 */
export type TileSnapshotLookup =
  | ReadonlyMap<number, TileSnapshot>
  | ReadonlyArray<TileSnapshot>;

export interface RoadCostPreview {
  /** 路径展开后的总格数（含冲突格与越界格） */
  totalCount: number;
  /** 合法可建空平地格数（计费格） */
  buildableCount: number;
  /** 被跳过格数（越界、非平原、已占用冲突格） */
  skippedCount: number;
  /** 合法可建地块坐标列表 */
  buildableTiles: TileCoord[];
  /** 被跳过地块坐标列表 */
  skippedTiles: TileCoord[];
  /** 预计总造价（分，仅统计空平地） */
  costCents: number;
  /** 当前国库是否足以支付预计造价 */
  affordable: boolean;
  /** 若余额不足还差的金额（分，足够时为 0） */
  shortfallCents: number;
}

export interface BulldozeConfirmOptions {
  /** 单格道路实付造价（分，默认 10_000） */
  unitRoadCostCents?: number;
  /** 触发轻确认的可拆格数阈值（默认 5） */
  threshold?: number;
  /** 地图宽度（默认 64） */
  mapWidth?: number;
  /** 地图高度（默认 64） */
  mapHeight?: number;
}

export interface BulldozeConfirmResult {
  /** 是否需要弹出轻确认框 */
  needsConfirm: boolean;
  /** 框内可拆除格数（空地不计） */
  removableCount: number;
  /** 框内是否包含 2×2 核心设施 */
  hasCore2x2: boolean;
  /** 预计拆除返还金额（分，向下取整） */
  refundCents: number;
  /** 框内所有可拆除地块的坐标 */
  removableTiles: TileCoord[];
}

/**
 * 判断 def_id 是否属于 2×2 核心设施
 */
export function isCore2x2BuildingId(defId: string | null | undefined): defId is Core2x2BuildingId {
  return typeof defId === "string" && CORE_2X2_SET.has(defId);
}

/**
 * 判断地块坐标是否位于地图边界内
 */
export function isInMapBounds(
  coord: TileCoord,
  mapWidth: number = MAP_WIDTH,
  mapHeight: number = MAP_HEIGHT,
): boolean {
  return (
    Number.isInteger(coord.x) &&
    Number.isInteger(coord.y) &&
    coord.x >= 0 &&
    coord.x < mapWidth &&
    coord.y >= 0 &&
    coord.y < mapHeight
  );
}

/**
 * 按行主序计算地块下标（y * width + x）
 */
export function coordToTileIndex(coord: TileCoord, mapWidth: number = MAP_WIDTH): number {
  return coord.y * mapWidth + coord.x;
}

/**
 * 构建支持 Map / 完整数组 / 稀疏数组的统一地块查询器
 */
function createTileResolver(
  tiles: TileSnapshotLookup,
  mapWidth: number = MAP_WIDTH,
): (coord: TileCoord) => TileSnapshot | undefined {
  if (tiles instanceof Map) {
    return (coord) => tiles.get(coordToTileIndex(coord, mapWidth));
  }
  const arr = tiles as ReadonlyArray<TileSnapshot>;
  // 检查是否已按 index 稠密排列，避免每次构造 O(N) Map
  const isDense =
    arr.length > 0 &&
    arr[0]?.index === 0 &&
    arr[arr.length - 1]?.index === arr.length - 1;
  if (isDense) {
    return (coord) => {
      const idx = coordToTileIndex(coord, mapWidth);
      const tile = arr[idx];
      return tile && tile.index === idx ? tile : undefined;
    };
  }
  const indexMap = new Map<number, TileSnapshot>();
  for (const tile of arr) {
    indexMap.set(tile.index, tile);
  }
  return (coord) => indexMap.get(coordToTileIndex(coord, mapWidth));
}

/**
 * 将起止点与折弯方向展开为有序地块列表（含单格、直线与 L 型折线）
 * 不裁剪越界坐标，保持与内核 PlaceRoadPath 展开语义一致
 */
export function expandRoadPath(
  start: TileCoord,
  end: TileCoord,
  bend: BendDirection,
): TileCoord[] {
  const sx = Math.trunc(start.x);
  const sy = Math.trunc(start.y);
  const ex = Math.trunc(end.x);
  const ey = Math.trunc(end.y);

  const result: TileCoord[] = [];
  const stepX = ex >= sx ? 1 : -1;
  const stepY = ey >= sy ? 1 : -1;

  if (sx === ex && sy === ey) {
    result.push({ x: sx, y: sy });
    return result;
  }

  if (sy === ey) {
    for (let x = sx; x !== ex + stepX; x += stepX) {
      result.push({ x, y: sy });
    }
    return result;
  }

  if (sx === ex) {
    for (let y = sy; y !== ey + stepY; y += stepY) {
      result.push({ x: sx, y });
    }
    return result;
  }

  if (bend === "horizontal_first") {
    for (let x = sx; x !== ex + stepX; x += stepX) {
      result.push({ x, y: sy });
    }
    for (let y = sy + stepY; y !== ey + stepY; y += stepY) {
      result.push({ x: ex, y });
    }
  } else {
    for (let y = sy; y !== ey + stepY; y += stepY) {
      result.push({ x: sx, y });
    }
    for (let x = sx + stepX; x !== ex + stepX; x += stepX) {
      result.push({ x, y: ey });
    }
  }

  return result;
}

/**
 * 将起止对角点展开为行主序矩形地块列表
 */
export function expandRectTiles(start: TileCoord, end: TileCoord): TileCoord[] {
  const minX = Math.min(Math.trunc(start.x), Math.trunc(end.x));
  const maxX = Math.max(Math.trunc(start.x), Math.trunc(end.x));
  const minY = Math.min(Math.trunc(start.y), Math.trunc(end.y));
  const maxY = Math.max(Math.trunc(start.y), Math.trunc(end.y));

  const coords: TileCoord[] = [];
  for (let y = minY; y <= maxY; y += 1) {
    for (let x = minX; x <= maxX; x += 1) {
      coords.push({ x, y });
    }
  }
  return coords;
}

/**
 * 严格按快照的 road_mask 字段选择 0..15 道路切片索引（前端绝不自行推导邻格连通）
 */
export function selectRoadSliceIndex(roadMask: number): number {
  if (!Number.isFinite(roadMask)) return 0;
  return (Math.trunc(roadMask) & 0x0f) >>> 0;
}

/**
 * 根据快照 road_mask 计算 4×4 道路切片图集对应的 UV 偏移（每格占 0.25 × 0.25）
 * Canvas 顶行对应 WebGL flipY=true 后的 V 高位 [0.75, 1.0]
 */
export function getRoadSliceUvOffset(roadMask: number): {
  sliceIndex: number;
  u: number;
  v: number;
} {
  const sliceIndex = selectRoadSliceIndex(roadMask);
  const col = sliceIndex % 4;
  const row = Math.floor(sliceIndex / 4);
  return {
    sliceIndex,
    u: col * 0.25,
    v: (3 - row) * 0.25,
  };
}

/**
 * 基于本地快照预估道路拖拽造价：仅计入边界内的空平地，冲突格与越界格跳过不计费
 */
export function previewRoadCost(
  coords: ReadonlyArray<TileCoord>,
  tiles: TileSnapshotLookup,
  treasuryCents: number,
  unitCostCents: number = ROAD_UNIT_COST_CENTS,
  mapWidth: number = MAP_WIDTH,
  mapHeight: number = MAP_HEIGHT,
): RoadCostPreview {
  const resolveTile = createTileResolver(tiles, mapWidth);
  const buildableTiles: TileCoord[] = [];
  const skippedTiles: TileCoord[] = [];
  const seen = new Set<string>();

  for (const coord of coords) {
    const key = `${coord.x},${coord.y}`;
    if (seen.has(key)) continue;
    seen.add(key);

    if (!isInMapBounds(coord, mapWidth, mapHeight)) {
      skippedTiles.push(coord);
      continue;
    }

    const tile = resolveTile(coord);
    if (tile && tile.terrain === "plain" && tile.occupancy === "empty") {
      buildableTiles.push(coord);
    } else {
      skippedTiles.push(coord);
    }
  }

  const buildableCount = buildableTiles.length;
  const skippedCount = skippedTiles.length;
  const costCents = buildableCount * unitCostCents;
  const affordable = treasuryCents >= costCents;
  const shortfallCents = Math.max(0, costCents - treasuryCents);

  return {
    totalCount: buildableCount + skippedCount,
    buildableCount,
    skippedCount,
    buildableTiles,
    skippedTiles,
    costCents,
    affordable,
    shortfallCents,
  };
}

/**
 * 判定推土机框选是否需要弹轻确认，并统计可拆格数与预计返还
 * 触发条件：可拆格 ≥ 5，或框内命中任一 2×2 核心设施（按快照 def_id 判断）
 */
export function needsBulldozeConfirm(
  start: TileCoord,
  end: TileCoord,
  tiles: TileSnapshotLookup,
  options: BulldozeConfirmOptions = {},
): BulldozeConfirmResult {
  const unitRoadCostCents = options.unitRoadCostCents ?? ROAD_UNIT_COST_CENTS;
  const threshold = options.threshold ?? BULLDOZE_CONFIRM_THRESHOLD;
  const mapWidth = options.mapWidth ?? MAP_WIDTH;
  const mapHeight = options.mapHeight ?? MAP_HEIGHT;

  const resolveTile = createTileResolver(tiles, mapWidth);
  const rectCoords = expandRectTiles(start, end);
  const roadRefundPerTile = Math.floor((unitRoadCostCents * ROAD_REFUND_RATE_PERCENT) / 100);

  const removableTiles: TileCoord[] = [];
  let hasCore2x2 = false;
  let refundCents = 0;

  for (const coord of rectCoords) {
    if (!isInMapBounds(coord, mapWidth, mapHeight)) continue;
    const tile = resolveTile(coord);
    if (!tile) continue;

    if (isCore2x2BuildingId(tile.def_id)) {
      hasCore2x2 = true;
    }

    if (tile.occupancy !== "empty") {
      removableTiles.push(coord);
      if (tile.occupancy === "road") {
        refundCents += roadRefundPerTile;
      }
    }
  }

  const removableCount = removableTiles.length;
  const needsConfirm = removableCount >= threshold || hasCore2x2;

  return {
    needsConfirm,
    removableCount,
    hasCore2x2,
    refundCents,
    removableTiles,
  };
}

/**
 * 将金额（分）按元向下取整并格式化为 ¥X（负值保留负号）
 */
export function formatYuan(cents: number): string {
  const yuan = cents < 0 ? -Math.floor(Math.abs(cents) / 100) : Math.floor(cents / 100);
  const absText = Math.abs(yuan).toLocaleString("en-US");
  return yuan < 0 ? `-¥${absText}` : `¥${absText}`;
}

/**
 * 根据所需金额与可用金额（单位：分）生成资金不足提示文案
 * 还差金额 = max(0, neededCents - availableCents)，以元向下取整显示
 */
export function formatShortfall(neededCents: number, availableCents: number): string {
  const shortfallCents = Math.max(0, neededCents - availableCents);
  const shortfallYuan = Math.floor(shortfallCents / 100);
  return `资金不足（还差 ¥${shortfallYuan.toLocaleString("en-US")}）`;
}
