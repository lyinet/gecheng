import { afterEach, describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  OVERLAY_HEADER_BYTES,
  TILE_COUNT,
  WATER_OVERLAY_NONE,
  WATER_OVERLAY_SOURCE,
  WATER_OVERLAY_UNWATERED,
  WATER_OVERLAY_WATERED,
  parseOverlay,
  parsePowerOverlay,
  type OverlayLayer,
  type TileInspection,
} from "@gecheng/shared-protocol";
import { createSimBridge } from "../../apps/desktop/src/bridge/create-bridge";
import { HttpSimBridge } from "../../apps/desktop/src/bridge/http-bridge";
import { TauriSimBridge } from "../../apps/desktop/src/bridge/tauri-bridge";

const tile = {
  city_epoch: 0xf1234567, state_seq: 0x1020304050607, index: 65, power: null,
  water: {
    component_id: 1, supply: 600, demand: 80, allocated: 80, has_outage: false, is_island_outage: false,
    building: { building_id: 2 ** 35, anchor_index: 65, is_source: true, watered: true, is_unwatered_load: false },
  },
} satisfies TileInspection;
const unsafeTile = {
  ...tile, water: { ...tile.water, building: { ...tile.water.building, building_id: 2 ** 53 } },
};

function packet(offset = 0) {
  const bytes = new Uint8Array(new ArrayBuffer(4108 + offset * 2), offset, 4108);
  const view = new DataView(bytes.buffer, offset);
  view.setUint32(0, tile.city_epoch, true);
  view.setBigUint64(4, BigInt(tile.state_seq), true);
  bytes.set([0, 64, 192], 12);
  bytes[4107] = 255;
  return bytes;
}

function mockBundle() {
  vi.stubGlobal("window", { location: { search: "?e2e=1" } });
  vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
  return createSimBridge();
}

afterEach(() => vi.unstubAllGlobals());

describe("供水图层二进制契约", () => {
  it("两种图层共用 4108 字节解析器，按小端读头，保留视图偏移和末格", () => {
    expect(parsePowerOverlay).toBe(parseOverlay);
    const bytes = packet(7);
    const { city_epoch, state_seq, cells } = parseOverlay(bytes);
    expect(city_epoch).toBe(tile.city_epoch);
    expect(state_seq).toBe(tile.state_seq);
    expect(cells.buffer).toBe(bytes.buffer);
    expect(cells.byteOffset).toBe(7 + OVERLAY_HEADER_BYTES);
    expect(cells).toHaveLength(TILE_COUNT);
    expect([...cells.slice(0, 3), cells[4095]]).toEqual([
      WATER_OVERLAY_NONE, WATER_OVERLAY_UNWATERED, WATER_OVERLAY_WATERED, WATER_OVERLAY_SOURCE,
    ]);
  });

  it("拒绝截断、超长、无效字节和不安全的 state_seq", () => {
    for (const length of [4096, 4107, 4109]) {
      expect(() => parseOverlay(new Uint8Array(length))).toThrow(/4108/);
    }
    const bytes = packet(3);
    new DataView(bytes.buffer, bytes.byteOffset).setBigUint64(4, 2n ** 53n, true);
    expect(() => parseOverlay(bytes)).toThrow(/state_seq/);
    expect(() => parseOverlay([...bytes, 256].slice(1))).toThrow(/无效字节/);
  });

  it("非法图层在调用前抛 RangeError，四种入口均不计数或请求", async () => {
    const { bridge, getIpcStats } = mockBundle();
    const invoke = vi.fn();
    const fetch = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    vi.stubGlobal("fetch", fetch);
    for (const entry of [bridge, new MockSimBridge(), new TauriSimBridge(), new HttpSimBridge()]) {
      const rejected = entry.getOverlay("Water" as OverlayLayer);
      await expect(rejected).rejects.toThrow(RangeError);
      await expect(rejected).rejects.toThrow('图层 layer 只支持 "power" 或 "water"');
    }
    expect(invoke).not.toHaveBeenCalled();
    expect(fetch).not.toHaveBeenCalled();
    expect(getIpcStats()).toMatchObject({ invokeCount: 0, powerOverlayCount: 0, waterOverlayCount: 0 });
  });
});

