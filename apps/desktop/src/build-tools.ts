import rawBuildingsData from "@gecheng/game-data/buildings.json";
import {
  BANKRUPT_MESSAGE,
  ZONE_UNIT_COST_CENTS,
  coordToTileIndex,
  expandRectTiles,
  expandRoadPath,
  formatShortfall,
  formatYuan,
  isInMapBounds,
  needsBulldozeConfirm,
  previewRoadCost,
  terrainSurfaceKind,
  unbuildableTerrainHint,
  type PreviewTileItem,
  type RoadCostPreview,
  type TerrainSurfaceKind,
} from "@gecheng/renderer";
import type {
  BendDirection,
  BuildingsGameDataFile,
  CommandResult,
  RejectedTile,
  SimCommand,
  TileCoord,
  TileSnapshot,
} from "@gecheng/shared-protocol";
import { POPULATION_MILESTONES } from "./milestones-ui";

export interface ToastMessage {
  text: string;
  tone: "info" | "success" | "error";
  bankrupt?: boolean;
}

export const BUILDINGS_DATA = rawBuildingsData as unknown as BuildingsGameDataFile;
const ROAD_BUILDING_DEF = BUILDINGS_DATA.buildings.find((b) => b.def_id === "road_basic");
export const ROAD_COST_CENTS = ROAD_BUILDING_DEF?.cost_cents ?? 10_000;
export const ZONE_COST_CENTS = BUILDINGS_DATA.zone_cost_cents ?? ZONE_UNIT_COST_CENTS;

function buildingDef(defId: string) {
  const def = BUILDINGS_DATA.buildings.find((b) => b.def_id === defId);
  if (!def) throw new Error(`缺少建筑定义 ${defId}`);
  return def;
}

export const FACILITIES = {
  power_coal_s: { ...buildingDef("power_coal_s"), name: "燃煤电站" },
  water_tower_s: buildingDef("water_tower_s"),
  park_small: { ...buildingDef("park_small"), name: "街心公园" },
  ai_compute_center: buildingDef("ai_compute_center"),
  ai_auto_factory: buildingDef("ai_auto_factory"),
};
export const COAL_COST_CENTS = FACILITIES.power_coal_s.cost_cents;
export const WATER_TOWER_COST_CENTS = FACILITIES.water_tower_s.cost_cents;
export const LINE_COST_CENTS = buildingDef("power_line").cost_cents;
export type FacilityTool = keyof typeof FACILITIES;
export type UtilityTool = FacilityTool | "power_line";
export type PathTool = "road" | "power_line";
export type ZoneTool = "zone_residential" | "zone_commercial" | "zone_industrial";
export type BuildTool = PathTool | FacilityTool | ZoneTool | "bulldoze";

export interface ActiveDragSession {
  tool: BuildTool;
  start: TileCoord;
  end: TileCoord;
  bend: BendDirection;
  moved: boolean;
}

export function isFacilityTool(tool: string | null | undefined): tool is FacilityTool {
  return tool != null && Object.hasOwn(FACILITIES, tool);
}

export function toolLockHint(tool: string, milestoneMask: number): string | null {
  if (!isFacilityTool(tool)) return null;
  const { unlock } = FACILITIES[tool];
  const milestone = POPULATION_MILESTONES.find(({ id }) => unlock === `milestone_${id.toLowerCase()}`);
  if (!milestone || (milestoneMask & milestone.bit) !== 0) return null;
  return `人口达到 ${milestone.population} 解锁`;
}

export function facilityRequirements(tool: FacilityTool): string {
  const def = FACILITIES[tool];
  return `维护 ${formatYuan(def.monthly_upkeep_cents)}/月 · 耗电 ${-def.power_delta} · 耗水 ${-def.water_delta}`;
}

export function buildingName(defId: string) {
  if (isFacilityTool(defId)) return FACILITIES[defId].name;
  return BUILDINGS_DATA.buildings.find((b) => b.def_id === defId)?.name ?? defId;
}

export function rotateFacility(rotation: number, repeat = false): number {
  return repeat ? rotation : (rotation + 1) % 4;
}

function selectionTerrainHint(
  coords: readonly TileCoord[],
  tiles: ReadonlyMap<number, TileSnapshot>,
): string | null {
  let blocked: TerrainSurfaceKind | null = null;
  for (const coord of coords) {
    if (!isInMapBounds(coord)) continue;
    const tile = tiles.get(coordToTileIndex(coord));
    if (!tile) continue;
    const kind = terrainSurfaceKind(tile);
    if (!kind) continue;
    if (blocked && blocked !== kind) return "水域/山地不可建造";
    blocked = kind;
  }
  return blocked ? unbuildableTerrainHint(blocked) : null;
}

export function formatBuildPreviewBanner(
  base: string,
  preview: RoadCostPreview,
  tiles: ReadonlyMap<number, TileSnapshot>,
  treasuryCents: number,
): string {
  return [
    base,
    preview.affordable ? "" : formatShortfall(preview.costCents, treasuryCents),
    selectionTerrainHint(preview.skippedTiles, tiles),
  ].filter(Boolean).join(" · ");
}

