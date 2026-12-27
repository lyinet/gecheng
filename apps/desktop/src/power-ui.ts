import type {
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
  bridge: Pick<SimBridge, "inspectTile">,
  currentEpoch: () => number,
  publish: (view: InspectionView | null) => void,
) {
  let selection: number | null = null;
  let request = 0;

  async function refresh(changedTiles?: readonly TileSnapshot[]) {
    if (selection === null) return;
    const index = selection;
    const epoch = currentEpoch();
    const id = ++request;
    // 拆除帧已确认该格为空，立即作废在途查询，避免等待下一 Tick 或 IPC 往返。
    if (changedTiles?.some((tile) => tile.index === index && tile.occupancy === "empty")) {
      publish(emptyInspection(index));
      return;
    }
    const isCurrent = () => id === request && epoch === currentEpoch();
    try {
      const result = await bridge.inspectTile(index);
      if (isCurrent() && result.city_epoch === epoch && result.index === index) {
        publish(inspectionView(result));
      }
    } catch {
      if (isCurrent()) publish(emptyInspection(index, "地块信息查询失败，请重新选择地块"));
    }
  }

  return {
    select(index: number) {
      selection = index;
      publish(emptyInspection(index, "正在查询地块信息…"));
      return refresh();
    },
    refresh,
    clear() {
      request += 1;
      selection = null;
      publish(null);
    },
  };
}
