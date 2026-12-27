import { afterEach, describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  OVERLAY_HEADER_BYTES,
  POWER_OVERLAY_SOURCE,
  TILE_COUNT,
  parsePowerOverlay,
  type OverlayLayer,
  type TileInspection,
} from "@gecheng/shared-protocol";
import { createSimBridge } from "../../apps/desktop/src/bridge/create-bridge";
import { HttpSimBridge } from "../../apps/desktop/src/bridge/http-bridge";
import { TauriSimBridge } from "../../apps/desktop/src/bridge/tauri-bridge";

const tile: TileInspection = { city_epoch: 7, state_seq: 12, index: 4095, power: null, water: null };

function packet() {
  const bytes = new Uint8Array(4108);
  const header = new DataView(bytes.buffer);
  header.setUint32(0, 0xf1020304, true);
  header.setBigUint64(4, 0x1020304050607n, true);
  bytes[12] = 64;
  bytes[13] = 192;
  bytes[4107] = 255;
  return bytes;
}

afterEach(() => vi.unstubAllGlobals());

describe("电力图层二进制协议", () => {
  it("读取小端 u32 和完整安全 u64，保留行主序及非零视图偏移", () => {
    const bytes = packet();
    const padded = new Uint8Array(4115);
    padded.set(bytes, 7);
    for (const raw of [bytes.buffer, bytes, [...bytes], padded.subarray(7)]) {
      const result = parsePowerOverlay(raw);
      expect(result.city_epoch).toBe(0xf1020304);
      expect(result.state_seq).toBe(0x1020304050607);
      expect(result.cells).toBeInstanceOf(Uint8Array);
      expect(result.cells).toHaveLength(TILE_COUNT);
      expect([...result.cells.slice(0, 3)]).toEqual([64, 192, 0]);
      expect(result.cells[4095]).toBe(POWER_OVERLAY_SOURCE);
    }
  });

  it("拒绝多余字节、截断和超出 JS 安全范围的序号", () => {
    for (const length of [0, OVERLAY_HEADER_BYTES, 4096, 4107, 4109]) {
      expect(() => parsePowerOverlay(new Uint8Array(length))).toThrow(/4108/);
    }
    const bytes = packet();
    new DataView(bytes.buffer).setBigUint64(4, 2n ** 53n, true);
    expect(() => parsePowerOverlay(bytes)).toThrow(/state_seq/);
  });
});

describe("三种桥接的只读查询", () => {
  it.each([TauriSimBridge, HttpSimBridge, MockSimBridge])("%s 在发请求前拒绝非法参数", async (Bridge) => {
    const invoke = vi.fn();
    const fetch = vi.fn();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    vi.stubGlobal("fetch", fetch);
    const bridge = new Bridge();
    for (const index of [-1, 4096, 3.5, NaN, Infinity, "0" as unknown as number]) {
      await expect(bridge.inspectTile(index)).rejects.toThrow(/0\.\.4095/);
    }
    await expect(bridge.getOverlay("heat" as OverlayLayer)).rejects.toThrow(/power.*water/);
    expect(invoke).not.toHaveBeenCalled();
    expect(fetch).not.toHaveBeenCalled();
    if ("getStats" in bridge) expect(bridge.getStats().invokeCount).toBe(0);
  });

  it("Tauri 按命令名传参并接受三种二进制容器", async () => {
    const invoke = vi.fn().mockResolvedValueOnce(tile);
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    const bridge = new TauriSimBridge();
    expect(await bridge.inspectTile(4095)).toEqual(tile);
    expect(invoke.mock.lastCall?.slice(0, 2)).toEqual(["sim_inspect_tile", { index: 4095 }]);
    const bytes = packet();
    for (const raw of [bytes.buffer, bytes, [...bytes]]) {
      invoke.mockResolvedValueOnce(raw);
      const { cells } = await bridge.getOverlay("power");
      expect(cells[4095]).toBe(255);
      expect(invoke.mock.lastCall?.slice(0, 2)).toEqual(["sim_get_overlay", { layer: "power" }]);
    }
    invoke.mockResolvedValueOnce([0, 1]);
    await expect(bridge.getOverlay("power")).rejects.toThrow(/4108/);
  });

  it("HTTP 对检查读 JSON，对成功图层读原始字节，对失败图层读 JSON 错误", async () => {
    const fetch = vi.fn()
      .mockResolvedValueOnce(Response.json({ ...tile, index: 0 }))
      .mockResolvedValueOnce(new Response(packet(), { headers: { "Content-Type": "application/octet-stream" } }))
      .mockResolvedValueOnce(Response.json({ code: "invalid_argument", message: "查询失败" }, { status: 400 }))
      .mockResolvedValueOnce(new Response(new Uint8Array(4096)));
    vi.stubGlobal("fetch", fetch);
    const bridge = new HttpSimBridge();
    expect(await bridge.inspectTile(0)).toEqual({ ...tile, index: 0 });
    expect(fetch).toHaveBeenCalledWith("/api/sim_inspect_tile", expect.objectContaining({
      method: "POST", body: JSON.stringify({ index: 0 }),
    }));
    expect((await bridge.getOverlay("power")).cells[1]).toBe(192);
    expect(fetch).toHaveBeenLastCalledWith("/api/sim_get_overlay", expect.objectContaining({
      method: "POST", body: JSON.stringify({ layer: "power" }),
    }));
    await expect(bridge.getOverlay("power")).rejects.toThrow("查询失败");
    await expect(bridge.getOverlay("power")).rejects.toThrow("4108");
  });

  it("mock 包装透传注入值和统计，默认结果为空，重置清除预置", async () => {
    vi.stubGlobal("window", { location: { search: "?e2e=1" } });
    vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
    const { bridge, mockController, getIpcStats } = createSimBridge();
    expect(await bridge.inspectTile(0)).toEqual({ city_epoch: 1, state_seq: 0, index: 0, power: null, water: null });
    const empty = await bridge.getOverlay("power");
    expect(empty.cells).toHaveLength(4096);
    expect(empty.cells.every((value) => value === 0)).toBe(true);
    mockController!.setTileInspection(tile);
    mockController!.setPowerOverlay(parsePowerOverlay(packet()));
    expect(await bridge.inspectTile(4095)).toEqual(tile);
    expect((await bridge.inspectTile(0)).index).toBe(0);
    expect((await bridge.getOverlay("power")).cells[0]).toBe(64);
    await expect(bridge.inspectTile(-1)).rejects.toThrow();
    expect(getIpcStats()).toMatchObject({ invokeCount: 5, dispatchCount: 0, fullSnapshotCount: 0 });
    mockController!.reset({ cityEpoch: 11 });
    expect((await bridge.inspectTile(4095)).city_epoch).toBe(11);
    expect((await bridge.getOverlay("power")).cells[0]).toBe(0);
  });
});

