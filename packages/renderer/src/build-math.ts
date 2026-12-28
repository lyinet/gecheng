import {
  MAP_HEIGHT,
  MAP_WIDTH,
  TILE_FLAG_CONSTRUCTING,
  type BendDirection,
  type MonthRecord,
  type SimSpeed,
  type TileCoord,
  type TileSnapshot,
  type ZoneKind,
} from "@gecheng/shared-protocol";
import { SCENE_COLORS } from "./palette";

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

/** 区划单格造价（分，¥50，对应 buildings.json zone_cost_cents） */
export const ZONE_UNIT_COST_CENTS = 5_000;

/** 推土机拆除返还比例分子（30%，sim-rules §4 补充规则 2） */
export const ROAD_REFUND_RATE_PERCENT = 30;

/** 推土机触发轻确认的可拆格数阈值（≥ 5 格） */
export const BULLDOZE_CONFIRM_THRESHOLD = 5;

/** 国库为 ¥0 时内核返回 Bankrupt 对应的界面提示文案（12-12 裁定） */
export const BANKRUPT_MESSAGE = "国库已用完，无法建造";

/** 财政抽屉月度收支表最多展示行数（最近 12 个月） */
export const MAX_MONTHLY_RECORD_ROWS = 12;

/** 财政抽屉固定宽度（px，T7、tech-architecture §8.4） */
export const FINANCE_DRAWER_WIDTH_PX = 340;

/** 尚无月结记录时的空表提示文案 */
export const FINANCE_EMPTY_MESSAGE = "还没有月结记录";

/** RCI 需求条刻度下限 */
export const DEMAND_MIN = -100;

/** RCI 需求条刻度上限 */
export const DEMAND_MAX = 100;

/** 失业率万分比下限（0.0%） */
export const UNEMPLOYMENT_BP_MIN = 0;

/** 失业率万分比上限（100.0%） */
export const UNEMPLOYMENT_BP_MAX = 10_000;

export type FinanceTableColumnKey =
  | "month"
  | "residential_tax"
  | "commercial_tax"
  | "industrial_tax"
  | "ai_tax"
  | "road_upkeep"
  | "net";

export interface FinanceTableColumnDef {
  readonly key: FinanceTableColumnKey;
  readonly label: string;
  readonly testId?: string;
}

/** 财政抽屉月度表列序，与 MonthRecord 的税费项一一对应。 */
export const FINANCE_TABLE_COLUMNS: ReadonlyArray<FinanceTableColumnDef> = [
  { key: "month", label: "月份" },
  { key: "residential_tax", label: "住宅税" },
  { key: "commercial_tax", label: "商业税", testId: "finance-col-commercial-tax" },
  { key: "industrial_tax", label: "工业税", testId: "finance-col-industrial-tax" },
  { key: "ai_tax", label: "AI 附加税", testId: "finance-col-ai-tax" },
  { key: "road_upkeep", label: "道路维护" },
  { key: "net", label: "净收支" },
] as const;

export type DemandBarDirection = "positive" | "negative" | "neutral";

export interface DemandBarMetrics {
  /** 裁剪到 [-100, 100] 的整数需求值 */
  value: number;
  /** 相对 0 中线的方向 */
  direction: DemandBarDirection;
  /** 在对应半轴（0..100）上的填充百分比 */
  fillPercent: number;
  /** 在整条轨道（-100..100）上的高度百分比（0..50） */
  barHeightPercent: number;
  /** 0 刻度中线位置百分比（恒为 50） */
  centerPercent: 50;
}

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
  /** 高压线每格、市政设施每座的配置造价（分），未传的项目不计返款。 */
  unitLineCostCents?: number;
  plantCostCents?: number;
  computeCenterCostCents?: number;
  autoFactoryCostCents?: number;
  waterTowerCostCents?: number;
  parkCostCents?: number;
  /** 触发轻确认的可拆格数阈值（默认 5） */
  threshold?: number;
  /** 地图宽度（默认 64） */
  mapWidth?: number;
  /** 地图高度（默认 64） */
  mapHeight?: number;
}

export type RunningSimSpeed = Exclude<SimSpeed, "paused">;

export type TileVisualKind = "empty" | "road" | "zone" | "constructing" | "building";

export interface TileVisualState {
  kind: TileVisualKind;
  zone: ZoneKind | null;
  defId: string | null;
  level: number;
}

