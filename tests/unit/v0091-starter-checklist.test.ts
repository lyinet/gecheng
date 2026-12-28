import { afterEach, describe, expect, it, vi } from "vitest";
import {
  MAP_WIDTH,
  TILE_COUNT,
  TILE_FLAG_ABANDONED,
  TILE_FLAG_CONSTRUCTING,
  type MonthRecord,
  type TileSnapshot,
} from "@gecheng/shared-protocol";
import {
  STARTER_STEP_IDS,
  STARTER_STEP_LABELS,
  advanceStarterChecklist,
  countCompletedStarterSteps,
  createStarterChecklistState,
  getStarterStorage,
  isStarterChecklistComplete,
  readStarterCollapsed,
  readStarterSkipped,
  updateStarterChecklist,
  writeStarterCollapsed,
  writeStarterSkipped,
  type StarterSettingsStorage,
} from "../../apps/desktop/src/starter-checklist";

function tile(index: number, patch: Partial<TileSnapshot>): TileSnapshot {
  return {
    index, terrain: "plain", occupancy: "empty", zone: null, def_id: null, level: 0,
    building_id: null, is_anchor: false, road_mask: 0, flags: 0, rotation: 0,
    ...patch,
  };
}

function monthRecord(month: number, net_cents: number): MonthRecord {
  return {
    year: 1, month, net_cents, residential_tax_cents: Math.max(0, net_cents),
    commercial_tax_cents: 0, industrial_tax_cents: 0, ai_tax_cents: 0, road_upkeep_cents: Math.max(0, -net_cents),
  };
}

const empty = { road: false, utilities: false, zones: false, population: false, profit: false };
const emptyHud = { population: 0, monthly_records: [] };
const road = tile(0, { occupancy: "road" });
const power = tile(1, {
  occupancy: "building", def_id: "power_coal_s", level: 1, building_id: TILE_COUNT + 1, is_anchor: true,
});
const water = tile(6, {
  occupancy: "building", def_id: "water_tower_s", level: 1, building_id: TILE_COUNT + 2, is_anchor: true,
});
const zones = [
  tile(3, { occupancy: "zone", zone: "residential" }),
  tile(4, { occupancy: "zone", zone: "commercial" }),
  tile(5, { occupancy: "zone", zone: "industrial" }),
];

