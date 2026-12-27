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
  type PreviewTileItem,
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

export interface ToastMessage {
  text: string;
  tone: "info" | "success" | "error";
}

export const BUILDINGS_DATA = rawBuildingsData as unknown as BuildingsGameDataFile;
const ROAD_BUILDING_DEF = BUILDINGS_DATA.buildings.find((b) => b.def_id === "road_basic");
export const ROAD_COST_CENTS = ROAD_BUILDING_DEF?.cost_cents ?? 10_000;
export const ZONE_COST_CENTS = BUILDINGS_DATA.zone_cost_cents ?? ZONE_UNIT_COST_CENTS;

const COAL_DEF_ID = "power_coal_s";
function buildingCost(defId: string): number {
  const def = BUILDINGS_DATA.buildings.find((b) => b.def_id === defId);
  if (!def) throw new Error(`缺少建筑定义 ${defId}`);
  return def.cost_cents;
}

export const COAL_COST_CENTS = buildingCost(COAL_DEF_ID);
export const LINE_COST_CENTS = buildingCost("power_line");
export type PowerTool = "power_coal_s" | "power_line";
export type PathTool = "road" | "power_line";

export function rotatePlant(rotation: number, repeat = false): number {
  return repeat ? rotation : (rotation + 1) % 4;
}

export function previewCoalPlant(
  anchor: TileCoord,
  rotation: number,
  tiles: ReadonlyMap<number, TileSnapshot>,
  treasuryCents: number,
) {
  const coords = expandRectTiles(anchor, { x: anchor.x + 1, y: anchor.y + 1 });
  const insufficient = treasuryCents < COAL_COST_CENTS;
  // 先判断整个占地，避免越界的 x 被换算成下一行的有效下标。
  let reason = coords.every((coord) => isInMapBounds(coord)) ? "" : "超出地图边界";
  for (const coord of coords) {
    if (reason) break;
    const tile = tiles.get(coordToTileIndex(coord));
    if (!tile) reason = "等待地图加载";
    else if (tile.occupancy === "zone") reason = "地块已有区划";
    else if (tile.occupancy !== "empty" || tile.zone !== null) reason = "地块已占用";
    else if (tile.terrain !== "plain") reason = "地形不可建造";
  }
  const text = [
    `燃煤电站 2×2 · 朝向 ${rotation * 90}°（R 旋转）`,
    formatYuan(COAL_COST_CENTS),
    reason,
    insufficient ? formatShortfall(COAL_COST_CENTS, treasuryCents) : "",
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
  const text = preview.affordable
    ? base
    : `${base} · ${formatShortfall(preview.costCents, treasuryCents)}`;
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
  });
  const removable = new Set(summary.removableTiles.map((coord) => coordToTileIndex(coord)));
  const items: PreviewTileItem[] = summary.removableTiles.map((coord) => ({ coord, status: "bulldoze" }));
  for (const coord of expandRectTiles(start, end)) {
    if (!removable.has(coordToTileIndex(coord))) items.push({ coord, status: "invalid" });
  }
  return { ...summary, items };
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

export function powerCommand(
  tool: PowerTool,
  start: TileCoord,
  end: TileCoord | null,
  bend: BendDirection,
  rotation: number,
): SimCommand | null {
  if (!end) return null;
  if (tool === "power_line") return { type: "PlacePowerLinePath", start, end, bend };
  // 电站只响应同格单击，拖至其他格松手不建造。
  if (start.x !== end.x || start.y !== end.y) return null;
  return { type: "PlaceBuilding", def_id: COAL_DEF_ID, anchor: start, rotation };
}

export function powerFeedback(tool: PowerTool, result: CommandResult): ToastMessage {
  const rejected = result.rejected_tiles[0];
  const reason = rejected ? describeRejectedReason(rejected.reason, tool) : "";
  if (!result.ok || result.accepted_tiles.length === 0) {
    return { text: reason || describeCommandError(result), tone: "error" };
  }
  const action = tool === "power_coal_s" ? "已建造燃煤电站" : `已铺设 ${result.accepted_tiles.length} 格高压线`;
  const skipped = rejected ? ` · 跳过 ${result.rejected_tiles.length} 格（${reason}）` : "";
  return {
    text: `${action}（花费 ${formatYuan(result.total_cost_cents)}）${skipped}`,
    tone: rejected ? "info" : "success",
  };
}

export function describeRejectedReason(reason: RejectedTile["reason"], powerTool?: PowerTool): string {
  switch (reason) {
    case "occupied":
      return powerTool ? "地块已占用，无法重复建造" : "该地块已有道路或建筑，无法重复铺设";
    case "invalid_terrain":
      return powerTool ? "该地形不可建造" : "该地形不可铺设道路";
    case "out_of_bounds":
      return powerTool ? "超出地图边界，无法建造" : "超出地图边界，无法铺设道路";
    case "unknown_def":
      return "未知建筑定义";
    case "locked":
      return "该功能或建筑尚未解锁";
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
