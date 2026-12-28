import { afterEach, describe, expect, expectTypeOf, it, vi } from "vitest";
import {
  ENGINE_RULES_VERSION, MockSimBridge, SAVE_SCHEMA_VERSION, TILE_FLAG_ABANDONED,
  type BuildingInspection, type HudSnapshot, type OverlayLayer, type SatisfactionBreakdown,
  type SimBridge, type StateFrame,
} from "@gecheng/shared-protocol";
import { createSimBridge } from "../../apps/desktop/src/bridge/create-bridge";
import { HttpSimBridge } from "../../apps/desktop/src/bridge/http-bridge";
import { TauriSimBridge } from "../../apps/desktop/src/bridge/tauri-bridge";

const home: BuildingInspection = {
  city_epoch: 7, state_seq: 2 ** 36, index: 2, building_id: 3, anchor_index: 2,
  def_id: "res_lv1", level: 1, abandoned: false,
  residents: 10, resident_capacity: 10, jobs: 0, job_capacity: 0,
  powered: true, watered: true, land_value: 21, pollution: 59,
  good_days: 0, bad_days: 0, recover_days: 0,
  satisfaction: { tax: 0, utilities: 10, pollution: -14, employment: -20, park: 16, policy: 0, total: 52 },
};

function packet(cell: number) {
  const bytes = new Uint8Array(4108);
  const header = new DataView(bytes.buffer);
  header.setUint32(0, home.city_epoch, true);
  header.setBigUint64(4, BigInt(home.state_seq), true);
  bytes[12 + home.index] = cell;
  return bytes;
}

function mockBundle() {
  vi.stubGlobal("window", { location: { search: "?e2e=1" } });
  vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
  return createSimBridge();
}

afterEach(() => vi.unstubAllGlobals());