describe("起步清单判定", () => {
  it("按展示顺序提供五步标签，空城全部未完成", () => {
    expect(STARTER_STEP_IDS.map((id) => STARTER_STEP_LABELS[id])).toEqual([
      "铺路", "建电站与水塔", "划 R / C / I", "人口破 100", "首次月度盈利",
    ]);
    const state = createStarterChecklistState();
    expect(state).toEqual({ cityEpoch: null, progress: empty });
    const progress = advanceStarterChecklist(state.progress, emptyHud, []);
    expect(progress).toEqual(empty);
    expect(countCompletedStarterSteps(progress)).toBe(0);
    expect(isStarterChecklistComplete(progress)).toBe(false);
  });

  it("道路占用或 road_basic 均可单独完成铺路", () => {
    for (const entry of [road, tile(0, { def_id: "road_basic" })]) {
      expect(advanceStarterChecklist(empty, emptyHud, [entry])).toEqual({ ...empty, road: true });
    }
  });

  it("高压线和拆路后复位的空格都不触发铺路", () => {
    const line = tile(1, { occupancy: "power_line", def_id: "power_line", level: 1, is_anchor: true });
    const cleared = tile(road.index, { occupancy: "empty", def_id: null });
    expect(advanceStarterChecklist(empty, emptyHud, [line, cleared])).toEqual(empty);
  });

  it("电站和水塔须同时存在，支持缓存的单次迭代器", () => {
    expect(advanceStarterChecklist(empty, emptyHud, [power])).toEqual(empty);
    expect(advanceStarterChecklist(empty, emptyHud, [water])).toEqual(empty);
    const cache = new Map([[power.index, power], [water.index, water]]);
    expect(advanceStarterChecklist(empty, emptyHud, cache.values())).toEqual({ ...empty, utilities: true });
  });

  it("2×2 电站的三个非锚点格均保留建筑定义，任一格和水塔即可完成", () => {
    for (const offset of [1, MAP_WIDTH, MAP_WIDTH + 1]) {
      const part = { ...power, index: power.index + offset, is_anchor: false };
      expect(advanceStarterChecklist(empty, emptyHud, [part, water]).utilities).toBe(true);
    }
  });

  it("施工中的区划按 zone 识别，施工标记也不排除已放置的设施", () => {
    const constructing = zones.map((entry) => ({ ...entry, flags: TILE_FLAG_CONSTRUCTING }));
    // 当前内核直接落成设施。即使观测到施工标记，仍按已写入的定义判定。
    const facilities = [power, water].map((entry) => ({ ...entry, flags: TILE_FLAG_CONSTRUCTING }));
    expect(advanceStarterChecklist(empty, emptyHud, [...constructing, ...facilities])).toEqual({
      ...empty, utilities: true, zones: true,
    });
  });

  it("荒废的区划建筑仍算该类出现过", () => {
    const abandoned = tile(5, {
      occupancy: "building", zone: "industrial", def_id: "ind_lv1", flags: TILE_FLAG_ABANDONED,
      level: 1, building_id: 6, is_anchor: true,
    });
    const tiles = zones.map((entry) => entry.zone === "industrial" ? abandoned : entry);
    expect(advanceStarterChecklist(empty, emptyHud, tiles)).toEqual({ ...empty, zones: true });
  });

  it("R / C / I 缺任一类均不完成", () => {
    for (const missing of zones) {
      const partial = zones.filter((entry) => entry !== missing);
      expect(advanceStarterChecklist(empty, emptyHud, partial)).toEqual(empty);
    }
    expect(advanceStarterChecklist(empty, emptyHud, zones)).toEqual({ ...empty, zones: true });
  });

  it("已建成的区划可以只保留建筑编号，或只靠 zone 识别", () => {
    const buildings = ["res_lv1", "com_lv2", "ind_lv3"].map((def_id, index) =>
      tile(index, { occupancy: "building", def_id }),
    );
    const retained = zones.map((entry) => tile(entry.index, { occupancy: "building", zone: entry.zone }));
    expect(advanceStarterChecklist(empty, emptyHud, buildings)).toEqual({ ...empty, zones: true });
    expect(advanceStarterChecklist(empty, emptyHud, retained)).toEqual({ ...empty, zones: true });
  });

  it("人口严格超过 100 才完成，缺少月度记录时按空处理", () => {
    expect(advanceStarterChecklist(empty, { population: 100 }, [])).toEqual(empty);
    expect(advanceStarterChecklist(empty, { population: 101 }, [])).toEqual({ ...empty, population: true });
  });

  it("任一月净收支为正即可先完成盈利，零和负数均不算", () => {
    const records = [monthRecord(2, 0), monthRecord(3, -1)];
    expect(advanceStarterChecklist(empty, { population: 0, monthly_records: records }, [])).toEqual(empty);
    const hud = { population: 0, monthly_records: [monthRecord(1, 1), ...records] };
    const progress = advanceStarterChecklist(empty, hud, []);
    expect(progress).toEqual({ ...empty, profit: true });
    expect(countCompletedStarterSteps(progress)).toBe(1);
    expect(isStarterChecklistComplete(progress)).toBe(false);
  });

  it("同一纪元完成后，拆除、人口下降和近期仅有亏损都不会撤销进度", () => {
    const hud = { population: 101, monthly_records: [monthRecord(1, 1)] };
    const tiles = [road, power, water, ...zones];
    const first = updateStarterChecklist(createStarterChecklistState(), 7, hud, tiles.values());
    expect(isStarterChecklistComplete(first.progress)).toBe(true);
    expect(countCompletedStarterSteps(first.progress)).toBe(5);
    const laterHud = { population: 99, monthly_records: [monthRecord(2, -1)] };
    const later = updateStarterChecklist(first, 7, laterHud, []);
    expect(later.progress).toEqual(first.progress);
    expect(later.progress).not.toBe(first.progress);
  });

  it("前三步已完成时仍返回新对象，并继续判定人口和盈利", () => {
    const previous = Object.freeze({ ...empty, road: true, utilities: true, zones: true });
    const unchanged = advanceStarterChecklist(previous, emptyHud, []);
    expect(unchanged).not.toBe(previous);
    expect(unchanged).toEqual(previous);
    const hud = { population: 101, monthly_records: [monthRecord(1, 1)] };
    expect(advanceStarterChecklist(previous, hud, [])).toEqual({ ...previous, population: true, profit: true });
  });

  it("首次绑定纪元和纪元变小时都只按当前城市重新计算", () => {
    const unbound = { cityEpoch: null, progress: { ...empty, profit: true } };
    const first = updateStarterChecklist(unbound, 9, emptyHud, [road]);
    expect(first).toEqual({ cityEpoch: 9, progress: { ...empty, road: true } });
    const loaded = updateStarterChecklist(first, 2, emptyHud, [power, water]);
    expect(loaded).toEqual({ cityEpoch: 2, progress: { ...empty, utilities: true } });
  });

  it("同一纪元累加，切换纪元仅保留新城观测，不修改原状态或进度", () => {
    const state = Object.freeze({
      cityEpoch: 1,
      progress: Object.freeze({ ...empty, road: true }),
    });
    const same = updateStarterChecklist(state, 1, { population: 101 }, []);
    expect(same).toEqual({ cityEpoch: 1, progress: { ...empty, road: true, population: true } });
    const changed = updateStarterChecklist(same, 2, emptyHud, zones);
    expect(changed).toEqual({ cityEpoch: 2, progress: { ...empty, zones: true } });
    expect(same.cityEpoch).toBe(1);
    expect(same.progress.road).toBe(true);
  });
});