export function previewFacility(
  tool: FacilityTool,
  anchor: TileCoord,
  rotation: number,
  tiles: ReadonlyMap<number, TileSnapshot>,
  treasuryCents: number,
) {
  const { name, footprint: [width, height], cost_cents: cost } = FACILITIES[tool];
  const coords = expandRectTiles(anchor, { x: anchor.x + width - 1, y: anchor.y + height - 1 });
  const insufficient = treasuryCents < cost;
  // 先判断整个占地，避免越界的 x 被换算成下一行的有效下标。
  let reason = coords.every((coord) => isInMapBounds(coord))
    ? selectionTerrainHint(coords, tiles) ?? ""
    : "超出地图边界";
  for (const coord of coords) {
    if (reason) break;
    const tile = tiles.get(coordToTileIndex(coord));
    if (!tile) reason = "等待地图加载";
    else if (tile.occupancy === "zone") reason = "地块已有区划";
    else if (tile.occupancy !== "empty" || tile.zone !== null) reason = "地块已占用";
  }
  const text = [
    `${name} ${width}×${height} · 朝向 ${rotation * 90}°（R 旋转）`,
    formatYuan(cost),
    FACILITIES[tool].category === "ai" ? facilityRequirements(tool) : "",
    reason,
    insufficient ? formatShortfall(cost, treasuryCents) : "",
  ].filter(Boolean).join(" · ");
  const invalid = !!reason || insufficient;
  const items: PreviewTileItem[] = coords.map((coord) => ({
    coord,
    status: invalid ? "invalid" : "valid",
  }));
  return { items, text, invalid, insufficient };
}

export function flipBend(bend: BendDirection): BendDirection {
  return bend === "horizontal_first" ? "vertical_first" : "horizontal_first";
}

export function previewPath(
  tool: PathTool,
  start: TileCoord,
  end: TileCoord,
  bend: BendDirection,
  tiles: ReadonlyMap<number, TileSnapshot>,
  treasuryCents: number,
) {
  const coords = expandRoadPath(start, end, bend);
  const line = tool === "power_line";
  const preview = previewRoadCost(coords, tiles, treasuryCents, line ? LINE_COST_CENTS : ROAD_COST_CENTS);
  const buildable = new Set(preview.buildableTiles);
  const items: PreviewTileItem[] = coords.map((coord) => ({
    coord,
    status: preview.affordable && buildable.has(coord) ? "valid" : "invalid",
  }));
  const label = line ? "高压线" : "道路";
  const bendLabel = bend === "horizontal_first" ? "先横后竖" : "先竖后横";
  const base = `${label} ${preview.buildableCount} 格 · 预计 ${formatYuan(preview.costCents)} · ${bendLabel}（Tab 翻转）`;
  const text = formatBuildPreviewBanner(base, preview, tiles, treasuryCents);
  return { items, text, insufficient: !preview.affordable, costCents: preview.costCents };
}

export function previewBulldoze(
  start: TileCoord,
  end: TileCoord,
  tiles: ReadonlyMap<number, TileSnapshot>,
) {
  const summary = needsBulldozeConfirm(start, end, tiles, {
    unitRoadCostCents: ROAD_COST_CENTS,
    unitLineCostCents: LINE_COST_CENTS,
    plantCostCents: COAL_COST_CENTS,
    computeCenterCostCents: FACILITIES.ai_compute_center.cost_cents,
    autoFactoryCostCents: FACILITIES.ai_auto_factory.cost_cents,
    waterTowerCostCents: WATER_TOWER_COST_CENTS,
    parkCostCents: FACILITIES.park_small.cost_cents,
  });
  const removable = new Set(summary.removableTiles.map((coord) => coordToTileIndex(coord)));
  const items: PreviewTileItem[] = summary.removableTiles.map((coord) => ({ coord, status: "bulldoze" }));
  for (const coord of expandRectTiles(start, end)) {
    if (!removable.has(coordToTileIndex(coord))) items.push({ coord, status: "invalid" });
  }
  // 预览可能补齐框外的设施格，命令仍只发送原始选区。
  const command = { type: "BulldozeRect", start, end } as const;
  const facilities = [
    summary.hasCore2x2 && "整座核心设施",
    summary.hasWaterTower && FACILITIES.water_tower_s.name,
  ].filter(Boolean).join("和");
  return { ...summary, items, command, facilities };
}

/** 小选区立即拆除，需确认的选区只有在明确确认时才派发一次。 */
export function requestBulldoze(needsConfirm: boolean, dispatch: () => void) {
  if (!needsConfirm) {
    dispatch();
    return null;
  }
  let pending = true;
  return (confirmed: boolean) => {
    if (!pending) return;
    pending = false;
    if (confirmed) dispatch();
  };
}

