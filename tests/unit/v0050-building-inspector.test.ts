import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";
import { MockSimBridge, type BuildingInspection, type TileSnapshot } from "@gecheng/shared-protocol";
import { createTileInspector, type InspectionView } from "../../apps/desktop/src/power-ui";
import { TileInspectorPanel } from "../../apps/desktop/src/utility-panels";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

const home: BuildingInspection = {
  city_epoch: 1, state_seq: 8, index: 65, building_id: 12, anchor_index: 65,
  def_id: "res_lv2", level: 2, abandoned: false,
  residents: 14, resident_capacity: 20, jobs: 0, job_capacity: 0,
  powered: true, watered: false, land_value: 63, pollution: 14,
  good_days: 0, bad_days: 3, recover_days: 0,
  satisfaction: { tax: 0, utilities: -10, pollution: -3, employment: 8, park: 16, policy: -5, total: 66 },
};
const tile: TileSnapshot = {
  index: home.index, terrain: "plain", occupancy: "building", def_id: home.def_id, zone: "residential",
  level: 2, building_id: home.building_id, is_anchor: true, road_mask: 0, flags: 0, rotation: 0,
};

function setup() {
  const bridge = new MockSimBridge();
  bridge.controller.setBuildingInspection(home);
  const inspectBuilding = vi.spyOn(bridge, "inspectBuilding");
  const inspectTile = vi.spyOn(bridge, "inspectTile");
  const publish = vi.fn<(view: InspectionView | null) => void>();
  const inspector = createTileInspector(bridge, () => 1, publish);
  const view = () => publish.mock.lastCall![0];
  function html(): string {
    return renderToStaticMarkup(createElement(TileInspectorPanel, { view: view(), onClose: inspector.clear }));
  }
  return { bridge, inspectBuilding, inspectTile, inspector, publish, view, html };
}