describe("只读查询异常和统计", () => {
  it("只接受实际二进制容器，拒绝伪数组、对象包装、稀疏或非法字节", () => {
    const bytes = packet();
    for (const raw of [
      { length: bytes.length }, { data: [...bytes] }, { buffer: bytes.buffer },
      new Uint16Array(bytes.length), new Array(bytes.length),
    ]) {
      expect(() => parsePowerOverlay(raw as number[])).toThrow(TypeError);
    }
    for (const bad of [-1, 256, 0.5, NaN]) {
      const raw = [...bytes];
      raw[12] = bad;
      expect(() => parsePowerOverlay(raw)).toThrow(/字节/);
    }
    new DataView(bytes.buffer).setBigUint64(4, BigInt(Number.MAX_SAFE_INTEGER), true);
    expect(parsePowerOverlay(bytes).state_seq).toBe(Number.MAX_SAFE_INTEGER);
  });

  it("mock 调用通过参数校验即计数，异步失败也计数，非法参数不计数", async () => {
    vi.stubGlobal("window", { location: { search: "?e2e=1" } });
    vi.stubGlobal("__SIMCITY_DISPLAY_VERSION__", "test");
    const { bridge, mockController, getIpcStats } = createSimBridge();
    await expect(bridge.inspectTile(1.5)).rejects.toThrow(/index/);
    await expect(bridge.getOverlay("gas" as OverlayLayer)).rejects.toThrow(/layer/);
    expect(getIpcStats().invokeCount).toBe(0);
    const overlay = bridge.getOverlay("power");
    const immediately = getIpcStats().invokeCount;
    await overlay;
    expect(immediately).toBe(1);
    mockController!.setTileInspection({ ...tile, state_seq: Number.MAX_SAFE_INTEGER + 1 });
    await expect(bridge.inspectTile(tile.index)).rejects.toThrow(/state_seq/);
    expect(getIpcStats().invokeCount).toBe(2);
  });

  it("Tauri 与 HTTP 都抛出带内核 code 和 message 的 Error，失败计数一致", async () => {
    const error = { code: "sim_thread_unavailable", message: "模拟核心状态锁不可用" };
    const invoke = vi.fn().mockRejectedValue(error);
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    vi.stubGlobal("fetch", vi.fn(async () => Response.json(error, { status: 500 })));
    for (const bridge of [new TauriSimBridge(), new HttpSimBridge()]) {
      for (const query of [() => bridge.inspectTile(1), () => bridge.getOverlay("power")]) {
        const result = await query().catch((reason: unknown) => reason);
        expect(result).toBeInstanceOf(Error);
        expect(result).toMatchObject(error);
      }
      expect(bridge.getStats().invokeCount).toBe(2);
    }
  });

  it("mock 预置数据与调用方隔离，非法图层不能穿透类型检查", async () => {
    const mock = new MockSimBridge();
    const overlay = parsePowerOverlay(packet());
    expect(() => mock.controller.setPowerOverlay({ ...overlay, cells: [...overlay.cells] as unknown as Uint8Array })).toThrow();
    expect(() => mock.controller.setPowerOverlay({ ...overlay, state_seq: 2 ** 53 })).toThrow(/state_seq/);
    mock.controller.setPowerOverlay(overlay);
    overlay.cells[0] = 0;
    const snapshot = await mock.getOverlay("power");
    expect(snapshot.cells[0]).toBe(64);
    snapshot.cells[0] = 255;
    expect((await mock.getOverlay("power")).cells[0]).toBe(64);
    mock.controller.setTileInspection({ ...tile });
    (await mock.inspectTile(tile.index)).state_seq = 123;
    expect(await mock.inspectTile(tile.index)).toEqual(tile);
  });
});
