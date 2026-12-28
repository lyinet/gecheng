import { createRequire } from "node:module";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ENVIRONMENT_COLORS } from "@gecheng/renderer";
import { MockSimBridge, TILE_FLAG_ABANDONED, type TileSnapshot } from "@gecheng/shared-protocol";
import { App, evaluateLocalHover } from "../../apps/desktop/src/App";
import {
  FACILITIES, isFacilityTool, previewBulldoze, previewFacility, utilityCommand, utilityFeedback,
} from "../../apps/desktop/src/build-tools";
import { HappinessHud, OverlayControls } from "../../apps/desktop/src/environment-panels";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

afterEach(() => vi.unstubAllGlobals());

describe("检查模式悬停提示", () => {
  it.each([
    [2, 0, "住宅 2 级"],
    [3, 0, "住宅 3 级"],
    [3, TILE_FLAG_ABANDONED, "住宅 3 级 · 已荒废"],
  ] as const)("原型号仍为 res_lv1 时按等级和状态显示「%s 级，flags=%s」", (level, flags, label) => {
    const tile: TileSnapshot = {
      index: 65, terrain: "plain", occupancy: "building", def_id: "res_lv1", zone: "residential",
      level, flags, building_id: 12, is_anchor: true, road_mask: 0, rotation: 0,
    };
    const coord = { x: 1, y: 1 };
    expect(evaluateLocalHover(coord, "none", new Map([[tile.index, tile]]), null)).toEqual({
      coord, status: "inspect", summary: `(1, 1) · ${label} · 单击查看详情`,
    });
  });
});

describe("街心公园", () => {
  const park = "park_small";
  const anchor = { x: 63, y: 63 };

  it("建造栏显示游戏数据造价，公园和环境图层初始都未选中", () => {
    vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
    const html: string = renderToStaticMarkup(createElement(App));
    expect(html).toContain('data-testid="tool-park-small" data-active="false">街心公园（¥500）');
    expect(html).toContain('data-testid="toggle-pollution-overlay" data-active="false" aria-pressed="false"');
    expect(html).toContain('data-testid="toggle-land-value-overlay" data-active="false" aria-pressed="false"');
    expect(html).not.toContain('data-testid="overlay-legend"');
    expect(html).toContain('data-testid="hud-happiness">–');
  });

  it("1×1 可放在地图边缘，预览反映旋转、占用、资金不足和拆除返还", async () => {
    const { tiles } = await new MockSimBridge().getFullSnapshot();
    const map = new Map<number, TileSnapshot>([[4095, tiles[4095]!]]);
    expect(isFacilityTool(park)).toBe(true);
    const balance = FACILITIES[park].cost_cents;
    expect(balance).toBe(50_000);
    const valid = previewFacility(park, anchor, 3, map, balance);
    expect(valid.items).toEqual([{ coord: anchor, status: "valid" }]);
    expect(valid.text).toContain("街心公园 1×1 · 朝向 270°（R 旋转） · ¥500");
    map.set(4095, { ...tiles[4095]!, occupancy: "building", def_id: park, building_id: 1 });
    const invalid = previewFacility(park, anchor, 0, map, 40_000);
    expect(invalid).toMatchObject({ invalid: true, insufficient: true, items: [{ coord: anchor, status: "invalid" }] });
    expect(invalid.text).toContain("地块已占用");
    expect(invalid.text).toContain("还差 ¥100");
    expect(previewBulldoze(anchor, anchor, map).refundCents).toBe(15_000);
  });

  it("同格单击发 PlaceBuilding，拖动取消，成功反馈采用回执金额", () => {
    expect(utilityCommand(park, anchor, anchor, "horizontal_first", 3)).toEqual({
      type: "PlaceBuilding", def_id: park, anchor, rotation: 3,
    });
    expect(utilityCommand(park, anchor, anchor, "horizontal_first", 0, true)).toBeNull();
    expect(utilityCommand(park, anchor, null, "horizontal_first", 0)).toBeNull();
    expect(utilityFeedback(park, {
      city_epoch: 1, state_seq: 1, command_id: 1, ok: true, error: null,
      accepted_tiles: [4095], rejected_tiles: [], total_cost_cents: 48_000,
    })).toEqual({ tone: "success", text: "已建造街心公园（花费 ¥480）" });
  });
});

describe("环境图例和满意度顶栏", () => {
  it.each(["pollution", "land_value"] as const)("%s 打开时图例文字、色标与地图一致", (active) => {
    const html: string = renderToStaticMarkup(createElement(OverlayControls, { active, onSelect: vi.fn() }));
    expect(html.match(/aria-pressed="true"/g)).toHaveLength(1);
    expect(html).toContain(`data-testid="overlay-legend" data-layer="${active}"`);
    expect(html).toContain(ENVIRONMENT_COLORS[active].join(", "));
    expect(html).toContain(active === "pollution" ? "污染轻 0" : "地价低 0");
    expect(html).toContain(">50<");
    expect(html).toContain(active === "pollution" ? "100 污染重" : "100 地价高");
  });

  it.each([[null, "暂无居民"], [0, "0 / 100"], [83, "83 / 100"]] as const)(
    "综合满意度 %s 不混淆无居民与零分", async (happiness_avg, expected) => {
      const { hud } = await new MockSimBridge().getFullSnapshot();
      const html = renderToStaticMarkup(createElement(HappinessHud, { hud: { ...hud, happiness_avg } }));
      expect(html).toContain("综合满意度");
      expect(html).toContain(`data-testid="hud-happiness">${expected}<`);
    },
  );
});