describe("三种桥接与 mock 包装", () => {
  it("水电在四个入口读同一偏移视图，长度和序号错误的类型、消息相同", async () => {
    const wrapped = mockBundle();
    const mock = new MockSimBridge();
    const entries = [new TauriSimBridge(), new HttpSimBridge(), mock, wrapped.bridge];
    const invoke = vi.fn();
    const fetch = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    vi.stubGlobal("fetch", fetch);
    function inject(bytes: Uint8Array<ArrayBuffer>) {
      invoke.mockResolvedValue(bytes);
      fetch.mockImplementation(async () => new Response(bytes));
      for (const controller of [mock.controller, wrapped.mockController!]) {
        controller.setWaterOverlay(bytes);
        controller.setPowerOverlay(bytes);
      }
    }
    const bytes = packet(9);
    inject(bytes);
    for (const entry of entries) {
      for (const layer of ["water", "power"] as const) {
        const overlay = await entry.getOverlay(layer);
        expect([overlay.city_epoch, overlay.state_seq]).toEqual([tile.city_epoch, tile.state_seq]);
        expect(overlay.cells).toHaveLength(4096);
        expect([overlay.cells[1], overlay.cells[4095]]).toEqual([64, 255]);
        // HTTP Response.arrayBuffer() 将响应体拷贝到从 0 开始的缓冲区。
        expect(overlay.cells.byteOffset).toBe((entry instanceof HttpSimBridge ? 0 : 9) + 12);
      }
    }
    new DataView(bytes.buffer, bytes.byteOffset).setBigUint64(4, 2n ** 53n, true);
    for (const [raw, message] of [
      [bytes.subarray(1), "图层长度应为 4108 字节，收到 4107 字节"],
      [bytes, "字段 OverlaySnapshot.state_seq 的值 9007199254740992 超出安全整数范围"],
    ] as const) {
      inject(raw);
      for (const entry of entries) {
        for (const layer of ["water", "power"] as const) {
          const result = entry.getOverlay(layer);
          await expect(result).rejects.toThrow(RangeError);
          await expect(result).rejects.toHaveProperty("message", message);
        }
      }
    }
  });

  it("四个入口对水电建筑 ID 越界均抛 RangeError", async () => {
    const wrapped = mockBundle();
    const mock = new MockSimBridge();
    const invoke = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    const unsafePower: TileInspection = {
      ...tile, water: null,
      power: {
        ...tile.water,
        building: { building_id: 2 ** 53, anchor_index: 65, is_source: true, powered: true, is_unpowered_load: false },
      },
    };
    for (const value of [unsafeTile, unsafePower]) {
      invoke.mockResolvedValue(value);
      fetch.mockImplementation(async () => Response.json(value));
      mock.controller.setTileInspection(value);
      wrapped.mockController!.setTileInspection(value);
      for (const entry of [new TauriSimBridge(), new HttpSimBridge(), mock, wrapped.bridge]) {
        const result = entry.inspectTile(65);
        await expect(result).rejects.toThrow(RangeError);
        await expect(result).rejects.toThrow(value.water
          ? "BuildingWaterInspection.building_id" : "BuildingPowerInspection.building_id");
      }
    }
  });

  it("Tauri 传 water，支持三种二进制容器，原样返回供水明细并校验建筑 ID", async () => {
    const invoke = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    const bridge = new TauriSimBridge();
    for (const raw of [packet().buffer, packet(5), [...packet()]]) {
      invoke.mockResolvedValueOnce(raw);
      const overlay = await bridge.getOverlay("water");
      expect(overlay.state_seq).toBe(tile.state_seq);
      expect(overlay.cells[4095]).toBe(255);
      expect(invoke.mock.lastCall?.slice(0, 2)).toEqual(["sim_get_overlay", { layer: "water" }]);
    }
    invoke.mockResolvedValueOnce(tile).mockResolvedValueOnce(unsafeTile).mockResolvedValueOnce([0]);
    expect(await bridge.inspectTile(65)).toEqual(tile);
    expect(invoke.mock.lastCall?.slice(0, 2)).toEqual(["sim_inspect_tile", { index: 65 }]);
    await expect(bridge.inspectTile(65)).rejects.toThrow(/BuildingWaterInspection.building_id/);
    await expect(bridge.getOverlay("water")).rejects.toThrow(/4108/);
  });

  it("HTTP 发送 water 并读取二进制，检查读 JSON，保留内核错误并拒绝非法数据", async () => {
    const error = { code: "internal_error", message: "供水查询失败" };
    const fetch = vi.fn()
      .mockResolvedValueOnce(new Response(packet()))
      .mockResolvedValueOnce(Response.json(tile))
      .mockResolvedValueOnce(Response.json(unsafeTile))
      .mockResolvedValueOnce(new Response(new Uint8Array(4096)))
      .mockResolvedValueOnce(Response.json(error, { status: 500 }));
    vi.stubGlobal("fetch", fetch);
    const bridge = new HttpSimBridge();
    const overlay = await bridge.getOverlay("water");
    expect(overlay.city_epoch).toBe(tile.city_epoch);
    expect(overlay.cells[2]).toBe(192);
    expect(fetch).toHaveBeenCalledWith("/api/sim_get_overlay", expect.objectContaining({
      method: "POST", body: JSON.stringify({ layer: "water" }),
      headers: expect.objectContaining({ Accept: "application/octet-stream" }),
    }));
    expect(await bridge.inspectTile(65)).toEqual(tile);
    expect(fetch).toHaveBeenLastCalledWith("/api/sim_inspect_tile", expect.objectContaining({
      body: JSON.stringify({ index: 65 }),
    }));
    await expect(bridge.inspectTile(65)).rejects.toThrow(/BuildingWaterInspection.building_id/);
    await expect(bridge.getOverlay("water")).rejects.toThrow(/4108/);
    await expect(bridge.getOverlay("water")).rejects.toMatchObject(error);
  });

  it("mock 分开存储水电图层，隔离预置与读回的引用，重置清空两层和检查结果", async () => {
    const mock = new MockSimBridge();
    const overlay = parseOverlay(packet());
    mock.controller.setWaterOverlay(overlay);
    mock.controller.setTileInspection(tile);
    overlay.cells[1] = 192;
    mock.controller.setPowerOverlay(overlay);
    const water = await mock.getOverlay("water");
    expect(water.cells[1]).toBe(64);
    water.cells[1] = 0;
    expect((await mock.getOverlay("water")).cells[1]).toBe(64);
    expect((await mock.getOverlay("power")).cells[1]).toBe(192);
    expect(await mock.inspectTile(65)).toEqual(tile);
    mock.controller.reset({ cityEpoch: 11 });
    for (const layer of ["water", "power"] as const) {
      const empty = await mock.getOverlay(layer);
      expect(empty.city_epoch).toBe(11);
      expect(empty.cells).toHaveLength(4096);
      expect(empty.cells.every((cell) => cell === 0)).toBe(true);
    }
    expect((await mock.inspectTile(65)).water).toBeNull();
    expect(() => mock.controller.setWaterOverlay({ ...overlay, state_seq: 2 ** 53 })).toThrow(/state_seq/);
    expect(() => mock.controller.setWaterOverlay({ ...overlay, state_seq: -1 })).toThrow(/state_seq/);
    expect(() => mock.controller.setWaterOverlay({ ...overlay, city_epoch: 2 ** 32 })).toThrow(/city_epoch/);
    expect(() => mock.controller.setWaterOverlay({ ...overlay, cells: new Uint8Array(1) })).toThrow(/4096/);
  });

  it("mock 包装透传供水查询，水电分开计数，拒绝不安全的建筑 ID", async () => {
    const { bridge, mockController, getIpcStats } = mockBundle();
    mockController!.setWaterOverlay(parseOverlay(packet()));
    mockController!.setTileInspection(tile);
    expect((await bridge.getOverlay("water")).cells[1]).toBe(64);
    expect(await bridge.inspectTile(65)).toEqual(tile);
    expect(getIpcStats()).toMatchObject({ invokeCount: 2, powerOverlayCount: 0, waterOverlayCount: 1 });
    mockController!.setTileInspection(unsafeTile);
    await expect(bridge.inspectTile(65)).rejects.toThrow(/BuildingWaterInspection.building_id/);
    mockController!.setWaterOverlay(null);
    expect((await bridge.getOverlay("water")).cells[1]).toBe(0);
    await bridge.getOverlay("power");
    expect(getIpcStats()).toMatchObject({ invokeCount: 5, powerOverlayCount: 1, waterOverlayCount: 2 });
  });
});
