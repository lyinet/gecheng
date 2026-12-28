import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  type FullSnapshot,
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
  return new Response(JSON.stringify(value), { status });
}

function terrainCounts(snapshot: FullSnapshot): { water: number; mountain: number } {
  return snapshot.tiles.reduce(
    (counts, tile) => {
      if (tile.terrain === "water") counts.water += 1;
      if (tile.terrain === "mountain") counts.mountain += 1;
      return counts;
    },
    { water: 0, mountain: 0 },
  );
}

describe("0.0.8.0 lobby SimBridge", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    tauriInvoke.mockReset();
  });

  it("MockSimBridge lists maps and creates deterministic cities", async () => {
    const bridge = new MockSimBridge({ cityId: "lobby" });
    expect(await bridge.listMapPresets()).toEqual([
      { id: "plain", name: "平地" },
      { id: "coastal_plain", name: "滨海平原" },
      { id: "river_valley", name: "河谷盆地" },
    ]);
    const frames: FullSnapshot[] = [];
    await bridge.subscribeState((frame) => {
      frames.push({
        city_id: "",
        city_name: "",
        map_id: "",
        city_epoch: frame.city_epoch,
        state_seq: frame.state_seq,
        overlay_rev: frame.overlay_rev,
        display_version: "",
        map_width: 64,
        map_height: 64,
        hud: frame.hud,
        tiles: frame.dirty_tiles,
      });
    });
    const initial = await bridge.getFullSnapshot();
    const coast = await bridge.newCity({ city_name: "  滨海城  ", map_id: "coastal_plain" });
    expect(coast.snapshot).toMatchObject({
      city_name: "滨海城",
      map_id: "coastal_plain",
      state_seq: 0,
      hud: { speed: "paused", treasury_cents: 5_000_000, year: 1, month: 1, day: 1 },
    });
    expect(coast.snapshot.city_epoch).toBeGreaterThan(initial.city_epoch);
    expect(terrainCounts(coast.snapshot)).toEqual({ water: 716, mountain: 164 });
    expect(frames.at(-1)?.tiles).toHaveLength(4096);
    expect(await bridge.hasUnsavedProgress()).toBe(false);

    const valley = await bridge.newCity({ city_name: "河谷城", map_id: "river_valley" });
    expect(valley.snapshot.city_name).toBe("河谷城");
    expect(valley.snapshot.map_id).toBe("river_valley");
    expect(terrainCounts(valley.snapshot)).toEqual({ water: 192, mountain: 360 });
    expect(valley.snapshot.state_seq).toBe(0);
    expect(valley.snapshot.hud.speed).toBe("paused");
  });

  it("MockSimBridge rejects invalid new cities atomically and restores preset saves", async () => {
    const bridge = new MockSimBridge();
    const created = await bridge.newCity({ city_name: "滨河新城", map_id: "river_valley" });
    await bridge.saveGame();
    const before = await bridge.getFullSnapshot();
    for (const request of [
      { city_name: "城".repeat(17), map_id: "plain" },
      { city_name: "state_seq", map_id: "plain" },
      { city_name: "合法城", map_id: "unknown" },
    ]) {
      await expect(bridge.newCity(request)).rejects.toMatchObject({ code: "invalid_argument" });
      expect(await bridge.getFullSnapshot()).toEqual(before);
    }
    expect(created.snapshot.city_name).toBe("滨河新城");
    await bridge.newCity({ city_name: "别的城", map_id: "plain" });
    const loaded = await bridge.loadGame();
    expect(loaded.snapshot.city_name).toBe("滨河新城");
    expect(loaded.snapshot.map_id).toBe("river_valley");
    expect(loaded.snapshot.tiles).toEqual(created.snapshot.tiles);
    await expect(bridge.newCity({ city_name: "", map_id: "plain" })).resolves.toMatchObject({
      snapshot: { city_name: "格城" },
    });
    await expect(bridge.newCity({ city_name: "城".repeat(16), map_id: "plain" })).resolves.toBeTruthy();
  });

  it("HTTP and Tauri bridges use the new map and city endpoints", async () => {
    const mock = new MockSimBridge();
    const presets = await mock.listMapPresets();
    const response = await mock.newCity({ city_name: "滨海城", map_id: "coastal_plain" });
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(jsonResponse(presets))
      .mockResolvedValueOnce(jsonResponse(response));
    vi.stubGlobal("fetch", fetchMock);
    const http = new HttpSimBridge();
    expect(await http.listMapPresets()).toEqual(presets);
    expect(await http.newCity({ city_name: "滨海城", map_id: "coastal_plain" })).toEqual(response);
    expect(fetchMock.mock.calls.map(([path]) => path)).toEqual([
      "/api/sim_list_map_presets",
      "/api/sim_new_city",
    ]);
    expect(JSON.parse(String(fetchMock.mock.calls[1]?.[1]?.body))).toEqual({
      city_name: "滨海城",
      map_id: "coastal_plain",
    });

    tauriInvoke
      .mockResolvedValueOnce(presets)
      .mockResolvedValueOnce(response);
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke: tauriInvoke } });
    const tauri = new TauriSimBridge();
    expect(await tauri.listMapPresets()).toEqual(presets);
    expect(await tauri.newCity({ city_name: "滨海城", map_id: "coastal_plain" })).toEqual(response);
    expect(tauriInvoke.mock.calls.map(([command, args]) => [command, args])).toEqual([
      ["sim_list_map_presets", {}],
      ["sim_new_city", { request: { city_name: "滨海城", map_id: "coastal_plain" } }],
    ]);
  });
});
