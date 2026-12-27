import type { HudSnapshot, SimBridge, TileInspection, TileSnapshot } from "@gecheng/shared-protocol";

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
