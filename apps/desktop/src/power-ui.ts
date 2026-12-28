import type {
  BuildingInspection,
  HudSnapshot,
  OverlayLayer,
  OverlaySnapshot,
  PowerInspection,
  SimBridge,
  StateFrame,
  TileInspection,
  TileSnapshot,
  WaterInspection,
} from "@gecheng/shared-protocol";

/** 快照和帧共用同一版本记录。重置保留开关偏好，等新城市的快照到达再取图。 */
export function createUtilityOverlayController(
  bridge: Pick<SimBridge, "getOverlay">,
  publish: (layer: OverlayLayer, cells: Uint8Array | null) => void,
  clearLayer: (layer: OverlayLayer | null) => void = (layer) => {
    if (layer) publish(layer, null);
  },
) {
  let activeLayer: OverlayLayer | null = null;
  let epoch: number | null = null;
  let revision: number | null = null;
  let request = 0;

  function clear(layer = activeLayer) {
    request += 1;
    clearLayer(layer);
  }

  async function pull() {
    const layer = activeLayer;
    if (!layer || epoch === null) return;
    const id = ++request;
    const city = epoch;
    let overlay: OverlaySnapshot;
    try {
      overlay = await bridge.getOverlay(layer);
    } catch {
      // 查询失败时移除旧着色，等版本变化或重新开启再试。
      if (id === request) clearLayer(layer);
      return;
    }
    if (id === request && city === epoch && overlay.city_epoch === city) {
      publish(layer, overlay.cells);
    }
  }

  return {
    get activeLayer() {
      return activeLayer;
    },
    get revision() {
      return revision;
    },
    select(next: OverlayLayer | null, { deferUntilSnapshot = false } = {}) {
      const previous = activeLayer;
      if (next === previous) return;
      activeLayer = next;
      if (previous) clear(previous);
      if (!next) return;
      if (deferUntilSnapshot) {
        // 跳帧重同步时只记选择。即使快照版本不变，新选择也需要首次拉取。
        revision = null;
        return;
      }
      return pull();
    },
    sync({ city_epoch, overlay_rev }: Pick<StateFrame, "city_epoch" | "overlay_rev">) {
      if (epoch === city_epoch && revision === overlay_rev) return;
      if (epoch !== null && epoch !== city_epoch) clear();
      epoch = city_epoch;
      revision = overlay_rev;
      if (activeLayer) return pull();
    },
    reset() {
      epoch = null;
      revision = null;
      clear();
    },
  };
}

/** 保留原电力开关接口，沿用同一套请求与纪元校验。 */
export function createPowerOverlayController(
  bridge: Pick<SimBridge, "getOverlay">,
  publish: (cells: Uint8Array | null) => void,
) {
  // 旧接口在关闭状态下重置或换城也会通知清空。
  const controller = createUtilityOverlayController(bridge, (_, cells) => publish(cells), () => publish(null));
  return {
    get enabled() { return controller.activeLayer === "power"; },
    get revision() { return controller.revision; },
    setEnabled: (enabled: boolean) => controller.select(enabled ? "power" : null),
    sync: controller.sync,
    reset: controller.reset,
  };
}

export function powerHud(hud: HudSnapshot | null) {
  return {
    totals: hud ? `${hud.power_supply} / ${hud.power_demand}` : "– / –",
    warning: hud?.power_outage ? "有建筑缺电" : null,
  };
}

export function waterHud(hud: HudSnapshot | null) {
  return {
    totals: hud ? `${hud.water_supply} / ${hud.water_demand}` : "– / –",
    warning: hud?.water_outage ? "有建筑缺水" : null,
  };
}

type InspectionRows = [string, number | string][];

export interface InspectionView {
  index: number;
  message?: string;
  rows: InspectionRows;
  waterRows: InspectionRows;
  building?: BuildingInspection;
  buildingError?: string;
}

function emptyInspection(index: number, message = "此地块暂无电力信息或供水信息"): InspectionView {
  return { index, message, rows: [], waterRows: [] };
}

