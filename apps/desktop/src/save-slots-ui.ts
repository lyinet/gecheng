import type {
  FallbackCandidate,
  FullSnapshot,
  LoadGameResponse,
  SaveGameResponse,
  SaveSlotInfo,
  SaveSlotList,
  SimBridge,
} from "@gecheng/shared-protocol";
import { queryError } from "./bridge/query-error";
import type { ProgressPosition } from "./close-guard";

export interface SaveSlotsFeedback {
  kind: "success" | "error";
  text: string;
}

export interface PendingSaveSlotConfirmation {
  action: "save" | "delete";
  slot: string;
}

export interface SaveSlotLoadFailure {
  slot: string;
  message: string;
  fallback: FallbackCandidate | null;
}

export interface SaveSlotsUiState {
  list: SaveSlotList | null;
  busy: boolean;
  pendingConfirmation: PendingSaveSlotConfirmation | null;
  feedback: SaveSlotsFeedback | null;
  loadFailure: SaveSlotLoadFailure | null;
  listError: string | null;
}

export const EMPTY_SAVE_SLOTS_UI_STATE: SaveSlotsUiState = {
  list: null,
  busy: false,
  pendingConfirmation: null,
  feedback: null,
  loadFailure: null,
  listError: null,
};

export interface SaveSlotsUiControllerOptions {
  bridge: Pick<SimBridge, "listSaveSlots" | "saveSlot" | "loadSlot" | "deleteSaveSlot">;
  onLoadSnapshot: (snapshot: FullSnapshot) => void | Promise<void>;
  onSlotsChanged?: () => void | Promise<void>;
  onProgressChanged?: (position: ProgressPosition) => void | Promise<void>;
}

export type SaveSlotsUiListener = () => void;

function errorMessage(error: unknown, fallback: string): string {
  if (error && typeof error === "object" && "message" in error) {
    const message = error.message;
    if (typeof message === "string" && message.trim()) return message;
  }
  if (error instanceof Error && error.message.trim()) return error.message;
  return fallback;
}

export function formatSaveSlotStatus(status: SaveSlotInfo["status"]): string {
  if (status === "empty") return "空";
  if (status === "ready") return "已保存";
  if (status === "corrupted") return "损坏";
  if (status === "incompatible") return "不兼容";
  return "异常";
}

export function formatSaveSlotTime(unixMs: number | null): string {
  if (unixMs === null) return "暂无";
  const date = new Date(unixMs);
  if (Number.isNaN(date.getTime())) return "未知";
  return date.toLocaleString("zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function findSlot(list: SaveSlotList | null, slot: string): SaveSlotInfo | null {
  return [...(list?.manual_slots ?? []), ...(list?.autosaves ?? [])].find((info) => info.slot === slot) ?? null;
}

export function createSaveSlotsUiController({
  bridge,
  onLoadSnapshot,
  onSlotsChanged,
  onProgressChanged,
}: SaveSlotsUiControllerOptions) {
  let state: SaveSlotsUiState = EMPTY_SAVE_SLOTS_UI_STATE;
  const listeners = new Set<SaveSlotsUiListener>();

  const notify = () => {
    for (const listener of listeners) listener();
  };

  const update = (patch: Partial<SaveSlotsUiState>) => {
    state = { ...state, ...patch };
    notify();
  };

  const refresh = async (): Promise<SaveSlotList | null> => {
    try {
      const list = await bridge.listSaveSlots();
      update({ list, listError: null });
      return list;
    } catch (error) {
      update({ listError: errorMessage(error, "无法加载存档列表") });
      return null;
    }
  };

  const finishOperation = async () => {
    await refresh();
    await onSlotsChanged?.();
  };

  const saveToSlot = async (slot: string): Promise<SaveGameResponse | null> => {
    if (state.busy) return null;
    update({ busy: true, loadFailure: null });
    let savedPosition: ProgressPosition | null = null;
    try {
      const response = await bridge.saveSlot(slot);
      savedPosition = { cityEpoch: response.city_epoch, stateSeq: response.state_seq };
      update({ feedback: { kind: "success", text: `保存成功：${slot}` } });
      return response;
    } catch (error) {
      update({ feedback: { kind: "error", text: `保存失败：${errorMessage(error, "无法保存当前城市")}` } });
      return null;
    } finally {
      await finishOperation();
      if (savedPosition) await onProgressChanged?.(savedPosition);
      update({ busy: false });
    }
  };

  const loadSlot = async (slot: string): Promise<LoadGameResponse | null> => {
    if (state.busy) return null;
    update({ busy: true, loadFailure: null });
    let loadedPosition: ProgressPosition | null = null;
    try {
      const response = await bridge.loadSlot(slot);
      await onLoadSnapshot(response.snapshot);
      loadedPosition = {
        cityEpoch: response.snapshot.city_epoch,
        stateSeq: response.snapshot.state_seq,
      };
      update({
        feedback: { kind: "success", text: `读取成功：${slot} · Tick ${response.tick}` },
        loadFailure: null,
      });
      return response;
    } catch (reason) {
      const error = queryError(reason);
      update({
        feedback: { kind: "error", text: `读取失败：${error.message}` },
        loadFailure: {
          slot,
          message: error.message,
          fallback: error.fallback ?? null,
        },
      });
      return null;
    } finally {
      await finishOperation();
      if (loadedPosition) await onProgressChanged?.(loadedPosition);
      update({ busy: false });
    }
  };

  const deleteSlot = async (slot: string): Promise<boolean> => {
    if (state.busy) return false;
    update({ busy: true, loadFailure: null });
    try {
      const response = await bridge.deleteSaveSlot(slot);
      if (response.deleted) {
        update({ feedback: { kind: "success", text: `删除成功：${slot}` } });
      } else {
        update({ feedback: { kind: "error", text: `删除失败：${slot} 不存在` } });
      }
      return response.deleted;
    } catch (error) {
      update({ feedback: { kind: "error", text: `删除失败：${errorMessage(error, "无法删除此存档")}` } });
      return false;
    } finally {
      await finishOperation();
      update({ busy: false });
    }
  };

  const requestSave = async (slot: string): Promise<void> => {
    if (state.busy) return;
    let info = findSlot(state.list, slot);
    if (state.list === null || info === null) {
      await refresh();
      info = findSlot(state.list, slot);
    }
    if (!info || info.status !== "empty") {
      update({ pendingConfirmation: { action: "save", slot } });
      return;
    }
    await saveToSlot(slot);
  };

  const requestDelete = (slot: string): void => {
    if (state.busy) return;
    const info = findSlot(state.list, slot);
    if (!info || info.status === "empty") return;
    update({ pendingConfirmation: { action: "delete", slot } });
  };

  const confirmPending = async (): Promise<void> => {
    const pending = state.pendingConfirmation;
    if (!pending || state.busy) return;
    update({ pendingConfirmation: null });
    if (pending.action === "save") await saveToSlot(pending.slot);
    else await deleteSlot(pending.slot);
  };

  const cancelPending = (): void => {
    if (state.pendingConfirmation) update({ pendingConfirmation: null });
  };

  return {
    getSnapshot: (): SaveSlotsUiState => state,
    subscribe: (listener: SaveSlotsUiListener): (() => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    refresh,
    requestSave,
    requestDelete,
    saveToSlot,
    loadSlot,
    deleteSlot,
    confirmPending,
    cancelPending,
    getSlotInfo: (slot: string): SaveSlotInfo | null => findSlot(state.list, slot),
  };
}
