import { describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  type FullSnapshot,
  type IpcErrorCode,
  type SaveGameResponse,
  type SaveSlotInfo,
  type StateFrame,
} from "@gecheng/shared-protocol";
import {
  createSaveUiController,
  EMPTY_SAVE_UI_STATE,
  formatSaveSlotSummary,
  isLoadDisabled,
  shouldApplyFullSnapshot,
} from "../../apps/desktop/src/save-ui";

function slotInfo(status: SaveSlotInfo["status"], message: string | null = null): SaveSlotInfo {
  return {
    slot: "slot-1",
    status,
    exists: status !== "empty",
    city_id: status === "ready" ? "test-city" : null,
    revision: status === "ready" ? 1 : null,
    tick: status === "ready" ? 12 : null,
    saved_at_unix_ms: status === "ready" ? 1_800_000_000_000 : null,
    schema_version: status === "ready" ? 2 : null,
    engine_rules_version: status === "ready" ? 5 : null,
    game_data_hash: null,
    error_code: status === "empty" ? null : (status === "corrupted" ? "save_corrupted" : status === "incompatible" ? "save_incompatible" : "save_io_error"),
    message,
  };
}

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

describe("0.0.6.0 存读档 UI 控制器", () => {
  it("初始空槽显示暂无存档并禁用读取", async () => {
    const bridge = new MockSimBridge();
    const controller = createSaveUiController({ bridge, onLoadSnapshot: vi.fn() });

    await controller.refreshSlotInfo();

    expect(controller.getSnapshot().saveSlotInfo?.status).toBe("empty");
    expect(controller.getSlotSummary()).toBe("暂无存档");
    expect(isLoadDisabled(controller.getSnapshot())).toBe(true);
    expect(isLoadDisabled(EMPTY_SAVE_UI_STATE)).toBe(true);
  });

  it("保存成功后反馈含 HUD，槽位刷新为 ready，重启摘要显示保存时间和 Tick", async () => {
    const bridge = new MockSimBridge();
    const controller = createSaveUiController({ bridge, onLoadSnapshot: vi.fn() });

    await controller.refreshSlotInfo();
    const response = await controller.save();
    const info = controller.getSnapshot().saveSlotInfo;

    expect(response).not.toBeNull();
    expect(controller.getSnapshot().saveFeedback).toMatchObject({ kind: "success" });
    expect(controller.getSnapshot().saveFeedback?.text).toContain("第 1 年 1 月 1 日");
    expect(controller.getSnapshot().saveFeedback?.text).toContain("人口 0");
    expect(controller.getSnapshot().saveFeedback?.text).toContain("资金");
    expect(info?.status).toBe("ready");
    expect(controller.getSlotSummary()).toContain("人口 0");
    expect(isLoadDisabled(controller.getSnapshot())).toBe(false);

    const restarted = createSaveUiController({ bridge, onLoadSnapshot: vi.fn() });
    await restarted.refreshSlotInfo();
    expect(restarted.getSlotSummary()).toContain("Tick 0");
    expect(restarted.getSlotSummary()).toContain(String(new Date(info!.saved_at_unix_ms!).getFullYear()));
    expect(formatSaveSlotSummary(info)).toContain("Tick 0");
  });

  it("保存后修改城市再读取，回调收到保存快照且后续帧仍可推进", async () => {
    const bridge = new MockSimBridge({ cityId: "load-city" });
    const onLoadSnapshot = vi.fn<(snapshot: FullSnapshot) => void>();
    const controller = createSaveUiController({ bridge, onLoadSnapshot });
    await controller.refreshSlotInfo();
    await controller.save();
    const savedSnapshot = await bridge.getFullSnapshot();

    bridge.controller.emitStateFrame({
      city_epoch: savedSnapshot.city_epoch,
      state_seq: savedSnapshot.state_seq + 1,
      hud: { ...savedSnapshot.hud, tax_r: 12, treasury_cents: 1 },
      dirty_tiles: [],
      overlay_rev: savedSnapshot.overlay_rev + 1,
    });
    const beforeLoad = await bridge.getFullSnapshot();
    const frames: StateFrame[] = [];
    const unsubscribe = await bridge.subscribeState((frame) => frames.push(frame));

    await controller.load();

    expect(onLoadSnapshot).toHaveBeenCalledTimes(1);
    const loaded = onLoadSnapshot.mock.calls[0]![0];
    expect(loaded.city_id).toBe(savedSnapshot.city_id);
    expect(loaded.hud).toEqual(savedSnapshot.hud);
    expect(loaded.tiles).toEqual(savedSnapshot.tiles);
    expect(loaded.city_epoch).toBe(beforeLoad.city_epoch + 1);
    expect(loaded.state_seq).toBe(0);
    expect(frames.at(-1)).toMatchObject({ city_epoch: loaded.city_epoch, state_seq: 0 });

    const nextFrame = await bridge.setSpeed("x1");
    expect(nextFrame).toMatchObject({ city_epoch: loaded.city_epoch, state_seq: 1 });
    unsubscribe();
  });

  it.each([
    ["corrupted", "save_corrupted", "坏档消息"],
    ["incompatible", "save_incompatible", "版本不兼容消息"],
    ["error", "save_io_error", "磁盘 IO 消息"],
  ] as const)("读取 %s 错误显示后端 message 且不污染城市", async (status, code, message) => {
    const bridge = new MockSimBridge();
    const before = await bridge.getFullSnapshot();
    const onLoadSnapshot = vi.fn();
    const controller = createSaveUiController({ bridge, onLoadSnapshot });
    bridge.controller.setSaveSlotInfo(slotInfo(status, message));
    bridge.controller.setLoadError({ code, message });
    await controller.refreshSlotInfo();

    await expect(controller.load()).resolves.toBeNull();

    expect(controller.getSnapshot().saveFeedback).toEqual({ kind: "error", text: `读取失败：${message}` });
    expect(onLoadSnapshot).not.toHaveBeenCalled();
    expect(await bridge.getFullSnapshot()).toEqual(before);

    bridge.controller.setLoadError(null);
    bridge.controller.setSaveSlotInfo(null);
    await expect(controller.save()).resolves.not.toBeNull();
  });

  it("保存错误显示后端 message 且城市不变，清除错误后仍可保存", async () => {
    const bridge = new MockSimBridge();
    const before = await bridge.getFullSnapshot();
    const controller = createSaveUiController({ bridge, onLoadSnapshot: vi.fn() });
    bridge.controller.setSaveError({ code: "save_io_error", message: "保存 IO 失败" });

    await expect(controller.save()).resolves.toBeNull();
    expect(controller.getSnapshot().saveFeedback).toEqual({ kind: "error", text: "保存失败：保存 IO 失败" });
    expect(await bridge.getFullSnapshot()).toEqual(before);

    bridge.controller.setSaveError(null);
    await expect(controller.save()).resolves.not.toBeNull();
  });

  it("坏档和不兼容槽位允许点击读取，纪元回退快照会被丢弃", () => {
    for (const status of ["corrupted", "incompatible"] as const) {
      expect(isLoadDisabled({ ...EMPTY_SAVE_UI_STATE, saveSlotInfo: slotInfo(status, "请检查存档") })).toBe(false);
    }
    expect(shouldApplyFullSnapshot(5, 4)).toBe(false);
    expect(shouldApplyFullSnapshot(5, 5)).toBe(true);
    expect(shouldApplyFullSnapshot(5, 4, true)).toBe(true);
  });

  it("保存或读取进行中会阻止重复桥接调用", async () => {
    const bridge = new MockSimBridge();
    const saveResponse = await bridge.saveGame();
    const saveGate = deferred<SaveGameResponse>();
    const saveGame = vi.fn(() => saveGate.promise);
    const loadGame = vi.fn(() => bridge.loadGame());
    const delayedSaveController = createSaveUiController({
      bridge: { saveGame, loadGame, getSaveSlotInfo: () => bridge.getSaveSlotInfo() },
      onLoadSnapshot: vi.fn(),
    });

    const saving = delayedSaveController.save();
    expect(await delayedSaveController.save()).toBeNull();
    expect(await delayedSaveController.load()).toBeNull();
    expect(saveGame).toHaveBeenCalledTimes(1);
    saveGate.resolve(saveResponse);
    await saving;

    const loadGate = deferred<Awaited<ReturnType<MockSimBridge["loadGame"]>>>();
    const delayedLoad = vi.fn(() => loadGate.promise);
    const delayedLoadController = createSaveUiController({
      bridge: {
        saveGame: () => bridge.saveGame(),
        loadGame: delayedLoad,
        getSaveSlotInfo: () => bridge.getSaveSlotInfo(),
      },
      onLoadSnapshot: vi.fn(),
    });
    await delayedLoadController.refreshSlotInfo();
    const loading = delayedLoadController.load();
    expect(await delayedLoadController.load()).toBeNull();
    expect(await delayedLoadController.save()).toBeNull();
    expect(delayedLoad).toHaveBeenCalledTimes(1);
    loadGate.resolve(await bridge.loadGame());
    await loading;
  });
});