function networkRows(network: PowerInspection | WaterInspection, resource: "电" | "水"): InspectionRows {
  const yesNo = (value: boolean) => value ? "是" : "否";
  const rows: InspectionRows = [
    ["分量 ID", network.component_id],
    ["供给 / 需求", `${network.supply} / ${network.demand}`],
    ["已分配", network.allocated],
    [`分量缺${resource}`, yesNo(network.has_outage)],
    [`孤岛缺${resource}`, yesNo(network.is_island_outage)],
  ];
  const building = network.building;
  if (!building) return rows;
  rows.push(["建筑 ID", building.building_id]);
  if ("watered" in building) {
    rows.push(
      ["水塔源设施", yesNo(building.is_source)],
      ["已供水", yesNo(building.watered)],
      ["缺水负荷", yesNo(building.is_unwatered_load)],
    );
  } else {
    rows.push(
      ["源设施", yesNo(building.is_source)],
      ["已供电", yesNo(building.powered)],
      ["缺电负荷", yesNo(building.is_unpowered_load)],
    );
  }
  return rows;
}

function inspectionView({ index, power, water }: TileInspection): InspectionView {
  if (!power && !water) return emptyInspection(index);
  return {
    index,
    rows: power ? networkRows(power, "电") : [],
    waterRows: water ? networkRows(water, "水") : [],
  };
}

/** 每次选择、刷新或关闭都会使之前的请求失效，包括对同一格的重复查询。 */
export function createTileInspector(
  bridge: Pick<SimBridge, "inspectTile"> & Partial<Pick<SimBridge, "inspectBuilding">>,
  currentEpoch: () => number,
  publish: (view: InspectionView | null) => void,
) {
  let selection: number | null = null;
  let selectedTile: TileSnapshot | undefined;
  let networkOnly = false;
  let request = 0;

  function clear() {
    request += 1;
    selection = null;
    selectedTile = undefined;
    networkOnly = false;
    publish(null);
  }

  async function refresh(changedTiles?: readonly TileSnapshot[]) {
    if (selection === null) return;
    const index = selection;
    const epoch = currentEpoch();
    const id = ++request;
    const changed = changedTiles?.find((tile) => tile.index === index);
    if (selectedTile && changed) selectedTile = changed;
    // 空地立即收起建筑详情。仅查看管网时保留原有的无分量提示。
    if ((changed ?? selectedTile)?.occupancy === "empty") {
      if (selectedTile && !networkOnly) clear();
      else publish(emptyInspection(index));
      return;
    }

    const buildingTile = selectedTile?.occupancy === "building" ? selectedTile : null;
    const [network, detail] = await Promise.allSettled([
      bridge.inspectTile(index),
      buildingTile ? bridge.inspectBuilding?.(index) : null,
    ]);
    if (id !== request || epoch !== currentEpoch()) return;
    const matches = (result: TileInspection | BuildingInspection) =>
      result.city_epoch === epoch && result.index === index;
    if (network.status === "fulfilled" && !matches(network.value)) return;
    const view = network.status === "fulfilled"
      ? inspectionView(network.value)
      : emptyInspection(index, "地块信息查询失败，请重新选择地块");
    const hasNetwork = view.rows.length > 0 || view.waterRows.length > 0;
    if (detail.status === "rejected") {
      view.buildingError = "建筑信息查询失败，请重新选择建筑";
    } else if (detail.value) {
      const building = detail.value;
      if (!matches(building) || (buildingTile?.building_id != null && buildingTile.building_id !== building.building_id)) return;
      view.building = building;
    } else if (buildingTile && !hasNetwork && network.status === "fulfilled") {
      clear();
      return;
    }
    networkOnly = hasNetwork && !view.building && !view.buildingError;
    publish(view);
  }

  return {
    select(index: number, tile?: TileSnapshot) {
      selection = index;
      selectedTile = tile;
      if (tile?.occupancy === "empty") return refresh();
      networkOnly = false;
      publish(emptyInspection(index, "正在查询地块信息…"));
      return refresh();
    },
    syncFrame({ hud, dirty_tiles }: StateFrame, previous: HudSnapshot | null, revisionChanged: boolean) {
      // K1 日结可能只改变建筑分值或连续天数，地块和图层版本均不变。
      const scoresChanged = previous?.day !== hud.day ||
        previous.tax_r !== hud.tax_r || previous.tax_c !== hud.tax_c ||
        previous.tax_i !== hud.tax_i || previous.happiness_avg !== hud.happiness_avg;
      if (dirty_tiles.length > 0 || revisionChanged || scoresChanged) return refresh(dirty_tiles);
    },
    refresh,
    clear,
  };
}