describe("0.0.5.0 环境与建筑检查器", () => {
  it("导出版本、荒废位和可空字段与 Rust 一致", () => {
    expect([ENGINE_RULES_VERSION, SAVE_SCHEMA_VERSION, TILE_FLAG_ABANDONED]).toEqual([5, 2, 16]);
    expectTypeOf<OverlayLayer>().toEqualTypeOf<"power" | "water" | "pollution" | "land_value">();
    expectTypeOf<HudSnapshot["happiness_avg"]>().toEqualTypeOf<number | null>();
    expectTypeOf<SimBridge["inspectBuilding"]>().returns.toEqualTypeOf<Promise<BuildingInspection | null>>();
    expectTypeOf<BuildingInspection["powered"]>().toEqualTypeOf<boolean | null>();
    expectTypeOf<BuildingInspection["watered"]>().toEqualTypeOf<boolean | null>();
    expectTypeOf<BuildingInspection["satisfaction"]>().toEqualTypeOf<SatisfactionBreakdown | null>();
    expectTypeOf<SatisfactionBreakdown>().toEqualTypeOf<{
      tax: number; utilities: number; pollution: number; employment: number;
      park: number; policy: number; total: number;
    }>();
  });

  it.each([HttpSimBridge, TauriSimBridge])("%s 透传查询、环境字节及 HUD 的 null 和数值", async (Bridge) => {
    const invoke = vi.fn();
    const fetch = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    vi.stubGlobal("fetch", fetch);
    const bridge = new Bridge();
    function reply(value: unknown) {
      invoke.mockResolvedValue(value);
      fetch.mockImplementation(async () =>
        value instanceof Uint8Array ? new Response(value.slice()) : Response.json(value));
    }
    function checkRequest(name: string, args: object, accept = "application/json") {
      if (bridge instanceof HttpSimBridge) {
        expect(fetch).toHaveBeenLastCalledWith("/api/" + name, expect.objectContaining({
          method: "POST", body: JSON.stringify(args), headers: expect.objectContaining({ Accept: accept }),
        }));
      } else {
        expect(invoke.mock.lastCall?.slice(0, 2)).toEqual([name, args]);
      }
    }
    reply(home);
    expect(await bridge.inspectBuilding(2)).toEqual(home);
    checkRequest("sim_inspect_building", { index: 2 });
    reply(null);
    expect(await bridge.inspectBuilding(4095)).toBeNull();
    for (const [layer, cell] of [["pollution", 150], ["land_value", 53]] as const) {
      reply(packet(cell));
      const overlay = await bridge.getOverlay(layer);
      checkRequest("sim_get_overlay", { layer }, "application/octet-stream");
      expect([overlay.city_epoch, overlay.state_seq]).toEqual([home.city_epoch, home.state_seq]);
      expect(overlay.cells).toHaveLength(4096);
      expect(overlay.cells[2]).toBe(cell);
    }
    const snapshot = await new MockSimBridge().getFullSnapshot();
    for (const happiness_avg of [null, 0, 52]) {
      reply({ ...snapshot, hud: { ...snapshot.hud, happiness_avg } });
      expect((await bridge.getFullSnapshot()).hud.happiness_avg).toBe(happiness_avg);
    }
    const error = { code: "invalid_argument", message: "地块下标越界" };
    invoke.mockRejectedValue(error);
    fetch.mockResolvedValue(Response.json(error, { status: 400 }));
    await expect(bridge.inspectBuilding(2)).rejects.toMatchObject(error);
  });

  it("四种入口拒绝非法下标及超出安全范围的序号或建筑 ID", async () => {
    const wrapped = mockBundle();
    const mock = new MockSimBridge();
    const invoke = vi.fn();
    const fetch = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    vi.stubGlobal("fetch", fetch);
    const entries = [new HttpSimBridge(), new TauriSimBridge(), mock, wrapped.bridge];
    for (const bridge of entries) {
      for (const index of [-1, 4096, 0.5, NaN]) {
        await expect(bridge.inspectBuilding(index)).rejects.toThrow(RangeError);
      }
    }
    expect(invoke).not.toHaveBeenCalled();
    expect(fetch).not.toHaveBeenCalled();
    expect(wrapped.getIpcStats().invokeCount).toBe(0);
    for (const field of ["state_seq", "building_id"]) {
      const invalid = { ...home, [field]: 2 ** 53 };
      mock.controller.setBuildingInspection(invalid);
      wrapped.mockController!.setBuildingInspection(invalid);
      invoke.mockResolvedValue(invalid);
      fetch.mockImplementation(async () => Response.json(invalid));
      for (const bridge of entries) {
        await expect(bridge.inspectBuilding(2)).rejects.toThrow("BuildingInspection." + field);
      }
    }
  });

  it("mock 隔离预置值、分层计数，重置清理检查器和两层数据", async () => {
    const { bridge, mockController: controller, getIpcStats } = mockBundle();
    const preset = structuredClone(home);
    controller!.setBuildingInspection(preset);
    preset.satisfaction!.park = 0;
    expect(await bridge.inspectBuilding(1)).toBeNull();
    const result = await bridge.inspectBuilding(2);
    expect(result).toEqual(home);
    result!.satisfaction!.total = 0;
    expect(await bridge.inspectBuilding(2)).toEqual(home);
    const pollution = packet(150);
    controller!.setPollutionOverlay(pollution);
    pollution.fill(0);
    controller!.setLandValueOverlay({
      city_epoch: home.city_epoch, state_seq: home.state_seq, cells: packet(53).subarray(12),
    });
    expect((await bridge.getOverlay("pollution")).cells[2]).toBe(150);
    expect((await bridge.getOverlay("land_value")).cells[2]).toBe(53);
    expect(getIpcStats()).toMatchObject({
      pollutionOverlayCount: 1, landValueOverlayCount: 1, powerOverlayCount: 0, waterOverlayCount: 0,
    });
    controller!.reset({ cityEpoch: 8 });
    expect(await bridge.inspectBuilding(2)).toBeNull();
    for (const layer of ["pollution", "land_value"] as const) {
      const overlay = await bridge.getOverlay(layer);
      expect(overlay.city_epoch).toBe(8);
      expect(overlay.cells[2]).toBe(0);
    }
  });

  it("mock 默认无居民，订阅逐帧保留满意度及荒废标记", async () => {
    const { bridge, mockController } = mockBundle();
    const { hud, tiles, city_epoch } = await bridge.getFullSnapshot();
    expect(hud.happiness_avg).toBeNull();
    const frames: StateFrame[] = [];
    const unsubscribe = await bridge.subscribeState((frame) => frames.push(frame));
    for (const happiness_avg of [52, 0, null]) {
      const abandoned = happiness_avg === null;
      mockController!.emitStateFrame({
        city_epoch, state_seq: frames.length + 1, overlay_rev: 1,
        hud: { ...hud, population: abandoned ? 0 : 10, happiness_avg },
        dirty_tiles: [{ ...tiles[2]!, occupancy: "building", building_id: 3, def_id: "res_lv1",
          level: 1, is_anchor: true, flags: abandoned ? TILE_FLAG_ABANDONED : 0 }],
      });
    }
    unsubscribe();
    expect(frames.map(f => f.hud.happiness_avg)).toEqual([52, 0, null]);
    expect(frames[2]!.dirty_tiles[0]).toMatchObject({ flags: 16, level: 1 });
  });
});
