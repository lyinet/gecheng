import { describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  type FullSnapshot,
  type SaveSlotInfo,
  type SaveSlotList,
} from "@gecheng/shared-protocol";
import {
  createLobbyUiController,
  displayCityName,
  findMostRecentSave,
  lobbyContinueAction,
  lobbyMapChoices,
  normalizeCityNameInput,
  shouldShowLaunchLobby,
} from "../../apps/desktop/src/lobby-ui";

const coast = { id: "coastal_plain", name: "滨海平原" };
const valley = { id: "river_valley", name: "河谷盆地" };

function slotInfo(slot: string, status: SaveSlotInfo["status"], time: number | null): SaveSlotInfo {
  return {
    slot, status, exists: status !== "empty", saved_at_unix_ms: time,
    city_id: null, revision: null, tick: null, schema_version: null, engine_rules_version: null,
    game_data_hash: null, error_code: null, message: null,
  };
}

function makeLobby() {
  const bridge = new MockSimBridge();
  const onLoadSnapshot = vi.fn<(snapshot: FullSnapshot) => void>();
  const controller = createLobbyUiController({ bridge, onLoadSnapshot });
  return { bridge, controller, onLoadSnapshot };
}

describe("0.0.8.0 启动大厅与继续最近城市", () => {
  it.each([
    { search: "", show: true },
    { search: "?e2e=1", show: false },
    { search: "?backend=http", show: false },
    { search: "?e2e=1&lobby=1", show: true },
    { search: "?backend=http&lobby=1", show: true },
    { search: "?lobby=0", show: false },
  ])("查询串「$search」对应大厅显示状态 $show", ({ search, show }) => {
    expect(shouldShowLaunchLobby(search)).toBe(show);
  });

  it.each([
    { current: false, dirty: false, withSave: "load", withoutSave: "disabled" },
    { current: false, dirty: true, withSave: "load", withoutSave: "disabled" },
    { current: true, dirty: false, withSave: "resume", withoutSave: "resume" },
    { current: true, dirty: true, withSave: "load", withoutSave: "resume" },
  ])("从游戏返回=$current，存在未保存进度=$dirty 时按可用存档决定操作", ({
    current, dirty, withSave, withoutSave,
  }) => {
    const context = { hasCurrentCity: current, hasUnsavedProgress: dirty };
    expect(lobbyContinueAction({ ...context, hasRecentSave: true })).toBe(withSave);
    expect(lobbyContinueAction({ ...context, hasRecentSave: false })).toBe(withoutSave);
  });

  it("仅保留滨海平原和河谷盆地，沿用桥接返回的顺序", () => {
    expect(lobbyMapChoices([
      { id: "plain", name: "平地" }, valley, { id: "other", name: "其他" }, coast,
    ])).toEqual([valley, coast]);
  });

  it("跨手动槽和自动存档按时间选最新 ready，忽略不可读条目", () => {
    const list: SaveSlotList = {
      manual_slots: [slotInfo("slot-1", "empty", null), slotInfo("slot-2", "corrupted", 500)],
      autosaves: [slotInfo("auto-000001", "incompatible", 400)],
      has_unsaved_progress: false,
      fallback: null,
    };
    expect(findMostRecentSave(null)).toBeNull();
    expect(findMostRecentSave(list)).toBeNull();

    const manual = slotInfo("slot-3", "ready", 200);
    list.manual_slots.push(manual);
    list.autosaves.push(slotInfo("auto-000002", "ready", 100));
    expect(findMostRecentSave(list)).toEqual(manual);
    const latest = slotInfo("auto-000003", "ready", 300);
    list.autosaves.push(latest);
    expect(findMostRecentSave(list)).toEqual(latest);
  });
});

