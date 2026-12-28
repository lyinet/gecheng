import type {
  FullSnapshot,
  HudSnapshot,
  LoadGameResponse,
  SaveGameResponse,
  SaveSlotInfo,
  SimBridge,
} from "@gecheng/shared-protocol";
import type { ProgressPosition } from "./close-guard";

export interface SaveFeedback {
  kind: "success" | "error";
  text: string;
}

export interface SaveUiState {
  saveSlotInfo: SaveSlotInfo | null;
  saveBusy: boolean;
  loadBusy: boolean;
  saveFeedback: SaveFeedback | null;
}

export const EMPTY_SAVE_UI_STATE: SaveUiState = {
  saveSlotInfo: null,
  saveBusy: false,
  loadBusy: false,
  saveFeedback: null,
};

export function isLoadDisabled(state: SaveUiState): boolean {
  return state.saveBusy || state.loadBusy || !state.saveSlotInfo || state.saveSlotInfo.status === "empty";
}

export function shouldApplyFullSnapshot(
  currentCityEpoch: number,
  snapshotCityEpoch: number,
  force = false,
): boolean {
  return force || snapshotCityEpoch >= currentCityEpoch;
}

export interface SaveUiControllerOptions {
  bridge: Pick<SimBridge, "saveGame" | "loadGame" | "getSaveSlotInfo">;
  onLoadSnapshot: (snapshot: FullSnapshot) => void | Promise<void>;
  onProgressChanged?: (position: ProgressPosition) => void | Promise<void>;
}

export type SaveUiListener = () => void;

function formatGameDate(hud: HudSnapshot): string {
  return `第 ${hud.year} 年 ${hud.month} 月 ${hud.day} 日`;
}

function formatCurrency(cents: number): string {
  return `¥${(cents / 100).toLocaleString("zh-CN", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  })}`;
}

function formatHudSummary(hud: HudSnapshot): string {
  return `${formatGameDate(hud)} · 人口 ${Math.max(0, Math.trunc(hud.population)).toLocaleString("zh-CN")} · 资金 ${formatCurrency(hud.treasury_cents)}`;
}

function formatSavedAt(unixMs: number): string | null {
  const date = new Date(unixMs);
  if (Number.isNaN(date.getTime())) return null;
  return date.toLocaleString("zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function errorMessage(error: unknown, fallback: string): string {
  if (error && typeof error === "object" && "message" in error) {
    const message = error.message;
    if (typeof message === "string" && message.trim()) return message;
  }
  if (error instanceof Error && error.message.trim()) return error.message;
  return fallback;
}

export function formatSaveSlotSummary(info: SaveSlotInfo | null, hud: HudSnapshot | null = null): string {
  if (!info) return "存档信息加载中";
  if (info.status === "empty") return "暂无存档";
  if (info.status === "ready") {
    if (hud) return `已保存：${formatHudSummary(hud)}`;
    const savedAt = info.saved_at_unix_ms === null ? null : formatSavedAt(info.saved_at_unix_ms);
    if (savedAt) return `已保存：${savedAt} · Tick ${info.tick ?? "-"}`;
    return `已保存：修订 ${info.revision ?? "-"} · Tick ${info.tick ?? "-"}`;
  }
  if (info.status === "corrupted") return `存档损坏：${info.message || "无法读取此存档"}`;
  if (info.status === "incompatible") return `存档不兼容：${info.message || "当前版本无法读取此存档"}`;
  return `存档异常：${info.message || "存档槽位信息不可用"}`;
}

export function createSaveUiController({ bridge, onLoadSnapshot, onProgressChanged }: SaveUiControllerOptions) {
  let state: SaveUiState = EMPTY_SAVE_UI_STATE;
  let lastHud: HudSnapshot | null = null;
  const listeners = new Set<SaveUiListener>();

  const notify = () => {
    for (const listener of listeners) listener();
  };

  const update = (patch: Partial<SaveUiState>) => {
    state = { ...state, ...patch };
    notify();
  };

  const refreshSlotInfo = async (): Promise<void> => {
    try {
      update({ saveSlotInfo: await bridge.getSaveSlotInfo() });
    } catch {
      // 槽位信息只是辅助 UI。桥接暂时不可用时保留上一次可用状态，避免影响城市操作。
    }
  };

  const save = async (): Promise<SaveGameResponse | null> => {
    if (state.saveBusy || state.loadBusy) return null;
    update({ saveBusy: true });
    let savedPosition: ProgressPosition | null = null;
    try {
      const response = await bridge.saveGame();
      lastHud = response.hud;
      savedPosition = { cityEpoch: response.city_epoch, stateSeq: response.state_seq };
      update({
        saveFeedback: { kind: "success", text: `保存成功：${formatHudSummary(response.hud)}` },
      });
      return response;
    } catch (error) {
      update({
        saveFeedback: { kind: "error", text: `保存失败：${errorMessage(error, "无法保存当前城市")}` },
      });
      return null;
    } finally {
      await refreshSlotInfo();
      if (savedPosition) await onProgressChanged?.(savedPosition);
      update({ saveBusy: false });
    }
  };

  const load = async (): Promise<LoadGameResponse | null> => {
    if (state.saveBusy || state.loadBusy) return null;
    update({ loadBusy: true });
    let loadedPosition: ProgressPosition | null = null;
    try {
      const response = await bridge.loadGame();
      lastHud = response.snapshot.hud;
      await onLoadSnapshot(response.snapshot);
      loadedPosition = {
        cityEpoch: response.snapshot.city_epoch,
        stateSeq: response.snapshot.state_seq,
      };
      update({
        saveFeedback: { kind: "success", text: `读取成功：${formatHudSummary(response.snapshot.hud)}` },
      });
      return response;
    } catch (error) {
      update({
        saveFeedback: { kind: "error", text: `读取失败：${errorMessage(error, "无法读取此存档")}` },
      });
      return null;
    } finally {
      await refreshSlotInfo();
      if (loadedPosition) await onProgressChanged?.(loadedPosition);
      update({ loadBusy: false });
    }
  };

  return {
    getSnapshot: (): SaveUiState => state,
    subscribe: (listener: SaveUiListener): (() => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    refreshSlotInfo,
    save,
    load,
    getSlotSummary: (): string => formatSaveSlotSummary(state.saveSlotInfo, lastHud),
  };
}
