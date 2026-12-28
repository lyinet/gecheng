import { formatPopulation } from "@gecheng/renderer";
import type { HudSnapshot, TileSnapshot } from "@gecheng/shared-protocol";
import { POPULATION_MILESTONES } from "./milestones-ui";

export const STARTER_STEP_IDS = ["road", "utilities", "zones", "population", "profit"] as const;
export type StarterStepId = (typeof STARTER_STEP_IDS)[number];
export const STARTER_STEP_LABELS: Record<StarterStepId, string> = {
  road: "铺路",
  utilities: "建电站与水塔",
  zones: "划 R / C / I",
  population: "人口破 100",
  profit: "首次月度盈利",
};

export type StarterChecklistProgress = Record<StarterStepId, boolean>;
export type StarterChecklistState = {
  cityEpoch: number | null;
  progress: StarterChecklistProgress;
};

type StarterHud = Pick<HudSnapshot, "population"> & Partial<Pick<HudSnapshot, "monthly_records">>;

const EMPTY_PROGRESS: StarterChecklistProgress = {
  road: false,
  utilities: false,
  zones: false,
  population: false,
  profit: false,
};

export function createStarterChecklistState(): StarterChecklistState {
  return { cityEpoch: null, progress: { ...EMPTY_PROGRESS } };
}

/** tiles 传入本城完整缓存的 values()，同一步的多个条件在一次观测中判定。 */
export function advanceStarterChecklist(
  previous: StarterChecklistProgress,
  hud: StarterHud,
  tiles: Iterable<TileSnapshot>,
): StarterChecklistProgress {
  const next = {
    ...previous,
    population: previous.population || hud.population > 100,
    profit: previous.profit || (hud.monthly_records ?? []).some((record) => record.net_cents > 0),
  };
  if (next.road && next.utilities && next.zones) return next;

  let power = false;
  let water = false;
  let residential = false;
  let commercial = false;
  let industrial = false;
  for (const tile of tiles) {
    const defId = tile.def_id ?? "";
    next.road ||= tile.occupancy === "road" || defId === "road_basic";
    if (!next.utilities) {
      power ||= defId === "power_coal_s";
      water ||= defId === "water_tower_s";
      next.utilities = power && water;
    }
    if (!next.zones) {
      residential ||= tile.zone === "residential" || defId.startsWith("res_lv");
      commercial ||= tile.zone === "commercial" || defId.startsWith("com_lv");
      industrial ||= tile.zone === "industrial" || defId.startsWith("ind_lv");
      next.zones = residential && commercial && industrial;
    }
    if (next.road && next.utilities && next.zones) break;
  }
  return next;
}

export function updateStarterChecklist(
  state: StarterChecklistState,
  cityEpoch: number,
  hud: StarterHud,
  tiles: Iterable<TileSnapshot>,
): StarterChecklistState {
  const previous = state.cityEpoch === cityEpoch ? state.progress : EMPTY_PROGRESS;
  return { cityEpoch, progress: advanceStarterChecklist(previous, hud, tiles) };
}

export function isStarterChecklistComplete(progress: StarterChecklistProgress): boolean {
  return STARTER_STEP_IDS.every((id) => progress[id]);
}

export function formatStarterMilestone(milestoneMask: number, population: number): string {
  const next = POPULATION_MILESTONES.find(({ bit }) => (milestoneMask & bit) === 0);
  if (!next) return "全部人口里程碑已达成 · 算力都市";
  const remaining = next.population - population;
  const progress = remaining > 0 ? `还差 ${formatPopulation(remaining)}` : "等待月结";
  return [
    `下一里程碑 ${next.id} · 人口 ${formatPopulation(next.population)}`,
    `当前人口 ${formatPopulation(population)} · ${progress}`,
    next.reward,
  ].join("\n");
}

export function countCompletedStarterSteps(progress: StarterChecklistProgress): number {
  return STARTER_STEP_IDS.filter((id) => progress[id]).length;
}

export type StarterSettingsStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const SKIPPED_KEY = "gecheng.starterChecklist.skipped";
const COLLAPSED_KEY = "gecheng.starterChecklist.collapsed";

export function getStarterStorage(): StarterSettingsStorage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

function readFlag(key: string, storage: StarterSettingsStorage | null = getStarterStorage()): boolean {
  try {
    return storage?.getItem(key) === "1";
  } catch {
    return false;
  }
}

function writeFlag(
  key: string,
  enabled: boolean,
  storage: StarterSettingsStorage | null = getStarterStorage(),
): boolean {
  if (!storage) return false;
  try {
    if (enabled) storage.setItem(key, "1");
    else storage.removeItem(key);
    return true;
  } catch {
    return false;
  }
}

export function readStarterSkipped(storage?: StarterSettingsStorage | null): boolean {
  return readFlag(SKIPPED_KEY, storage);
}

export function writeStarterSkipped(skipped: boolean, storage?: StarterSettingsStorage | null): boolean {
  return writeFlag(SKIPPED_KEY, skipped, storage);
}

export function readStarterCollapsed(storage?: StarterSettingsStorage | null): boolean {
  return readFlag(COLLAPSED_KEY, storage);
}

export function writeStarterCollapsed(collapsed: boolean, storage?: StarterSettingsStorage | null): boolean {
  return writeFlag(COLLAPSED_KEY, collapsed, storage);
}
