import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  type FullSnapshot,
  type LoadGameResponse,
  type SaveGameResponse,
  type SaveSlotInfo,
} from "@gecheng/shared-protocol";
import { HttpSimBridge } from "../../apps/desktop/src/bridge/http-bridge";

const tauriInvoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({
  invoke: tauriInvoke,
  Channel: class {
    onmessage: ((value: unknown) => void) | null = null;
  },
}));

import { TauriSimBridge } from "../../apps/desktop/src/bridge/tauri-bridge";

function jsonResponse(value: unknown, status = 200): Response {
  return new Response(JSON.stringify(value), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function snapshotResponse(snapshot: FullSnapshot): LoadGameResponse {
  return {
    slot: "slot-1",
    city_id: snapshot.city_id,
    revision: 1,
    tick: snapshot.hud.tick,
    saved_at_unix_ms: 1_800_000_000_000,
    snapshot,
  };
}

describe("0.0.6.0 存读档桥接", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    tauriInvoke.mockReset();
  });

  it("MockSimBridge 保存、修改、恢复并广播新纪元", async () => {
    const bridge = new MockSimBridge({ cityId: "save-city" });
    const frames: Array<{ city_epoch: number; state_seq: number; dirty_tiles: unknown[] }> = [];
    await bridge.subscribeState((frame) => frames.push(frame));
    expect((await bridge.getSaveSlotInfo()).status).toBe("empty");

    const initial = await bridge.getFullSnapshot();
    const changedTile = { ...initial.tiles[0], occupancy: "road" as const, def_id: "road_basic" };
    bridge.controller.emitStateFrame({
      city_epoch: initial.city_epoch,
      state_seq: 7,
      hud: { ...initial.hud, treasury_cents: 4_900_000, tax_r: 12 },
      dirty_tiles: [changedTile],
      overlay_rev: 2,
    });
    const saved = await bridge.saveGame();
    expect(saved.revision).toBe(1);
    expect((await bridge.getSaveSlotInfo()).status).toBe("ready");

    bridge.controller.emitStateFrame({
      city_epoch: initial.city_epoch,
      state_seq: 8,
      hud: { ...initial.hud, treasury_cents: 1, tax_r: 1 },
      dirty_tiles: [{ ...changedTile, occupancy: "empty", def_id: null }],
      overlay_rev: 3,
    });
    const loaded = await bridge.loadGame();
    expect(loaded.snapshot.hud.treasury_cents).toBe(saved.hud.treasury_cents);
    expect(loaded.snapshot.hud.tax_r).toBe(12);
    expect(loaded.snapshot.tiles[0]).toEqual(changedTile);
    expect(loaded.snapshot.city_epoch).toBe(initial.city_epoch + 1);
    expect(loaded.snapshot.state_seq).toBe(0);
    expect(frames.at(-1)).toMatchObject({
      city_epoch: initial.city_epoch + 1,
      state_seq: 0,
      dirty_tiles: expect.arrayContaining([changedTile]),
    });
  });

  it("MockSimBridge 的空槽、坏档和不兼容错误不污染活跃城市", async () => {
    const bridge = new MockSimBridge();
    const before = await bridge.getFullSnapshot();
    await expect(bridge.loadGame()).rejects.toMatchObject({ code: "save_not_found" });
    expect(await bridge.getFullSnapshot()).toEqual(before);

    const corrupted: SaveSlotInfo = {
      slot: "slot-1",
      status: "corrupted",
      exists: true,
      city_id: null,
      revision: null,
      tick: null,
      saved_at_unix_ms: null,
      schema_version: null,
      engine_rules_version: null,
      game_data_hash: null,
      error_code: "save_corrupted",
      message: "存档已损坏，无法读取",
    };
    bridge.controller.setSaveSlotInfo(corrupted);
    bridge.controller.setLoadError({ code: "save_corrupted", message: corrupted.message! });
    expect(await bridge.getSaveSlotInfo()).toEqual(corrupted);
    await expect(bridge.loadGame()).rejects.toMatchObject({
      code: "save_corrupted",
      message: corrupted.message,
    });
    expect(await bridge.getFullSnapshot()).toEqual(before);

    bridge.controller.setSaveSlotInfo({ ...corrupted, status: "incompatible", error_code: "save_incompatible" });
    bridge.controller.setLoadError({ code: "save_incompatible", message: "存档来自旧测试版，无法读取" });
    await expect(bridge.loadGame()).rejects.toMatchObject({ code: "save_incompatible" });
    expect(await bridge.getFullSnapshot()).toEqual(before);
  });

  it("HttpSimBridge 使用存档端点并透传结构化错误", async () => {
    const mock = new MockSimBridge();
    const snapshot = await mock.getFullSnapshot();
    const saved: SaveGameResponse = await mock.saveGame();
    const loaded = snapshotResponse(snapshot);
    const info: SaveSlotInfo = await mock.getSaveSlotInfo();
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(jsonResponse(saved))
      .mockResolvedValueOnce(jsonResponse(loaded))
      .mockResolvedValueOnce(jsonResponse(info));
    vi.stubGlobal("fetch", fetchMock);
    const bridge = new HttpSimBridge();

    expect(await bridge.saveGame()).toEqual(saved);
    expect(await bridge.loadGame()).toEqual(loaded);
    expect(await bridge.getSaveSlotInfo()).toEqual(info);
    expect(fetchMock.mock.calls.map(([path]) => path)).toEqual([
      "/api/sim_save_game",
      "/api/sim_load_game",
      "/api/sim_save_slot_info",
    ]);
    expect(fetchMock.mock.calls[0]?.[1]).toMatchObject({ method: "POST" });
    expect(fetchMock.mock.calls[1]?.[1]).toMatchObject({ method: "POST" });
    expect(fetchMock.mock.calls[2]?.[1]).toMatchObject({ headers: { Accept: "application/json" } });

    fetchMock.mockResolvedValueOnce(jsonResponse({ code: "save_corrupted", message: "坏档" }, 422));
    await expect(bridge.loadGame()).rejects.toMatchObject({ code: "save_corrupted", message: "坏档" });
  });

  it("TauriSimBridge 使用存档命令并透传错误", async () => {
    const mock = new MockSimBridge();
    const snapshot = await mock.getFullSnapshot();
    const saved = await mock.saveGame();
    const loaded = snapshotResponse(snapshot);
    const info = await mock.getSaveSlotInfo();
    tauriInvoke
      .mockResolvedValueOnce(saved)
      .mockResolvedValueOnce(loaded)
      .mockResolvedValueOnce(info);
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke: tauriInvoke } });
    const bridge = new TauriSimBridge();

    expect(await bridge.saveGame()).toEqual(saved);
    expect(await bridge.loadGame()).toEqual(loaded);
    expect(await bridge.getSaveSlotInfo()).toEqual(info);
    expect(tauriInvoke.mock.calls.map(([command]) => command)).toEqual([
      "sim_save_game",
      "sim_load_game",
      "sim_get_save_slot_info",
    ]);

    tauriInvoke.mockRejectedValueOnce({ code: "save_incompatible", message: "旧档" });
    await expect(bridge.loadGame()).rejects.toMatchObject({
      code: "save_incompatible",
      message: "旧档",
    });
  });
});