function memoryStorage(values = new Map<string, string>()): StarterSettingsStorage {
  return {
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
    removeItem: (key) => values.delete(key),
  };
}

describe.each([
  { name: "跳过", key: "gecheng.starterChecklist.skipped", read: readStarterSkipped, write: writeStarterSkipped },
  { name: "收起", key: "gecheng.starterChecklist.collapsed", read: readStarterCollapsed, write: writeStarterCollapsed },
])("起步清单本地设置 · $name", ({ key, read, write }) => {
  it("默认关闭，启用后重新加载仍保留，关闭时删除键", () => {
    const values = new Map<string, string>();
    const storage = memoryStorage(values);
    expect(read(storage)).toBe(false);
    expect(write(true, storage)).toBe(true);
    expect(values.get(key)).toBe("1");
    const reloaded = memoryStorage(values);
    expect(read(reloaded)).toBe(true);
    expect(write(false, reloaded)).toBe(true);
    expect(values.has(key)).toBe(false);
    expect(read(storage)).toBe(false);
  });

  it("损坏值按默认值处理", () => {
    const storage = memoryStorage();
    for (const value of ["yes", "", "0", "true"]) {
      storage.setItem(key, value);
      expect(read(storage)).toBe(false);
    }
  });

  it("存储不可用或读写、删除抛错时返回 false", () => {
    function fail(): never {
      throw new Error("storage unavailable");
    }
    const broken = { getItem: fail, setItem: fail, removeItem: fail };
    for (const storage of [null, broken]) {
      expect(read(storage)).toBe(false);
      expect(write(true, storage)).toBe(false);
      expect(write(false, storage)).toBe(false);
    }
  });
});

describe("起步清单全局存储", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("跳过和收起互不影响，切换城市不清除本机设置", () => {
    vi.stubGlobal("localStorage", memoryStorage());
    expect(writeStarterSkipped(true)).toBe(true);
    expect(readStarterCollapsed()).toBe(false);
    const first = updateStarterChecklist(createStarterChecklistState(), 1, emptyHud, []);
    updateStarterChecklist(first, 2, emptyHud, []);
    expect(readStarterSkipped()).toBe(true);
    expect(writeStarterCollapsed(true)).toBe(true);
    expect(writeStarterSkipped(false)).toBe(true);
    expect(readStarterCollapsed()).toBe(true);
  });

  it("仅 undefined 使用默认存储，显式 null 不读取或修改全局设置", () => {
    vi.stubGlobal("localStorage", memoryStorage());
    expect(writeStarterSkipped(true, undefined)).toBe(true);
    expect(readStarterSkipped(null)).toBe(false);
    expect(writeStarterSkipped(false, null)).toBe(false);
    expect(readStarterSkipped(undefined)).toBe(true);
    expect(writeStarterCollapsed(true, null)).toBe(false);
    expect(readStarterCollapsed()).toBe(false);
  });

  it("localStorage 缺失或访问属性抛错时安全降级", () => {
    vi.stubGlobal("localStorage", undefined);
    expect(getStarterStorage()).toBeNull();
    Object.defineProperty(globalThis, "localStorage", {
      configurable: true,
      get() { throw new Error("access denied"); },
    });
    expect(getStarterStorage()).toBeNull();
    expect(readStarterSkipped()).toBe(false);
    expect(writeStarterCollapsed(true)).toBe(false);
  });
});