export interface SpaceToggleSpeedResult {
  nextSpeed: SimSpeed;
  nextLastRunningSpeed: RunningSimSpeed;
}

export interface BulldozeConfirmResult {
  /** 是否需要弹出轻确认框 */
  needsConfirm: boolean;
  /** 可拆除格数（含命中核心设施的框外格，空地不计） */
  removableCount: number;
  /** 框内是否包含 2×2 核心设施 */
  hasCore2x2: boolean;
  /** 1×1 市政水塔也需单独确认 */
  hasWaterTower: boolean;
  /** 预计拆除返还金额（分，向下取整） */
  refundCents: number;
  /** 所有可拆除地块的坐标 */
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
  if ("get" in tiles) {
    return (coord) => tiles.get(coordToTileIndex(coord, mapWidth));
  }
  // 稠密快照按下标直取。首次遇到空槽或乱序时再索引，避免只凭首尾误判。
  let indexMap: Map<number, TileSnapshot> | undefined;
  return (coord) => {
    const idx = coordToTileIndex(coord, mapWidth);
    if (indexMap) return indexMap.get(idx);
    if (tiles[idx]?.index === idx) return tiles[idx];
    indexMap = new Map();
    for (const tile of tiles) {
      if (tile) indexMap.set(tile.index, tile);
    }
    return indexMap.get(idx);
  };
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
    if (tile && tile.terrain === "plain" && tile.occupancy === "empty" && tile.zone === null) {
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
 * 基于本地快照预估区划框选造价：仅计入边界内的空平地，道路/已有区划/建筑/非平地与越界格跳过不计费
 */
export function previewZoneCost(
  coords: ReadonlyArray<TileCoord>,
  tiles: TileSnapshotLookup,
  treasuryCents: number,
  unitCostCents: number = ZONE_UNIT_COST_CENTS,
  mapWidth: number = MAP_WIDTH,
  mapHeight: number = MAP_HEIGHT,
): RoadCostPreview {
  return previewRoadCost(coords, tiles, treasuryCents, unitCostCents, mapWidth, mapHeight);
}

/** 区划建筑使用快照等级对应的 visualSpec，市政设施保留原型号。 */
export function buildingModelId(defId: string, level: number): string {
  if (level < 1 || level > 3 || !/^(res|com|ind)_lv[123]$/.test(defId)) return defId;
  return defId.slice(0, -1) + level;
}

/**
 * 严格依据快照字段解析单个地块的展示形态（绝不自行推演成长或占地规则）
 * 判定顺序：施工中标记 > 成品建筑 > 道路 > 空区划 > 空地
 */
export function resolveTileVisualKind(tile: TileSnapshot): TileVisualState {
  if ((tile.flags & TILE_FLAG_CONSTRUCTING) !== 0) {
    return {
      kind: "constructing",
      zone: tile.zone,
      defId: tile.def_id,
      level: tile.level,
    };
  }
  if (tile.occupancy === "building" && tile.def_id) {
    return {
      kind: "building",
      zone: tile.zone,
      defId: buildingModelId(tile.def_id, tile.level),
      level: tile.level,
    };
  }
  if (tile.occupancy === "road") {
    return {
      kind: "road",
      zone: tile.zone,
      defId: tile.def_id,
      level: tile.level,
    };
  }
  if (tile.occupancy === "zone" || tile.zone !== null) {
    return {
      kind: "zone",
      zone: tile.zone ?? "residential",
      defId: tile.def_id,
      level: tile.level,
    };
  }
  return {
    kind: "empty",
    zone: null,
    defId: null,
    level: 0,
  };
}

/**
 * 判定推土机框选是否需要弹轻确认，并统计可拆格数与预计返还
 * 触发条件：可拆格 ≥ 5，或框内命中任一 2×2 核心设施或水塔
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
  const refund = (cost = 0) => Math.floor((cost * ROAD_REFUND_RATE_PERCENT) / 100);
  const coreCosts: Record<Core2x2BuildingId, number | undefined> = {
    power_coal_s: options.plantCostCents,
    ai_compute_center: options.computeCenterCostCents,
    ai_auto_factory: options.autoFactoryCostCents,
  };
  const facilityIds = new Set<number>();

  const removableTiles: TileCoord[] = [];
  let hasCore2x2 = false;
  let hasWaterTower = false;
  let refundCents = 0;

  for (const coord of rectCoords) {
    if (!isInMapBounds(coord, mapWidth, mapHeight)) continue;
    const tile = resolveTile(coord);
    if (!tile) continue;

    if (isCore2x2BuildingId(tile.def_id)) {
      hasCore2x2 = true;
    }

    if (tile.occupancy !== "empty" || tile.zone !== null) {
      removableTiles.push(coord);
      if (tile.occupancy === "road") refundCents += refund(unitRoadCostCents);
      if (tile.occupancy === "power_line") refundCents += refund(options.unitLineCostCents);
      if (tile.def_id === "park_small") refundCents += refund(options.parkCostCents);
      const tower = tile.def_id === "water_tower_s";
      if (tower) hasWaterTower = true;
      if (tile.building_id !== null && !facilityIds.has(tile.building_id) &&
        (tile.def_id === "water_tower_s" || isCore2x2BuildingId(tile.def_id))) {
        facilityIds.add(tile.building_id);
        refundCents += refund(tile.def_id === "water_tower_s" ? options.waterTowerCostCents : coreCosts[tile.def_id]);
      }
    }
  }

  // 内核命中核心设施任一格时拆整座。按建筑 ID 补齐框外格，不再计返款。
  if (hasCore2x2 && facilityIds.size > 0) {
    const selected = new Set(removableTiles.map((coord) => coordToTileIndex(coord, mapWidth)));
    for (const tile of tiles.values()) {
      if (!tile || !isCore2x2BuildingId(tile.def_id) || tile.building_id === null) continue;
      if (facilityIds.has(tile.building_id) && !selected.has(tile.index)) {
        selected.add(tile.index);
        removableTiles.push({ x: tile.index % mapWidth, y: Math.floor(tile.index / mapWidth) });
      }
    }
  }

  const removableCount = removableTiles.length;
  const needsConfirm = removableCount >= threshold || hasCore2x2 || hasWaterTower;

  return {
    needsConfirm,
    removableCount,
    hasCore2x2,
    hasWaterTower,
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

/**
 * 直接消费内核帧的 year / month / day 格式化顶栏游戏日期，绝不从 tick 自行推算
 */
export function formatGameDate(year: number, month: number, day: number): string {
  const safeYear = Number.isFinite(year) ? Math.max(1, Math.trunc(year)) : 1;
  const safeMonth = Number.isFinite(month) ? Math.max(1, Math.trunc(month)) : 1;
  const safeDay = Number.isFinite(day) ? Math.max(1, Math.trunc(day)) : 1;
  return `第 ${safeYear} 年 ${safeMonth} 月 ${safeDay} 日`;
}

/**
 * 直接消费内核帧的 population 格式化顶栏人口显示
 */
export function formatPopulation(population: number): string {
  const safePop = Number.isFinite(population) ? Math.max(0, Math.trunc(population)) : 0;
  return safePop.toLocaleString("en-US");
}

/**
 * 将金额（分）按元向下取整并格式化为带符号金额（正数 +¥X、零 ¥0、负数 -¥X）
 * 正负数均按绝对值向下取整再加符号（Mira Bot 12-13 裁定）
 */
export function formatSignedCurrencyYuan(cents: number): string {
  const yuan = cents < 0 ? -Math.floor(Math.abs(cents) / 100) : Math.floor(cents / 100);
  if (yuan === 0) return "¥0";
  const absText = Math.abs(yuan).toLocaleString("en-US");
  return yuan > 0 ? `+¥${absText}` : `-¥${absText}`;
}

/** formatSignedCurrencyYuan 的简短别名 */
export const formatSignedYuan = formatSignedCurrencyYuan;

/**
 * 照月度记录里的年、月原样格式化月份标签（绝不自行从 tick 换算）
 */
export function formatMonthLabel(year: number, month: number): string {
  const safeYear = Number.isFinite(year) ? Math.max(1, Math.trunc(year)) : 1;
  const safeMonth = Number.isFinite(month) ? Math.max(1, Math.trunc(month)) : 1;
  return `第 ${safeYear} 年 ${safeMonth} 月`;
}

/**
 * 将内核月度记录按时间倒序排列（最新在最上）并截取最近 maxRows 行（默认 12 行）；
 * 不修改入参数组，也不对三项金额做任何重算
 */
export function selectRecentMonthlyRecords(
  records: ReadonlyArray<MonthRecord>,
  maxRows: number = MAX_MONTHLY_RECORD_ROWS,
): MonthRecord[] {
  const limit = Number.isFinite(maxRows) ? Math.max(0, Math.trunc(maxRows)) : MAX_MONTHLY_RECORD_ROWS;
  if (limit === 0 || records.length === 0) return [];
  return records
    .map((record, originalIndex) => ({ record, originalIndex }))
    .sort((a, b) => {
      if (b.record.year !== a.record.year) return b.record.year - a.record.year;
      if (b.record.month !== a.record.month) return b.record.month - a.record.month;
      return b.originalIndex - a.originalIndex;
    })
    .slice(0, limit)
    .map((item) => item.record);
}

/** selectRecentMonthlyRecords 的兼容别名 */
export const sortMonthlyRecordsDesc = selectRecentMonthlyRecords;

/**
 * 计算按 Space 键时的暂停/恢复目标倍速，记住上一次非暂停倍速（默认 x1）
 */
export function resolveSpaceToggleSpeed(
  currentSpeed: SimSpeed,
  lastRunningSpeed: RunningSimSpeed = "x1",
): SpaceToggleSpeedResult {
  const fallbackRunning: RunningSimSpeed =
    lastRunningSpeed === "x1" || lastRunningSpeed === "x2" || lastRunningSpeed === "x4"
      ? lastRunningSpeed
      : "x1";

  if (currentSpeed === "paused") {
    return {
      nextSpeed: fallbackRunning,
      nextLastRunningSpeed: fallbackRunning,
    };
  }
  return {
    nextSpeed: "paused",
    nextLastRunningSpeed: currentSpeed,
  };
}

/**
 * 照帧 hud.unemployment_bp（万分比 0..=10000）原样换算为百分数字符串：
 * 严格向下取整到 1 位小数（0→0.0%、500→5.0%、1666→16.6%、3589→35.8%、10000→100.0%）
 */
export function formatUnemploymentBp(unemploymentBp: number): string {
  if (!Number.isFinite(unemploymentBp)) {
    return "0.0%";
  }
  const clamped = Math.min(
    UNEMPLOYMENT_BP_MAX,
    Math.max(UNEMPLOYMENT_BP_MIN, Math.trunc(unemploymentBp)),
  );
  const tenths = Math.floor(clamped / 10);
  const integerPart = Math.floor(tenths / 10);
  const decimalPart = tenths % 10;
  return `${integerPart}.${decimalPart}%`;
}

/**
 * 将内核需求值裁剪到 [-100, 100] 整数区间（非法值回退 0）
 */
export function clampDemandValue(value: number): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  return Math.min(DEMAND_MAX, Math.max(DEMAND_MIN, Math.trunc(value)));
}

/**
 * 计算 RCI 单柱需求条渲染参数：刻度 -100..100，0 固定位于中线（50%）
 * 正值向上延伸，负值向下延伸，0 不填充
 */
export function computeDemandBarMetrics(value: number): DemandBarMetrics {
  const clamped = clampDemandValue(value);
  const absVal = Math.abs(clamped);
  const direction: DemandBarDirection =
    clamped > 0 ? "positive" : clamped < 0 ? "negative" : "neutral";
  return {
    value: clamped,
    direction,
    fillPercent: absVal,
    barHeightPercent: absVal / 2,
    centerPercent: 50,
  };
}

/**
 * 按区划类别返回空区划地块的 24-bit 渲染色值（住宅暖绿 / 商业天蓝 / 工业暖黄）
 */
export function getZoneTileColorHex(zone: ZoneKind): number {
  if (zone === "commercial") {
    return SCENE_COLORS.zoneCommercial;
  }
  if (zone === "industrial") {
    return SCENE_COLORS.zoneIndustrial;
  }
  return SCENE_COLORS.zoneResidential;
}

/**
 * 按快照 def_id 解析成品建筑对应的实例化桶键；未知型号回退 res_lv1
 */
export function resolveBuildingBucketKey(
  defId: string | null | undefined,
  availableDefs?: { has(key: string): boolean },
): string {
  if (typeof defId === "string" && defId.length > 0) {
    if (!availableDefs || availableDefs.has(defId)) {
      return defId;
    }
  }
  return "res_lv1";
}
