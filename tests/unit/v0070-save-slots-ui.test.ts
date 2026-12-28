import { describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  type FullSnapshot,
  type SaveSlotInfo,
} from "@gecheng/shared-protocol";
import {
  createSaveSlotsUiController,
  formatSaveSlotStatus,
  formatSaveSlotTime,
} from "../../apps/desktop/src/save-slots-ui";
import {
  createCloseGuard,
  handleBeforeUnload,
  hasUnsavedProgress,
} from "../../apps/desktop/src/close-guard";

function makeController(
  bridge: MockSimBridge,
  onLoadSnapshot: (snapshot: FullSnapshot) => void | Promise<void> = vi.fn(),
  onSlotsChanged: () => void | Promise<void> = vi.fn(),
  onProgressChanged: (position: { cityEpoch: number; stateSeq: number }) => void | Promise<void> = vi.fn(),
) {
  return createSaveSlotsUiController({
    bridge,
    onLoadSnapshot,
    onSlotsChanged,
    onProgressChanged,
  });
}

function slotStatus(status: SaveSlotInfo["status"]): string {
  return formatSaveSlotStatus(status);
}

describe("0.0.7.0 多槽位存档 UI 控制器", () => {
  it("刷新后提供三个手动槽和按新到旧排列的自动存档元数据", async () => {
    const bridge = new MockSimBridge();
    bridge.controller.setAutosave("auto-000001", { savedAtUnixMs: 1_800_000_000_000 });
    bridge.controller.setAutosave("auto-000002", { savedAtUnixMs: 1_800_000_001_000 });
    const controller = makeController(bridge);

    await controller.refresh();

    expect(controller.getSnapshot().list?.manual_slots.map((slot) => slot.slot)).toEqual([
      "slot-1",
      "slot-2",
      "slot-3",
    ]);
    expect(controller.getSnapshot().list?.autosaves.map((slot) => slot.slot)).toEqual([
      "auto-000002",
      "auto-000001",
    ]);
    expect(slotStatus("empty")).toBe("空");
    expect(slotStatus("ready")).toBe("已保存");
    expect(slotStatus("corrupted")).toBe("损坏");
    expect(slotStatus("incompatible")).toBe("不兼容");
    expect(formatSaveSlotTime(null)).toBe("暂无");
    expect(formatSaveSlotTime(0)).toContain("1970");
  });

  it("空槽直接保存，非空槽必须经过覆盖确认", async () => {
    const bridge = new MockSimBridge();
    const saveSlot = vi.spyOn(bridge, "saveSlot");
    const controller = makeController(bridge);
    await controller.refresh();

    await controller.requestSave("slot-2");
    expect(saveSlot).toHaveBeenCalledWith("slot-2");
    expect(controller.getSnapshot().pendingConfirmation).toBeNull();

    await controller.requestSave("slot-2");
    expect(controller.getSnapshot().pendingConfirmation).toEqual({ action: "save", slot: "slot-2" });
    controller.cancelPending();
    expect(saveSlot).toHaveBeenCalledTimes(1);

    await controller.requestSave("slot-2");
    await controller.confirmPending();
    expect(saveSlot).toHaveBeenCalledTimes(2);
  });

  it("列表尚未加载时先刷新，无法确认槽位时要求覆盖确认", async () => {
    const bridge = new MockSimBridge();
    const listSaveSlots = vi.spyOn(bridge, "listSaveSlots").mockResolvedValue({
      manual_slots: [],
      autosaves: [],
      has_unsaved_progress: false,
      fallback: null,
    });
    const controller = makeController(bridge);

    await controller.requestSave("slot-2");

    expect(listSaveSlots).toHaveBeenCalledTimes(1);
    expect(controller.getSnapshot().pendingConfirmation).toEqual({ action: "save", slot: "slot-2" });
  });

  it("读取成功应用快照并刷新列表，删除需要确认", async () => {
    const bridge = new MockSimBridge();
    await bridge.saveSlot("slot-3");
    const onLoadSnapshot = vi.fn<(snapshot: FullSnapshot) => void>();
    const onSlotsChanged = vi.fn();
    const controller = makeController(bridge, onLoadSnapshot, onSlotsChanged);
    await controller.refresh();

    await controller.loadSlot("slot-3");
    expect(onLoadSnapshot).toHaveBeenCalledTimes(1);
    expect(onSlotsChanged).toHaveBeenCalled();

    const deleteSaveSlot = vi.spyOn(bridge, "deleteSaveSlot");
    controller.requestDelete("slot-3");
    expect(controller.getSnapshot().pendingConfirmation).toEqual({ action: "delete", slot: "slot-3" });
    controller.cancelPending();
    expect(deleteSaveSlot).not.toHaveBeenCalled();

    controller.requestDelete("slot-3");
    await controller.confirmPending();
    expect(deleteSaveSlot).toHaveBeenCalledWith("slot-3");
    expect(controller.getSlotInfo("slot-3")?.status).toBe("empty");
  });

  it("三个手动槽相互独立", async () => {
    const bridge = new MockSimBridge();
    const controller = makeController(bridge);
    const speeds = ["x1", "x2", "x4"] as const;
    for (const [index, slot] of ["slot-1", "slot-2", "slot-3"].entries()) {
      await bridge.setSpeed(speeds[index]!);
      await controller.saveToSlot(slot);
    }

    const loadedSlots: string[] = [];
    for (const slot of ["slot-1", "slot-2", "slot-3"] as const) {
      const response = await controller.loadSlot(slot);
      loadedSlots.push(response!.slot);
    }
    expect(loadedSlots).toEqual(["slot-1", "slot-2", "slot-3"]);
  });

  it("坏档失败时保留回退候选，不自动读取且城市不变", async () => {
    const bridge = new MockSimBridge();
    bridge.controller.setAutosave("auto-000001", { savedAtUnixMs: 1_800_000_000_000 });
    bridge.controller.setCorruptedSaveSlot("slot-1", "坏档消息");
    const before = await bridge.getFullSnapshot();
    const onLoadSnapshot = vi.fn();
    const loadSlot = vi.spyOn(bridge, "loadSlot");
    const controller = makeController(bridge, onLoadSnapshot);
    await controller.refresh();

    await controller.loadSlot("slot-1");

    expect(controller.getSnapshot().loadFailure).toMatchObject({
      slot: "slot-1",
      message: "坏档消息",
      fallback: { slot: "auto-000001", tick: 0, saved_at_unix_ms: 1_800_000_000_000 },
    });
    expect(onLoadSnapshot).not.toHaveBeenCalled();
    expect(loadSlot).toHaveBeenCalledTimes(1);
    expect(await bridge.getFullSnapshot()).toEqual(before);
  });

  it("没有自动存档时坏档没有回退按钮数据，显式回退成功后清除失败状态", async () => {
    const bridge = new MockSimBridge();
    bridge.controller.setAutosave("auto-000001", null);
    bridge.controller.setCorruptedSaveSlot("slot-1", "坏档消息");
    const onLoadSnapshot = vi.fn();
    const controller = makeController(bridge, onLoadSnapshot);
    await controller.refresh();
    await controller.loadSlot("slot-1");
    expect(controller.getSnapshot().loadFailure?.fallback).toBeNull();

    bridge.controller.setAutosave("auto-000002", { savedAtUnixMs: 1_800_000_002_000 });
    bridge.controller.setCorruptedSaveSlot("slot-1", "坏档消息");
    await controller.loadSlot("slot-1");
    const fallback = controller.getSnapshot().loadFailure!.fallback!;
    await controller.loadSlot(fallback.slot);
    expect(onLoadSnapshot).toHaveBeenCalledTimes(1);
    expect(controller.getSnapshot().loadFailure).toBeNull();
  });
});

