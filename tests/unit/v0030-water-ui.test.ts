import { createRequire } from "node:module";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MockSimBridge, type TileInspection, type WaterInspection } from "@gecheng/shared-protocol";
import { App } from "../../apps/desktop/src/App";
import { createTileInspector, type InspectionView } from "../../apps/desktop/src/power-ui";
import { TileInspectorPanel, UtilityHud } from "../../apps/desktop/src/utility-panels";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

afterEach(() => vi.unstubAllGlobals());

describe("水塔工具栏与水电 HUD", () => {
  it("工具栏保留激活标记并展示水塔造价，初始水电供需均为空", () => {
    vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
    const html: string = renderToStaticMarkup(createElement(App));
    const towers = html.match(/<button\b[^>]*data-testid="tool-water-tower"[^>]*>[^<]*<\/button>/g);
    expect(towers).toHaveLength(1);
    expect(towers![0]).toContain('data-active="false"');
    expect(towers![0]).toContain("市政水塔（¥2,000）");
    expect(html).toMatch(/data-testid="toggle-power-overlay" data-active="false" aria-pressed="false"/);
    expect(html).toContain('data-testid="hud-power">– / –');
    expect(html).toContain('data-testid="hud-water">– / –');
    expect(html).not.toContain('data-testid="hud-water-outage"');
    expect(html).not.toContain('data-testid="hud-power-outage"');
  });

  it.each([
    { name: "正常", power: false, water: false, count: 0 },
    { name: "仅停电", power: true, water: false, count: 1 },
    { name: "仅缺水", power: false, water: true, count: 1 },
    { name: "同时停电和缺水", power: true, water: true, count: 2 },
    { name: "只有告警总数", power: false, water: false, count: 1 },
  ])("$name 时按独立标志显示供需和告警", async ({ power, water, count }) => {
    const { hud } = await new MockSimBridge().getFullSnapshot();
    const html: string = renderToStaticMarkup(createElement(UtilityHud, {
      hud: {
        ...hud, power_supply: 1000, power_demand: 50, water_supply: 600, water_demand: 70,
        power_outage: power, water_outage: water, alerts_count: count,
      },
    }));
    expect(html).toContain("电力供给 / 需求");
    expect(html).toContain('data-testid="hud-power">1000 / 50');
    expect(html).toContain('data-testid="hud-water">600 / 70');
    expect(html.includes('data-testid="hud-power-outage"')).toBe(power);
    expect(html.includes("有建筑缺电")).toBe(power);
    expect(html.includes('data-testid="hud-water-outage"')).toBe(water);
    expect(html.includes("有建筑缺水")).toBe(water);
    expect(html.match(/role="status"/g) ?? []).toHaveLength(Number(power) + Number(water));
  });
});

const network: WaterInspection = {
  component_id: 3, supply: 600, demand: 610, allocated: 600,
  has_outage: true, is_island_outage: false, building: null,
};
const road: TileInspection = { city_epoch: 1, state_seq: 1, index: 64, power: null, water: network };
const building = { building_id: 42, anchor_index: 65, is_source: false, watered: true, is_unwatered_load: false };
const occupied: TileInspection = {
  ...road, index: 65,
  power: {
    component_id: 7, supply: 1000, demand: 10, allocated: 10,
    has_outage: false, is_island_outage: false,
    building: { building_id: 42, anchor_index: 65, is_source: false, powered: true, is_unpowered_load: false },
  },
  water: { ...network, building },
};

function renderPanel(view: InspectionView): string {
  return renderToStaticMarkup(createElement(TileInspectorPanel, { view, onClose: vi.fn() }));
}

