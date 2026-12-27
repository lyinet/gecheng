import { describe, expect, it, vi } from "vitest";
import { MockSimBridge, type TileInspection } from "@gecheng/shared-protocol";
import { createTileInspector, powerHud, waterHud, type InspectionView } from "../../apps/desktop/src/power-ui";

const occupied: TileInspection = {
  city_epoch: 2, state_seq: 3, index: 65,
  water: null,
  power: {
    component_id: 1, supply: 0, demand: 10, allocated: 0, has_outage: true, is_island_outage: true,
    building: { building_id: 66, anchor_index: 65, is_source: false, powered: false, is_unpowered_load: true },
  },
};
const empty = { ...occupied, index: 0, power: null };

describe("顶栏供需与告警", () => {
  it("供大于求也按缺电标志提示，不从告警数或供需差值推断原因", async () => {
    const { hud } = await new MockSimBridge().getFullSnapshot();
    const surplus = { ...hud, power_supply: 1000, power_demand: 100 };
    expect(powerHud(surplus)).toEqual({ totals: "1000 / 100", warning: null });
    expect(powerHud({ ...surplus, power_outage: true }).warning).toBe("有建筑缺电");
    expect(powerHud({ ...surplus, power_outage: true, alerts_count: 1 }).warning).toBe("有建筑缺电");
    expect(powerHud({ ...surplus, alerts_count: 1 }).warning).toBeNull();
    const waterOnly = { ...surplus, power_outage: false, water_outage: true, alerts_count: 1 };
    expect(powerHud(waterOnly).warning).toBeNull();
    expect(waterHud(waterOnly).warning).toBe("有建筑缺水");
    expect(powerHud({ ...surplus, power_supply: 0 }).warning).toBeNull();
  });
});

describe("电力检查器", () => {
  it("建筑、线路和空地切换后只保留本次查询字段，刷新消费内核标志", async () => {
    const bridge = new MockSimBridge();
    bridge.controller.reset({ cityEpoch: 2 });
    bridge.controller.setTileInspection(occupied);
    const publish = vi.fn<(view: InspectionView | null) => void>();
    const inspector = createTileInspector(bridge, () => 2, publish);
    await inspector.select(65);
    const rows = () => Object.fromEntries(publish.mock.lastCall![0]!.rows);
    expect(rows()).toEqual({
      "分量 ID": 1, "供给 / 需求": "0 / 10", "已分配": 0, "分量缺电": "是", "孤岛缺电": "是",
      "建筑 ID": 66, "源设施": "否", "已供电": "否", "缺电负荷": "是",
    });
    const source = { ...occupied.power!.building!, is_source: true, is_unpowered_load: false };
    bridge.controller.setTileInspection({
      ...occupied, power: { ...occupied.power!, is_island_outage: false, building: source },
    });
    await inspector.refresh();
    expect(rows()).toMatchObject({ "孤岛缺电": "否", "源设施": "是", "已供电": "否", "缺电负荷": "否" });
    bridge.controller.setTileInspection({ ...occupied, power: { ...occupied.power!, building: null } });
    await inspector.refresh();
    expect(rows()).not.toHaveProperty("建筑 ID");
    expect(rows()).toHaveProperty("分量 ID");
    const change = inspector.select(0);
    expect(rows()).toEqual({});
    await change;
    expect(publish.mock.lastCall![0]).toEqual({ index: 0, rows: [], waterRows: [], message: "此地块暂无电力信息或供水信息" });
  });

  it("旧选择的迟到响应、同格旧刷新、异城响应和关闭后的结果全部丢弃", async () => {
    let epoch = 2;
    const requests: ((value: TileInspection) => void)[] = [];
    const inspectTile = vi.fn(() => new Promise<TileInspection>((resolve) => requests.push(resolve)));
    const publish = vi.fn();
    const inspector = createTileInspector({ inspectTile }, () => epoch, publish);
    const previous = inspector.select(65);
    const next = inspector.select(0);
    requests[1]!(empty);
    await next;
    publish.mockClear();
    requests[0]!(occupied);
    await previous;
    expect(publish).not.toHaveBeenCalled();
    const first = inspector.refresh();
    const second = inspector.refresh();
    requests[3]!({ ...empty, city_epoch: 1 });
    requests[2]!(empty);
    await first;
    await second;
    expect(publish).not.toHaveBeenCalled();
    const beforeSwitch = inspector.refresh();
    epoch = 3;
    requests[4]!(empty);
    await beforeSwitch;
    expect(publish).not.toHaveBeenCalled();
    const closing = inspector.refresh();
    inspector.clear();
    requests[5]!({ ...empty, city_epoch: 3 });
    await closing;
    await inspector.refresh();
    expect(publish).toHaveBeenCalledTimes(1);
    expect(publish).toHaveBeenCalledWith(null);
    expect(inspectTile).toHaveBeenCalledTimes(6);
  });
});

describe("选中地块的状态帧刷新", () => {
  it("地块被拆空立即清空旧明细，未完成的旧查询不能恢复明细，后续仍能刷新", async () => {
    const publish = vi.fn();
    let resolve!: (value: TileInspection) => void;
    const inspectTile = vi.fn()
      .mockResolvedValueOnce(occupied)
      .mockImplementationOnce(() => new Promise<TileInspection>((done) => { resolve = done; }))
      .mockResolvedValueOnce(occupied);
    const inspector = createTileInspector({ inspectTile }, () => 2, publish);
    await inspector.select(65);
    expect(publish.mock.lastCall![0].rows).toHaveLength(9);
    const pending = inspector.refresh();
    const { tiles } = await new MockSimBridge().getFullSnapshot();
    await inspector.refresh([tiles[65]!]);
    const cleared = { index: 65, rows: [], waterRows: [], message: "此地块暂无电力信息或供水信息" };
    expect(publish.mock.lastCall![0]).toEqual(cleared);
    resolve(occupied);
    await pending;
    expect(publish.mock.lastCall![0]).toEqual(cleared);
    await inspector.refresh([{ ...tiles[65]!, occupancy: "building", building_id: 66 }]);
    expect(publish.mock.lastCall![0].rows).toHaveLength(9);
  });

  it("同一格新刷新返回 null 后，旧刷新成功或失败都不能覆盖空地", async () => {
    for (const fail of [false, true]) {
      const publish = vi.fn();
      let finish!: () => void;
      const inspectTile = vi.fn()
        .mockResolvedValueOnce(occupied)
        .mockImplementationOnce(() => new Promise<TileInspection>((resolve, reject) => {
          finish = () => fail ? reject(new Error("旧请求失败")) : resolve(occupied);
        }))
        .mockResolvedValueOnce({ ...empty, index: 65 });
      const inspector = createTileInspector({ inspectTile }, () => 2, publish);
      await inspector.select(65);
      const previous = inspector.refresh();
      await inspector.refresh();
      expect(publish.mock.lastCall![0]).toEqual({ index: 65, rows: [], waterRows: [], message: "此地块暂无电力信息或供水信息" });
      publish.mockClear();
      finish();
      await previous;
      expect(publish).not.toHaveBeenCalled();
    }
  });
});