describe("0.0.7.0 本地关窗守卫", () => {
  it("纯函数和 beforeunload 处理按脏标记决定是否阻止关闭", () => {
    expect(hasUnsavedProgress({ cityEpoch: 1, stateSeq: 2 }, { cityEpoch: 1, stateSeq: 2 })).toBe(false);
    expect(hasUnsavedProgress({ cityEpoch: 1, stateSeq: 3 }, { cityEpoch: 1, stateSeq: 2 })).toBe(true);

    const preventDefault = vi.fn();
    const dirtyEvent = { preventDefault, returnValue: undefined as string | undefined };
    expect(handleBeforeUnload(dirtyEvent, true)).toBe(true);
    expect(preventDefault).toHaveBeenCalledTimes(1);
    expect(dirtyEvent.returnValue).toBe("");

    const cleanEvent = { preventDefault: vi.fn(), returnValue: undefined as string | undefined };
    expect(handleBeforeUnload(cleanEvent, false)).toBe(false);
    expect(cleanEvent.preventDefault).not.toHaveBeenCalled();
  });

  it("本地跟踪在状态帧推进后变脏，保存或读取成功后恢复干净且不查询后端", async () => {
    const bridge = new MockSimBridge();
    const hasUnsavedProgressSpy = vi.spyOn(bridge, "hasUnsavedProgress");
    const guard = createCloseGuard();
    guard.initialize({ cityEpoch: 1, stateSeq: 0 });
    expect(guard.getCachedUnsavedProgress()).toBe(false);

    const controller = createSaveSlotsUiController({
      bridge: {
        listSaveSlots: async () => ({
          manual_slots: [],
          autosaves: [],
          has_unsaved_progress: false,
          fallback: null,
        }),
        saveSlot: (slot) => bridge.saveSlot(slot),
        loadSlot: (slot) => bridge.loadSlot(slot),
        deleteSaveSlot: (slot) => bridge.deleteSaveSlot(slot),
      },
      onLoadSnapshot: (snapshot) => guard.updateCurrent({ cityEpoch: snapshot.city_epoch, stateSeq: snapshot.state_seq }),
      onSlotsChanged: vi.fn(),
      onProgressChanged: (position) => guard.setBaseline(position),
    });
    await controller.saveToSlot("slot-1");
    const frame = await bridge.setSpeed("x1");
    guard.updateCurrent({ cityEpoch: frame.city_epoch, stateSeq: frame.state_seq });
    expect(guard.getCachedUnsavedProgress()).toBe(true);

    await controller.loadSlot("slot-1");
    expect(guard.getCachedUnsavedProgress()).toBe(false);
    expect(hasUnsavedProgressSpy).not.toHaveBeenCalled();
  });

  it("保存响应先到达时，滞后的同城状态帧不会误报未保存进度", () => {
    const guard = createCloseGuard();
    guard.initialize({ cityEpoch: 4, stateSeq: 9 });
    guard.setBaseline({ cityEpoch: 4, stateSeq: 11 });

    expect(guard.getCachedUnsavedProgress()).toBe(false);
    guard.updateCurrent({ cityEpoch: 4, stateSeq: 12 });
    expect(guard.getCachedUnsavedProgress()).toBe(true);
  });
});
