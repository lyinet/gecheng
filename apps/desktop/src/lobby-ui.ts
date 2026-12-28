import type {
  FullSnapshot,
  LoadGameResponse,
  MapPresetInfo,
  NewCityResponse,
  SaveSlotInfo,
  SaveSlotList,
  SimBridge,
} from "@gecheng/shared-protocol";
import { queryError } from "./bridge/query-error";
import type { SaveSlotLoadFailure } from "./save-slots-ui";

const DEFAULT_PRESETS: MapPresetInfo[] = [
  { id: "coastal_plain", name: "滨海平原" },
  { id: "river_valley", name: "河谷盆地" },
];

export function shouldShowLaunchLobby(search: string): boolean {
  const params = new URLSearchParams(search);
  const lobby = params.get("lobby");
  if (lobby === "1") return true;
  if (lobby === "0") return false;
  return params.get("e2e") !== "1" && params.get("backend") !== "http";
}

export function lobbyContinueAction({
  hasCurrentCity,
  hasUnsavedProgress,
  hasRecentSave,
}: {
  hasCurrentCity: boolean;
  hasUnsavedProgress: boolean;
  hasRecentSave: boolean;
}): "resume" | "load" | "disabled" {
  if (hasCurrentCity && (!hasUnsavedProgress || !hasRecentSave)) return "resume";
  return hasRecentSave ? "load" : "disabled";
}

export function lobbyMapChoices(presets: readonly MapPresetInfo[] = DEFAULT_PRESETS): MapPresetInfo[] {
  return presets.filter(({ id }) => id === "coastal_plain" || id === "river_valley");
}

export function findMostRecentSave(list: SaveSlotList | null): SaveSlotInfo | null {
  if (!list) return null;
  let recent: SaveSlotInfo | null = null;
  for (const info of [...list.manual_slots, ...list.autosaves]) {
    if (info.status !== "ready") continue;
    if (!recent || (info.saved_at_unix_ms ?? -Infinity) > (recent.saved_at_unix_ms ?? -Infinity)) {
      recent = info;
    }
  }
  return recent;
}

export function displayCityName(name: string): string {
  return name?.trim() || "格城";
}

export function normalizeCityNameInput(input: string): { name: string; error: string | null } {
  const name = displayCityName(input);
  // 与内核一致，按 Unicode 码点计数，避免把补充平面字符算成两个字符。
  return { name, error: Array.from(name).length > 16 ? "城市名不能超过 16 个字符" : null };
}

export interface LobbyUiState {
  presets: MapPresetInfo[];
  cityName: string;
  selectedMapId: string;
  slots: SaveSlotList | null;
  recentSave: SaveSlotInfo | null;
  busy: boolean;
  error: string | null;
  loadFailure: SaveSlotLoadFailure | null;
  view: "main" | "new" | "slots";
}

export interface LobbyUiControllerOptions {
  bridge: Pick<SimBridge, "listMapPresets" | "listSaveSlots" | "newCity" | "loadSlot">;
  onLoadSnapshot: (snapshot: FullSnapshot) => void | Promise<void>;
}

export function createLobbyUiController({ bridge, onLoadSnapshot }: LobbyUiControllerOptions) {
  let state: LobbyUiState = {
    presets: lobbyMapChoices(),
    cityName: "",
    selectedMapId: "coastal_plain",
    slots: null,
    recentSave: null,
    busy: false,
    error: null,
    loadFailure: null,
    view: "main",
  };
  const listeners = new Set<() => void>();
  const update = (patch: Partial<LobbyUiState>) => {
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  };

  const refresh = async () => {
    if (state.busy) return;
    update({ view: "main", busy: true, error: null, loadFailure: null, slots: null, recentSave: null });
    let presets = lobbyMapChoices();
    let error: string | null = null;
    try {
      const choices = lobbyMapChoices(await bridge.listMapPresets());
      if (choices.length) presets = choices;
    } catch (reason) {
      error = `地图列表加载失败，已使用默认地图：${queryError(reason).message}`;
    }
    let slots: SaveSlotList | null = null;
    try {
      slots = await bridge.listSaveSlots();
    } catch (reason) {
      error = `存档列表加载失败：${queryError(reason).message}`;
    }
    update({
      presets,
      selectedMapId: presets.find(({ id }) => id === state.selectedMapId)?.id
        ?? presets[0]?.id ?? "coastal_plain",
      slots,
      recentSave: findMostRecentSave(slots),
      busy: false,
      error,
    });
  };

  const startNewCity = async (): Promise<NewCityResponse | null> => {
    if (state.busy) return null;
    const { name, error } = normalizeCityNameInput(state.cityName);
    if (error) {
      update({ error, loadFailure: null });
      return null;
    }
    update({ busy: true, error: null, loadFailure: null });
    try {
      const response = await bridge.newCity({ city_name: name, map_id: state.selectedMapId });
      await onLoadSnapshot(response.snapshot);
      return response;
    } catch (reason) {
      update({ error: `新建城市失败：${queryError(reason).message}` });
      return null;
    } finally {
      update({ busy: false });
    }
  };

  const loadSlot = async (slot: string): Promise<LoadGameResponse | null> => {
    if (state.busy) return null;
    update({ busy: true, error: null, loadFailure: null });
    try {
      const response = await bridge.loadSlot(slot);
      await onLoadSnapshot(response.snapshot);
      return response;
    } catch (reason) {
      const error = queryError(reason);
      update({
        error: `读取失败：${error.message}`,
        loadFailure: { slot, message: error.message, fallback: error.fallback ?? null },
      });
      return null;
    } finally {
      update({ busy: false });
    }
  };

  return {
    getSnapshot: () => state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    setView(view: LobbyUiState["view"]) {
      if (!state.busy) update({ view, error: state.slots ? null : state.error, loadFailure: null });
    },
    setCityName(cityName: string) {
      if (!state.busy) update({ cityName, error: normalizeCityNameInput(cityName).error, loadFailure: null });
    },
    selectMap(selectedMapId: string) {
      if (!state.busy && state.presets.some(({ id }) => id === selectedMapId)) {
        update({ selectedMapId, error: normalizeCityNameInput(state.cityName).error, loadFailure: null });
      }
    },
    refresh,
    startNewCity,
    loadSlot,
    async continueRecent() {
      return state.recentSave ? loadSlot(state.recentSave.slot) : null;
    },
    async loadFallback() {
      const fallback = state.loadFailure?.fallback;
      return fallback ? loadSlot(fallback.slot) : null;
    },
  };
}

export type LobbyUiController = ReturnType<typeof createLobbyUiController>;
