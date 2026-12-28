import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  type FullSnapshot,
  type SaveGameResponse,
  type SaveSlotList,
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

async function fixtures(): Promise<{
  snapshot: FullSnapshot;
  saved: SaveGameResponse;
  list: SaveSlotList;
  loaded: Awaited<ReturnType<MockSimBridge["loadSlot"]>>;
}> {
  const mock = new MockSimBridge({ cityId: "slot-test" });
  const snapshot = await mock.getFullSnapshot();
  const saved = await mock.saveSlot("slot-2");
  const list = await mock.listSaveSlots();
  const loaded = await mock.loadSlot("slot-2");
  return { snapshot, saved, list, loaded };
}

describe("0.0.7.0 多槽位 SimBridge", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    tauriInvoke.mockReset();
  });

  it("MockSimBridge 保持三个手动槽位独立并支持删除与未保存状态", async () => {
    const bridge = new MockSimBridge({ cityId: "mock-slots" });
    const savedSnapshots = new Map<string, FullSnapshot>();
    for (const [slot, speed] of [
      ["slot-1", "x1"],
      ["slot-2", "x2"],
      ["slot-3", "x4"],
    ] as const) {
      await bridge.setSpeed(speed);
      await bridge.saveSlot(slot);
      savedSnapshots.set(slot, await bridge.getFullSnapshot());
    }
    expect(await bridge.hasUnsavedProgress()).toBe(false);

    const list = await bridge.listSaveSlots();
    expect(list.manual_slots.map((slot) => [slot.slot, slot.status])).toEqual([
      ["slot-1", "ready"],
      ["slot-2", "ready"],
      ["slot-3", "ready"],
    ]);
    for (const slot of ["slot-1", "slot-2", "slot-3"] as const) {
      const loaded = await bridge.loadSlot(slot);
      expect(loaded.slot).toBe(slot);
      expect(loaded.snapshot.hud.speed).toBe(savedSnapshots.get(slot)?.hud.speed);
    }

    expect(await bridge.deleteSaveSlot("slot-2")).toEqual({ slot: "slot-2", deleted: true });
    expect((await bridge.listSaveSlots()).manual_slots[1]?.status).toBe("empty");
    await bridge.setSpeed("x1");
    expect(await bridge.hasUnsavedProgress()).toBe(true);
  });

  it("MockSimBridge 损坏槽位失败时保留最近有效自动存档回退", async () => {
    const bridge = new MockSimBridge();
    const before = await bridge.getFullSnapshot();
    bridge.controller.setAutosave("auto-000001", { savedAtUnixMs: 1_800_000_000_000 });
    bridge.controller.setAutosave("auto-000002", { savedAtUnixMs: 1_800_000_001_000 });
    bridge.controller.setCorruptedSaveSlot("slot-1", "坏档");

    await expect(bridge.loadSlot("slot-1")).rejects.toMatchObject({
      code: "save_corrupted",
      message: "坏档",
      fallback: { slot: "auto-000002" },
    });
    expect(await bridge.getFullSnapshot()).toEqual(before);
  });

  it("HttpSimBridge 调用多槽位端点并透传回退载荷", async () => {
    const values = await fixtures();
    const fetchMock = vi.fn().mockImplementation((path: string) => {
      if (path === "/api/sim_list_save_slots") return jsonResponse(values.list);
      if (path === "/api/sim_save_slot") return jsonResponse(values.saved);
      if (path === "/api/sim_load_slot") return jsonResponse(values.loaded);
      if (path === "/api/sim_delete_save_slot") {
        return jsonResponse({ slot: "slot-2", deleted: true });
      }
      if (path === "/api/sim_has_unsaved_progress") return jsonResponse(false);
      return jsonResponse({ code: "internal_error", message: "unexpected" }, 500);
    });
    vi.stubGlobal("fetch", fetchMock);
    const bridge = new HttpSimBridge();

    await bridge.saveSlot("slot-2");
    await bridge.listSaveSlots();
    await bridge.loadSlot("slot-2");
    await bridge.deleteSaveSlot("slot-2");
    expect(await bridge.hasUnsavedProgress()).toBe(false);

    expect(fetchMock.mock.calls.map(([path]) => path)).toEqual([
      "/api/sim_save_slot",
      "/api/sim_list_save_slots",
      "/api/sim_load_slot",
      "/api/sim_delete_save_slot",
      "/api/sim_has_unsaved_progress",
    ]);
    for (const call of fetchMock.mock.calls.slice(0, 1).concat(fetchMock.mock.calls.slice(2, 4))) {
      expect(JSON.parse(String(call[1]?.body))).toHaveProperty("slot", "slot-2");
    }

    fetchMock.mockResolvedValueOnce(
      jsonResponse(
        {
          code: "save_corrupted",
          message: "坏档",
          fallback: { slot: "auto-000002", saved_at_unix_ms: 1_800_000_001_000, tick: 4, month: 2 },
        },
        422,
      ),
    );
    await expect(bridge.loadSlot("slot-1")).rejects.toMatchObject({
      code: "save_corrupted",
      message: "坏档",
      fallback: { slot: "auto-000002" },
    });
  });

  it("TauriSimBridge 使用新命令参数并保留错误回退", async () => {
    const values = await fixtures();
    tauriInvoke.mockImplementation(async (command: string, args: unknown) => {
      if (command === "sim_save_slot") return values.saved;
      if (command === "sim_list_save_slots") return values.list;
      if (command === "sim_load_slot") return values.loaded;
      if (command === "sim_delete_save_slot") return { slot: "slot-2", deleted: true };
      if (command === "sim_has_unsaved_progress") return false;
      throw new Error(`unexpected ${command} ${JSON.stringify(args)}`);
    });
    vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke: tauriInvoke } });
    const bridge = new TauriSimBridge();
    await bridge.saveSlot("slot-2");
    await bridge.listSaveSlots();
    await bridge.loadSlot("slot-2");
    await bridge.deleteSaveSlot("slot-2");
    expect(await bridge.hasUnsavedProgress()).toBe(false);
    expect(tauriInvoke.mock.calls.map(([command, args]) => [command, args])).toEqual([
      ["sim_save_slot", { slot: "slot-2" }],
      ["sim_list_save_slots", {}],
      ["sim_load_slot", { slot: "slot-2" }],
      ["sim_delete_save_slot", { slot: "slot-2" }],
      ["sim_has_unsaved_progress", {}],
    ]);

    tauriInvoke.mockRejectedValueOnce({
      code: "save_corrupted",
      message: "坏档",
      fallback: { slot: "auto-000001", saved_at_unix_ms: 1_800_000_000_000, tick: 1, month: 1 },
    });
    await expect(bridge.loadSlot("slot-1")).rejects.toMatchObject({
      code: "save_corrupted",
      message: "坏档",
      fallback: { slot: "auto-000001" },
    });
  });
});