describe("建筑检查器展示", () => {
  it("住宅显示当前/容量、水电、环境和逐项带符号分值，同时保留管网详情", async () => {
    const { bridge, inspector, html } = setup();
    bridge.controller.setTileInspection({
      city_epoch: 1, state_seq: 8, index: home.index, water: null,
      power: { component_id: 2, supply: 30, demand: 10, allocated: 10, has_outage: false, is_island_outage: false, building: null },
    });
    await inspector.select(tile.index, tile);
    const panel = html();
    expect(panel).toMatch(/<aside\b[^>]*data-testid="power-inspector"[^>]*>.*<section\b[^>]*data-testid="building-inspector"/);
    for (const text of [
      'aria-label="关闭检查器"', "住宅 2 级", "未荒废", "Lv2",
      "满意度 · 总分 66 / 100", "不良 3 天", "供电与供水网络", "30 / 10",
    ]) expect(panel).toContain(text);
    for (const [key, value] of Object.entries({
      居民: "14 / 20", 供电: "已供电", 供水: "缺水", 地价: "63", 污染: "14",
    })) expect(panel).toContain(`<dt>${key}</dt><dd>${value}</dd>`);
    expect(panel).not.toContain("<dt>岗位</dt>");
    for (const [key, value] of Object.entries({
      税率: "0", 水电: "-10", 污染: "-3", 就业: "+8", 公园: "+16", 政策: "-5",
    })) expect(panel).toContain(`<dt>${key}</dt><dd data-sign="${Math.sign(Number(value))}">${value}</dd>`);
  });

  it("只有管网数据的建筑仍可通过 power-inspector 直接查看供水区域", async () => {
    const { bridge, inspector, html } = setup();
    bridge.controller.setBuildingInspection(null);
    bridge.controller.setTileInspection({
      city_epoch: 1, state_seq: 8, index: home.index, power: null,
      water: { component_id: 3, supply: 200, demand: 80, allocated: 80, has_outage: false, is_island_outage: false, building: null },
    });
    await inspector.select(tile.index, tile);
    const panel = html();
    expect(panel).toMatch(/<aside\b[^>]*data-testid="power-inspector"[^>]*>.*<section aria-label="供水">/);
    expect(panel).toContain("<dt>供给 / 需求</dt><dd>200 / 80</dd>");
    expect(panel).not.toMatch(/building-inspector|<details/);
  });

  it.each(["com_lv3", "ind_lv3"])("%s 荒废时保留岗位容量，经营适宜度零分仍显示", async (def_id) => {
    const { bridge, inspector, html } = setup();
    bridge.controller.setBuildingInspection({
      ...home, def_id, level: 3, abandoned: true, residents: 0, resident_capacity: 0,
      jobs: 0, job_capacity: 32, powered: false, watered: true, recover_days: 4,
      satisfaction: { ...home.satisfaction!, total: 0 },
    });
    await inspector.select(tile.index, { ...tile, def_id, level: 3 });
    const panel = html();
    expect(panel).toContain('data-abandoned="true">已荒废');
    expect(panel).toContain("Lv3");
    expect(panel).toContain("<dt>岗位</dt><dd>0 / 32</dd>");
    expect(panel).not.toContain("<dt>居民</dt>");
    expect(panel).toContain("经营适宜度 · 总分 0 / 100");
    expect(panel).toContain("恢复 4 天");
    expect(panel).toContain("缺电");
    expect(panel).toContain("已供水");
  });

  it.each(["park_small", "water_tower_s", "power_coal_s"])("%s 无满意度，未分配的水电不误报断供", async (def_id) => {
    const { bridge, inspector, inspectBuilding, html } = setup();
    const index = def_id === "power_coal_s" ? 130 : 65;
    bridge.controller.setBuildingInspection({
      ...home, index, def_id, level: 1, residents: 0, resident_capacity: 0,
      powered: null, watered: null, satisfaction: null,
    });
    await inspector.select(index, { ...tile, index, def_id, is_anchor: index === 65 });
    expect(inspectBuilding).toHaveBeenCalledWith(index);
    const panel = html();
    expect(panel).toContain("市政建筑不计算满意度");
    expect(panel).toContain("<dt>锚点</dt><dd>(1, 1)</dd>");
    expect(panel.match(/未分配或不适用/g)).toHaveLength(2);
    expect(panel).not.toMatch(/缺水|缺电|总分|<dt>税率|暂无电力信息/);
    if (index === 130) expect(panel).toContain("建筑检查 · (2, 2)");
    if (def_id === "park_small") expect(panel).toContain("街心公园");
  });
});

