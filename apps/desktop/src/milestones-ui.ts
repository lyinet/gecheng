/** 位序与内核月结一致。这里只展示补贴，国库和月度净额都以 HUD 为准。 */
export const POPULATION_MILESTONES = [
  { id: "MS1", bit: 1 << 0, population: 100, subsidyCents: 100_000, reward: "解锁「AI 市政顾问入口」" },
  { id: "MS2", bit: 1 << 1, population: 300, subsidyCents: 300_000, reward: "解锁「算力中心」" },
  { id: "MS3", bit: 1 << 2, population: 800, subsidyCents: 500_000, reward: "解锁「AI 自动化工厂」" },
  { id: "MS4", bit: 1 << 3, population: 1_500, subsidyCents: 1_000_000, reward: "城市称号「算力都市」" },
] as const;

export interface MilestoneState {
  cityEpoch: number | null;
  mask: number;
  bannerMask: number;
}

export const EMPTY_MILESTONES: MilestoneState = { cityEpoch: null, mask: 0, bannerMask: 0 };

/** 首次快照、换城和强制读档只建立基线。同城跳帧后的补拉快照也能补报晋级。 */
export function updateMilestones(
  previous: MilestoneState,
  cityEpoch: number,
  mask: number,
  source: "frame" | "snapshot" | "load",
): MilestoneState {
  if (source === "load" || previous.cityEpoch !== cityEpoch) {
    return source === "frame" ? EMPTY_MILESTONES : { cityEpoch, mask, bannerMask: 0 };
  }
  if (previous.mask === mask) return previous;
  const added = mask & ~previous.mask;
  return { cityEpoch, mask, bannerMask: (previous.bannerMask & mask) | added };
}