/** 同步处理按键和指针事件，避免在 React 更新前重复结算同一手势。 */
export function createBuildInput() {
  let rotation = 0;
  let drag: ActiveDragSession | null = null;
  let pending: ReturnType<typeof requestBulldoze> = null;

  function finishConfirm(confirmed = false) {
    const resolve = pending;
    pending = null;
    resolve?.(confirmed);
  }

  return {
    get rotation() { return rotation; },
    get drag() { return drag; },
    get awaitingConfirm() { return pending !== null; },
    reset() {
      drag = null;
      rotation = 0;
      finishConfirm();
    },
    rotate(repeat: boolean) {
      rotation = rotateFacility(rotation, repeat);
    },
    start(tool: BuildTool, coord: TileCoord) {
      // 确认期间的下一次点击只取消旧选区，不能在松手时顺带拆掉另一格。
      if (pending) {
        finishConfirm();
        return null;
      }
      drag = { tool, start: coord, end: coord, bend: "horizontal_first", moved: false };
      return drag;
    },
    move(coord: TileCoord | null) {
      if (!drag || (coord && coord.x === drag.end.x && coord.y === drag.end.y)) return null;
      // 一旦离开按下格，即使回到起点松手也不再算单击。
      drag.moved = true;
      if (!coord) return null;
      drag.end = coord;
      return drag;
    },
    end() {
      const session = drag;
      drag = null;
      return session;
    },
    bulldoze(needsConfirm: boolean, dispatch: () => void) {
      pending = requestBulldoze(needsConfirm, dispatch);
      return pending !== null;
    },
    finishConfirm,
  };
}

export function utilityCommand(
  tool: UtilityTool,
  start: TileCoord,
  end: TileCoord | null,
  bend: BendDirection,
  rotation: number,
  moved = false,
  milestoneMask = 0,
): SimCommand | null {
  if (!end || toolLockHint(tool, milestoneMask)) return null;
  if (tool === "power_line") return { type: "PlacePowerLinePath", start, end, bend };
  // 设施只响应同格单击，拖至其他格松手不建造。
  if (moved || start.x !== end.x || start.y !== end.y) return null;
  return { type: "PlaceBuilding", def_id: tool, anchor: start, rotation };
}

export function utilityFeedback(tool: UtilityTool, result: CommandResult): ToastMessage {
  if (result.error?.type === "Bankrupt") return commandErrorToast(result);
  const rejected = result.rejected_tiles[0];
  const reason = rejected ? describeRejectedReason(rejected.reason, tool) : "";
  if (!result.ok || result.accepted_tiles.length === 0) {
    return { text: reason || describeCommandError(result), tone: "error" };
  }
  const action = tool === "power_line"
    ? `已铺设 ${result.accepted_tiles.length} 格高压线`
    : `已建造${FACILITIES[tool].name}`;
  const skipped = rejected ? ` · 跳过 ${result.rejected_tiles.length} 格（${reason}）` : "";
  return {
    text: `${action}（花费 ${formatYuan(result.total_cost_cents)}）${skipped}`,
    tone: rejected ? "info" : "success",
  };
}

// 兼容已有电力工具调用方。
export type PowerTool = "power_coal_s" | "power_line";
export const previewCoalPlant = previewFacility.bind(null, "power_coal_s");
export { rotateFacility as rotatePlant, utilityCommand as powerCommand, utilityFeedback as powerFeedback };

export function describeRejectedReason(reason: RejectedTile["reason"], tool?: UtilityTool): string {
  switch (reason) {
    case "occupied":
      return tool ? "地块已占用，无法重复建造" : "该地块已有道路或建筑，无法重复铺设";
    case "invalid_terrain":
      return tool ? "该地形不可建造" : "该地形不可铺设道路";
    case "out_of_bounds":
      return tool ? "超出地图边界，无法建造" : "超出地图边界，无法铺设道路";
    case "unknown_def":
      return "未知建筑定义";
    case "locked": {
      const hint = tool && toolLockHint(tool, 0);
      if (hint && isFacilityTool(tool)) return `${FACILITIES[tool].name}尚未解锁，${hint}`;
      return "该功能或建筑尚未解锁";
    }
    case "nothing_to_bulldoze":
      return "选区内没有可拆除的地块";
    case "not_supported_in_version":
      return "当前版本暂不支持该操作";
    default:
      return "该地块暂不可操作";
  }
}

/**
 * 严格按内核 CommandResult 格式化错误提示（12-12 裁定，前端不自行推算金额）
 */
export function commandErrorToast(result: CommandResult): ToastMessage {
  return { text: describeCommandError(result), tone: "error", bankrupt: result.error?.type === "Bankrupt" };
}

export function describeCommandError(result: CommandResult): string {
  if (!result.error) return "操作未生效";
  switch (result.error.type) {
    case "InsufficientFunds":
      return formatShortfall(result.error.needed_cents, result.error.available_cents);
    case "Bankrupt":
      return BANKRUPT_MESSAGE;
    case "TooManyTiles":
      return `单次操作地块过多（${result.error.count} / ${result.error.max}）`;
    case "InvalidArgument":
      return `参数错误：${result.error.message}`;
    case "UnsupportedInVersion":
      return `当前版本暂不支持：${result.error.feature}`;
    default:
      return `操作未生效：${result.error.type}`;
  }
}
