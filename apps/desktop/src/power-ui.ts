import type {
  HudSnapshot,
  PowerOverlay,
  SimBridge,
  StateFrame,
  TileInspection,
  TileSnapshot,
} from "@gecheng/shared-protocol";

/** 快照和帧共用同一版本记录。重置保留开关偏好，等新城市的快照到达再取图。 */
export function createPowerOverlayController(
  bridge: Pick<SimBridge, "getOverlay">,
  publish: (cells: Uint8Array | null) => void,
) {
  let enabled = false;
  let epoch: number | null = null;
  let revision: number | null = null;
  let request = 0;

  function clear() {
    request += 1;
    publish(null);
  }

  async function pull() {
    if (!enabled || epoch === null) return;
    const id = ++request;
    const city = epoch;
    let overlay: PowerOverlay;
    try {
      overlay = await bridge.getOverlay("power");
    } catch {
      // 查询失败时移除旧着色，等版本变化或重新开启再试。
      if (id === request) publish(null);
      return;
    }
    if (id === request && city === epoch && overlay.city_epoch === city) {
      publish(overlay.cells);
    }
  }

  return {
    get enabled() {
      return enabled;
    },
    get revision() {
      return revision;
    },
    setEnabled(next: boolean) {
      if (next === enabled) return;
      enabled = next;
      if (enabled) return pull();
      clear();
    },
    sync({ city_epoch, overlay_rev }: Pick<StateFrame, "city_epoch" | "overlay_rev">) {
      if (epoch === city_epoch && revision === overlay_rev) return;
      if (epoch !== null && epoch !== city_epoch) clear();
      epoch = city_epoch;
      revision = overlay_rev;
      if (enabled) return pull();
    },
    reset() {
      epoch = null;
      revision = null;
      clear();
    },
  };
}

export function powerHud(hud: HudSnapshot | null) {
  return {
    totals: hud ? `${hud.power_supply} / ${hud.power_demand}` : "– / –",
    warning: hud && (hud.power_outage || hud.alerts_count > 0) ? "有建筑缺电" : null,
  };
}

export interface InspectionView {
  index: number;
  message?: string;
  rows: [string, number | string][];
}

function emptyInspection(index: number): InspectionView {
  return { index, message: "此地块暂无电力信息", rows: [] };
}

function inspectionView({ index, power }: TileInspection): InspectionView {
  if (!power) return emptyInspection(index);
  const yesNo = (value: boolean) => value ? "是" : "否";
  const rows: InspectionView["rows"] = [
    ["分量 ID", power.component_id],
    ["供给 / 需求", `${power.supply} / ${power.demand}`],
    ["已分配", power.allocated],
    ["分量缺电", yesNo(power.has_outage)],
    ["孤岛缺电", yesNo(power.is_island_outage)],
  ];
  const building = power.building;
  if (building) {
    rows.push(
      ["建筑 ID", building.building_id],
      ["源设施", yesNo(building.is_source)],
      ["已供电", yesNo(building.powered)],
      ["缺电负荷", yesNo(building.is_unpowered_load)],
    );
  }
  return { index, rows };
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
      if (isCurrent()) publish({ index, message: "电力信息查询失败，请重新选择地块", rows: [] });
    }
  }

  return {
    select(index: number) {
      selection = index;
      publish({ index, message: "正在查询电力信息…", rows: [] });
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