describe("供水地块检查器", () => {
  it("只有供水的道路也显示分量，切换到水塔后展示源设施，空地清空", async () => {
    const bridge = new MockSimBridge();
    const publish = vi.fn<(view: InspectionView | null) => void>();
    const inspector = createTileInspector(bridge, () => 1, publish);
    const view = () => publish.mock.lastCall![0]!;
    bridge.controller.setTileInspection(road);
    await inspector.select(64);
    expect(view().rows).toEqual([]);
    expect(Object.fromEntries(view().waterRows)).toEqual({
      "分量 ID": 3, "供给 / 需求": "600 / 610", "已分配": 600, "分量缺水": "是", "孤岛缺水": "否",
    });
    const html = renderPanel(view());
    expect(html).toContain('data-testid="power-inspector"');
    expect(html).toContain("<h3>供水</h3>");
    expect(html).not.toContain("<h3>供电</h3>");
    expect(html).not.toContain("建筑 ID");
    bridge.controller.setTileInspection({
      ...occupied, water: { ...network, building: { ...building, is_source: true } },
    });
    const next = inspector.select(65);
    expect(view().waterRows).toEqual([]);
    await next;
    expect(Object.fromEntries(view().waterRows)).toMatchObject({
      "建筑 ID": 42, "水塔源设施": "是", "已供水": "是", "缺水负荷": "否",
    });
    await inspector.select(0);
    expect(view()).toEqual({ index: 0, message: "此地块暂无电力信息或供水信息", rows: [], waterRows: [] });
    expect(renderPanel(view())).not.toContain("<dd>");
  });

  it("同一建筑分别展示水电分量，刷新后按建筑和孤岛标志显示缺水", async () => {
    const bridge = new MockSimBridge();
    const publish = vi.fn<(view: InspectionView | null) => void>();
    const inspector = createTileInspector(bridge, () => 1, publish);
    const view = () => publish.mock.lastCall![0]!;
    bridge.controller.setTileInspection(occupied);
    await inspector.select(65);
    const html = renderPanel(view());
    expect(html).toContain("<h3>供电</h3>");
    expect(html).toContain("<h3>供水</h3>");
    expect(html).toContain("<dt>已供电</dt><dd>是</dd>");
    expect(html).toContain("<dt>已供水</dt><dd>是</dd>");
    expect(Object.fromEntries(view().rows)).toMatchObject({ "分量 ID": 7, "分量缺电": "否" });
    expect(Object.fromEntries(view().waterRows)).toEqual({
      "分量 ID": 3, "供给 / 需求": "600 / 610", "已分配": 600, "分量缺水": "是", "孤岛缺水": "否",
      "建筑 ID": 42, "水塔源设施": "否", "已供水": "是", "缺水负荷": "否",
    });
    bridge.controller.setTileInspection({
      ...occupied,
      water: {
        ...network, supply: 0, allocated: 0, is_island_outage: true,
        building: { ...building, watered: false, is_unwatered_load: true },
      },
    });
    await inspector.refresh();
    expect(Object.fromEntries(view().waterRows)).toMatchObject({
      "供给 / 需求": "0 / 610", "已分配": 0, "分量缺水": "是", "孤岛缺水": "是",
      "已供水": "否", "缺水负荷": "是",
    });
    expect(Object.fromEntries(view().rows)["已供电"]).toBe("是");
  });

  it("多格建筑的非锚点格沿用同一建筑 ID 和供水状态，保留所选格坐标", async () => {
    const bridge = new MockSimBridge();
    const publish = vi.fn<(view: InspectionView | null) => void>();
    const inspector = createTileInspector(bridge, () => 1, publish);
    for (const index of [65, 66, 129, 130]) {
      bridge.controller.setTileInspection({ ...occupied, index });
      await inspector.select(index);
      const view = publish.mock.lastCall![0]!;
      expect(view.index).toBe(index);
      expect(Object.fromEntries(view.rows)).toMatchObject({ "建筑 ID": 42, "已供电": "是" });
      expect(Object.fromEntries(view.waterRows)).toMatchObject({
        "分量 ID": 3, "建筑 ID": 42, "已供水": "是", "缺水负荷": "否",
      });
      expect(renderPanel(view)).toContain(`地块检查 · (${index % 64}, ${Math.floor(index / 64)})`);
    }
  });

  it("拆空立即清除两组明细，旧供水查询不能回填", async () => {
    let finish!: (tile: TileInspection) => void;
    const inspectTile = vi.fn()
      .mockResolvedValueOnce(occupied)
      .mockImplementationOnce(() => new Promise<TileInspection>((resolve) => { finish = resolve; }));
    const publish = vi.fn();
    const inspector = createTileInspector({ inspectTile }, () => 1, publish);
    const { tiles } = await new MockSimBridge().getFullSnapshot();
    await inspector.select(65);
    expect(publish.mock.lastCall![0].waterRows).toHaveLength(9);
    const pending = inspector.refresh();
    await inspector.refresh([tiles[65]!]);
    expect(inspectTile).toHaveBeenCalledTimes(2);
    expect(publish.mock.lastCall![0]).toEqual({
      index: 65, message: "此地块暂无电力信息或供水信息", rows: [], waterRows: [],
    });
    publish.mockClear();
    finish(occupied);
    await pending;
    expect(publish).not.toHaveBeenCalled();
  });

  it("切换选择、同格重查、关闭、当前纪元变化或响应纪元错误均阻止旧结果发布", async () => {
    let epoch = 1;
    const requests: ((value: TileInspection) => void)[] = [];
    const inspectTile = vi.fn(() => new Promise<TileInspection>((resolve) => requests.push(resolve)));
    const publish = vi.fn();
    const inspector = createTileInspector({ inspectTile }, () => epoch, publish);
    const first = inspector.select(65);
    const second = inspector.select(64);
    const latest = inspector.refresh();
    requests[2]!(road);
    await latest;
    expect(publish.mock.lastCall![0].waterRows).toHaveLength(5);
    publish.mockClear();
    requests[0]!(occupied);
    requests[1]!({ ...road, water: null });
    await first;
    await second;
    const wrongEpoch = inspector.refresh();
    requests[3]!({ ...road, city_epoch: 2 });
    await wrongEpoch;
    const beforeLoad = inspector.refresh();
    epoch = 2;
    requests[4]!(road);
    await beforeLoad;
    expect(publish).not.toHaveBeenCalled();
    const beforeClose = inspector.refresh();
    inspector.clear();
    requests[5]!({ ...road, city_epoch: 2 });
    await beforeClose;
    await inspector.refresh();
    expect(publish.mock.calls).toEqual([[null]]);
    expect(inspectTile).toHaveBeenCalledTimes(6);
  });

  it("换城后重选相同下标，旧城的失败与新城错误下标响应都不能覆盖当前供水明细", async () => {
    let epoch = 1;
    let rejectOld!: (reason: Error) => void;
    const inspectTile = vi.fn()
      .mockImplementationOnce(() => new Promise<TileInspection>((_, reject) => { rejectOld = reject; }))
      .mockResolvedValueOnce({ ...occupied, city_epoch: 2 })
      .mockResolvedValueOnce({ ...road, city_epoch: 2 });
    const publish = vi.fn();
    const inspector = createTileInspector({ inspectTile }, () => epoch, publish);
    const old = inspector.select(65);
    inspector.clear();
    epoch = 2;
    await inspector.select(65);
    expect(publish.mock.lastCall![0].waterRows).toHaveLength(9);
    publish.mockClear();
    rejectOld(new Error("旧城请求超时"));
    await old;
    await inspector.refresh();
    expect(publish).not.toHaveBeenCalled();
  });
});