describe("建筑检查器选择与刷新", () => {
  it.each([
    { good_days: 1, bad_days: 0, recover_days: 0 },
    { good_days: 0, bad_days: 4, recover_days: 0 },
    { good_days: 0, bad_days: 0, recover_days: 2 },
  ])("无脏格、图层和综合满意度不变时，跨日刷新建筑环境、分值和计数 %o", async (days) => {
    const { bridge, inspector, inspectBuilding, html } = setup();
    const { hud, city_epoch, overlay_rev } = await bridge.getFullSnapshot();
    const previous = { ...hud, happiness_avg: 66 };
    const frame = { city_epoch, state_seq: 9, overlay_rev, hud: { ...previous, tick: previous.tick + 1 }, dirty_tiles: [] };
    await inspector.select(tile.index, tile);
    bridge.controller.setBuildingInspection({
      ...home, ...days, state_seq: 10, pollution: 24, land_value: 57,
      satisfaction: { ...home.satisfaction!, pollution: -6, total: 63 },
    });
    await inspector.syncFrame(frame, previous, false);
    expect(inspectBuilding).toHaveBeenCalledTimes(1);

    const nextDay = { ...frame.hud, day: previous.day + 1, tick: frame.hud.tick + 1 };
    await inspector.syncFrame({ ...frame, state_seq: 10, hud: nextDay }, frame.hud, false);
    expect(inspectBuilding).toHaveBeenCalledTimes(2);
    const panel = html();
    expect(panel).toContain("<dt>污染</dt><dd>24</dd>");
    expect(panel).toContain("<dt>地价</dt><dd>57</dd>");
    expect(panel).toContain('<dt>污染</dt><dd data-sign="-1">-6</dd>');
    expect(panel).toContain("满意度 · 总分 63 / 100");
    expect(panel).toContain(`连续达标 ${days.good_days} 天 · 不良 ${days.bad_days} 天 · 恢复 ${days.recover_days} 天`);

    inspector.clear();
    await inspector.syncFrame({ ...frame, state_seq: 11, hud: { ...nextDay, day: nextDay.day + 1 } }, nextDay, false);
    expect(inspectBuilding).toHaveBeenCalledTimes(2);
  });

  it("点击空地直接收起，无效查询不回填，关窗后不再刷新", async () => {
    const { inspector, view, inspectBuilding, inspectTile, bridge } = setup();
    const { tiles } = await bridge.getFullSnapshot();
    await inspector.select(tile.index, tile);
    expect(view()?.building).toEqual(home);
    await inspector.select(0, tiles[0]);
    expect(view()).toBeNull();
    expect(inspectBuilding).toHaveBeenCalledTimes(1);
    expect(inspectTile).toHaveBeenCalledTimes(1);
    bridge.controller.setBuildingInspection(null);
    await inspector.select(tile.index, tile);
    expect(view()).toBeNull();
    await inspector.refresh();
    expect(inspectBuilding).toHaveBeenCalledTimes(2);
  });

  it("道路只查管网，重新选择建筑后能刷新分值，供电查询失败仍能看建筑", async () => {
    const { inspector, view, inspectBuilding, inspectTile, bridge } = setup();
    await inspector.select(5, { ...tile, index: 5, occupancy: "road" });
    expect(inspectBuilding).not.toHaveBeenCalled();
    inspectTile.mockRejectedValueOnce(new Error("查询失败"));
    await inspector.select(tile.index, tile);
    expect(view()?.building).toEqual(home);
    bridge.controller.setBuildingInspection({ ...home, bad_days: 4, satisfaction: { ...home.satisfaction!, policy: 2, total: 73 } });
    await inspector.refresh([]);
    expect(view()?.building).toMatchObject({ bad_days: 4, satisfaction: { policy: 2, total: 73 } });
    inspectBuilding.mockRejectedValueOnce(new Error("查询失败"));
    await inspector.refresh();
    expect(view()?.building).toBeUndefined();
    expect(view()?.buildingError).toContain("建筑信息查询失败");
  });

  it.each(["关闭", "拆除", "切换", "刷新"])("%s 后丢弃在途请求", async (action) => {
    const { inspector, publish, bridge, inspectBuilding, view } = setup();
    await inspector.select(tile.index, tile);
    let finish!: (value: BuildingInspection) => void;
    inspectBuilding.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const old = inspector.refresh();
    if (action === "关闭") {
      inspector.clear();
      await inspector.refresh();
      expect(view()).toBeNull();
    } else if (action === "拆除") {
      const { tiles } = await bridge.getFullSnapshot();
      await inspector.refresh([tiles[tile.index]!]);
      expect(view()).toBeNull();
    } else if (action === "切换") {
      bridge.controller.setBuildingInspection({ ...home, index: 66 });
      await inspector.select(66, { ...tile, index: 66 });
      expect(view()?.building?.index).toBe(66);
    } else {
      bridge.controller.setBuildingInspection(null);
      await inspector.refresh();
      expect(view()).toBeNull();
    }
    publish.mockClear();
    finish(home);
    await old;
    expect(publish).not.toHaveBeenCalled();
  });

  it.each([{ city_epoch: 2 }, { index: 66 }, { building_id: 13 }])("拒绝错城、错格或错建筑的响应 %o", async (mismatch) => {
    const { inspector, inspectBuilding, view } = setup();
    inspectBuilding.mockResolvedValueOnce({ ...home, ...mismatch });
    await inspector.select(tile.index, tile);
    expect(view()?.building).toBeUndefined();
  });
});