describe("0.0.8.0 大厅输入与顶栏城市名", () => {
  it("去首尾空白，空名称和纯空白都显示为格城", () => {
    expect(normalizeCityNameInput("  南 岸  ")).toEqual({ name: "南 岸", error: null });
    expect(normalizeCityNameInput("")).toEqual({ name: "格城", error: null });
    expect(displayCityName("  河畔  ")).toBe("河畔");
    expect(displayCityName("   ")).toBe("格城");
    expect(displayCityName("")).toBe("格城");
  });

  it.each(["城", "𠮷"])("按 Unicode 码点计算「%s」，第 17 个字符报错且不截断", (char) => {
    const valid = char.repeat(16);
    expect(normalizeCityNameInput(` ${valid} `)).toEqual({ name: valid, error: null });
    const invalid = valid + char;
    const result = normalizeCityNameInput(invalid);
    expect(result.name).toBe(invalid);
    expect(result.error).toContain("16");
  });
});

describe("0.0.8.0 大厅 UI 控制器", () => {
  it("刷新预设与存档，选中默认地图并记录最近自动存档", async () => {
    const { bridge, controller } = makeLobby();
    bridge.controller.setAutosave("auto-000001", { savedAtUnixMs: 1_800_000_000_000 });
    bridge.controller.setAutosave("auto-000002", { savedAtUnixMs: 1_800_000_001_000 });
    const maps = vi.spyOn(bridge, "listMapPresets");
    const slots = vi.spyOn(bridge, "listSaveSlots");
    await controller.refresh();

    expect(maps).toHaveBeenCalledTimes(1);
    expect(slots).toHaveBeenCalledTimes(1);
    const state = controller.getSnapshot();
    expect(state.presets).toEqual([coast, valley]);
    expect(state.selectedMapId).toBe(coast.id);
    expect(state.slots?.manual_slots).toHaveLength(3);
    expect(state.slots?.autosaves).toHaveLength(2);
    expect(state.recentSave?.slot).toBe("auto-000002");
    expect(state.busy).toBe(false);
    expect(state.error).toBeNull();
  });

  it("预设查询失败时仍提供两张默认地图并读取存档", async () => {
    const { bridge, controller } = makeLobby();
    vi.spyOn(bridge, "listMapPresets").mockRejectedValueOnce(new Error("预设不可用"));
    await controller.refresh();
    expect(controller.getSnapshot().presets).toEqual([coast, valley]);
    expect(controller.getSnapshot().slots?.manual_slots).toHaveLength(3);
    expect(controller.getSnapshot().error).toContain("预设不可用");
  });

  it.each([coast, valley])("新建$name城市，顶栏收到对应名称和地图的快照", async ({ id }) => {
    const { bridge, controller, onLoadSnapshot } = makeLobby();
    const newCity = vi.spyOn(bridge, "newCity");
    await controller.refresh();
    controller.setView("new");
    controller.setCityName("  云港  ");
    controller.selectMap(id);
    const result = await controller.startNewCity();

    const request = { city_name: "云港", map_id: id };
    expect(newCity).toHaveBeenCalledWith(request);
    expect(onLoadSnapshot).toHaveBeenCalledTimes(1);
    const snapshot = onLoadSnapshot.mock.calls[0]![0];
    expect(snapshot).toBe(result?.snapshot);
    expect(snapshot).toMatchObject(request);
    expect(displayCityName(snapshot.city_name)).toBe("云港");
    if (id === coast.id) {
      expect(snapshot.tiles.some(({ terrain }) => terrain === "water" || terrain === "mountain")).toBe(true);
    }
  });

  it("城市名超长时保留原输入，不请求新建城市", async () => {
    const { bridge, controller, onLoadSnapshot } = makeLobby();
    const newCity = vi.spyOn(bridge, "newCity");
    const cityName = "城".repeat(17);
    controller.setCityName(cityName);
    expect(await controller.startNewCity()).toBeNull();
    expect(controller.getSnapshot().cityName).toBe(cityName);
    expect(controller.getSnapshot().error).toContain("16");
    expect(newCity).not.toHaveBeenCalled();
    expect(onLoadSnapshot).not.toHaveBeenCalled();
  });

  it("桥接拒绝新建时保留表单和错误，不进入城市", async () => {
    const { bridge, controller, onLoadSnapshot } = makeLobby();
    vi.spyOn(bridge, "newCity").mockRejectedValueOnce({ message: "无法创建城市" });
    controller.setView("new");
    controller.setCityName("云港");
    expect(await controller.startNewCity()).toBeNull();
    expect(controller.getSnapshot()).toMatchObject({ view: "new", cityName: "云港", busy: false });
    expect(controller.getSnapshot().error).toContain("无法创建城市");
    expect(onLoadSnapshot).not.toHaveBeenCalled();
  });

  it("继续最近城市时读取最近的可用存档并传回存档城市名", async () => {
    const { bridge, controller, onLoadSnapshot } = makeLobby();
    await bridge.newCity({ city_name: "河岸", map_id: valley.id });
    await bridge.saveSlot("slot-2");
    await bridge.newCity({ city_name: "新港", map_id: coast.id });
    const loadSlot = vi.spyOn(bridge, "loadSlot");
    await controller.refresh();
    const result = await controller.continueRecent();

    expect(loadSlot).toHaveBeenCalledTimes(1);
    expect(loadSlot).toHaveBeenCalledWith("slot-2");
    expect(onLoadSnapshot).toHaveBeenCalledTimes(1);
    const snapshot = onLoadSnapshot.mock.calls[0]![0];
    expect(snapshot).toBe(result?.snapshot);
    expect(displayCityName(snapshot.city_name)).toBe("河岸");
    expect(snapshot.map_id).toBe(valley.id);
  });

  it("没有 ready 存档时继续操作不发起读取", async () => {
    const { bridge, controller, onLoadSnapshot } = makeLobby();
    const loadSlot = vi.spyOn(bridge, "loadSlot");
    await controller.refresh();
    expect(await controller.continueRecent()).toBeNull();
    expect(loadSlot).not.toHaveBeenCalled();
    expect(onLoadSnapshot).not.toHaveBeenCalled();
  });

  it("读取失败且没有候选时记录错误，不重试", async () => {
    const { bridge, controller, onLoadSnapshot } = makeLobby();
    const loadSlot = vi.spyOn(bridge, "loadSlot").mockRejectedValueOnce(new Error("存档不兼容"));
    expect(await controller.loadSlot("slot-1")).toBeNull();
    expect(controller.getSnapshot().error).toContain("存档不兼容");
    expect(controller.getSnapshot().loadFailure).toEqual({
      slot: "slot-1", message: "存档不兼容", fallback: null,
    });
    expect(await controller.loadFallback()).toBeNull();
    expect(loadSlot).toHaveBeenCalledTimes(1);
    expect(onLoadSnapshot).not.toHaveBeenCalled();
  });

  it("仅在明确请求恢复后读取候选自动存档，成功后清除失败信息", async () => {
    const { bridge, controller, onLoadSnapshot } = makeLobby();
    const fallback = { slot: "auto-000001", tick: 0, saved_at_unix_ms: 1_800_000_000_000, month: 1 };
    bridge.controller.setAutosave(fallback.slot, { savedAtUnixMs: fallback.saved_at_unix_ms });
    const loadSlot = vi.spyOn(bridge, "loadSlot").mockRejectedValueOnce({ message: "存档损坏", fallback });
    await controller.loadSlot("slot-3");
    expect(controller.getSnapshot().error).toContain("存档损坏");
    expect(controller.getSnapshot().loadFailure).toEqual({ slot: "slot-3", message: "存档损坏", fallback });
    expect(loadSlot).toHaveBeenCalledTimes(1);
    expect(loadSlot).toHaveBeenCalledWith("slot-3");
    expect(onLoadSnapshot).not.toHaveBeenCalled();

    const recovered = await controller.loadFallback();
    expect(loadSlot).toHaveBeenCalledTimes(2);
    expect(loadSlot).toHaveBeenLastCalledWith(fallback.slot);
    expect(onLoadSnapshot).toHaveBeenCalledWith(recovered?.snapshot);
    expect(controller.getSnapshot()).toMatchObject({ loadFailure: null, error: null, busy: false });
  });
});
