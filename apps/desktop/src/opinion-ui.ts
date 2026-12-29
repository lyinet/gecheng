import type { ActivePolicy, BuzzIssue, ProposalStatus } from "../../../packages/shared-protocol/src/generated";

export interface OpinionView {
  data: {
    pending: ProposalStatus["pending"];
    current: BuzzIssue | null;
    history: BuzzIssue[];
    policies: ActivePolicy[];
  } | null;
  phase: "idle" | "loading" | "ready" | "error";
}

export const EMPTY_OPINION_VIEW: OpinionView = { data: null, phase: "idle" };

const REWRITE_DELAYS_MS = [2_000, 5_000, 11_000];

export function createOpinionController(
  readStatus: () => Promise<ProposalStatus>,
  currentEpoch: () => number,
  publish: (view: OpinionView) => void,
) {
  let request = 0;
  let data: OpinionView["data"] = null;
  let dataEpoch: number | undefined;
  let visible = false;
  let lastProposalId: number | undefined;
  let lastBuzzTick: number | undefined;
  let startedAt = 0;
  let timers: ReturnType<typeof setTimeout>[] = [];
  // 首次快照的纪元可能与同步状态的初始值相同（均为 0）。
  let snapshotEpoch: number | undefined;

  function clearTimers() {
    for (const timer of timers) clearTimeout(timer);
    timers = [];
  }

  function invalidate() {
    request += 1;
    clearTimers();
    lastProposalId = undefined;
    lastBuzzTick = undefined;
    dataEpoch = undefined;
    data = null;
  }

  function scheduleRefresh({ pending, current_buzz, city_epoch }: ProposalStatus) {
    if (!visible || (!pending && !current_buzz)) {
      clearTimers();
      return;
    }
    const proposalId = pending?.proposal_id ?? lastProposalId;
    const tick = current_buzz?.tick ?? lastBuzzTick;
    const now = Date.now();
    if (proposalId !== lastProposalId || tick !== lastBuzzTick) {
      clearTimers();
      lastProposalId = proposalId;
      lastBuzzTick = tick;
      startedAt = now;
    }
    if (timers.length) return;

    // 两个面板共用一组补拉。重开时立即读取，只恢复同一批尚未到期的时点。
    const elapsed = now - startedAt;
    for (const delay of REWRITE_DELAYS_MS) {
      if (delay <= elapsed) continue;
      timers.push(setTimeout(() => {
        if (!visible || currentEpoch() !== city_epoch) {
          clearTimers();
          return;
        }
        void refresh();
      }, delay - elapsed));
    }
  }

  async function refresh() {
    const epoch = currentEpoch();
    if (dataEpoch !== undefined && dataEpoch !== epoch) invalidate();
    const id = ++request;
    publish({ data, phase: "loading" });
    let next: ProposalStatus | null;
    try {
      next = await readStatus();
    } catch {
      next = null;
    }
    // 同一纪元内也可能强制读档，或在上次查询完成前重新打开抽屉。
    if (id !== request || epoch !== currentEpoch()) return;
    if (next?.city_epoch !== epoch) {
      publish({ data, phase: "error" });
      return;
    }
    dataEpoch = epoch;
    data = {
      pending: next.pending,
      current: next.current_buzz,
      // 协议按时间升序返回往期，仅在收到新数据时反转一份用于展示。
      history: [...next.buzz_history].reverse(),
      policies: next.active_policies,
    };
    scheduleRefresh(next);
    publish({ data, phase: "ready" });
  }

  return {
    refresh,
    async setVisible(next: boolean) {
      if (visible === next) return;
      visible = next;
      if (visible) await refresh();
      else clearTimers();
    },
    async onFullSnapshot(sameCityResync = false) {
      // 跳号或重同步期间可能漏掉唯一的提案清空帧，快照本身不包含提案。
      const epoch = currentEpoch();
      if (snapshotEpoch === epoch && !sameCityResync) return;
      snapshotEpoch = epoch;
      await refresh();
    },
    reset() {
      visible = false;
      invalidate();
      snapshotEpoch = undefined;
      publish(EMPTY_OPINION_VIEW);
    },
    dispose() {
      visible = false;
      invalidate();
    },
  };
}

const POLICY_LABELS: Record<ActivePolicy["group"], string> = {
  happiness: "满意度",
  tax_income: "税收倍率",
  employment: "就业补贴",
};

export function policySummaries(policies: readonly ActivePolicy[], tick: number) {
  return policies
    .filter((policy) => policy.start_tick <= tick && tick < policy.expires_at_tick)
    .map(({ group, value, expires_at_tick, proposal_id }) => ({
      id: proposal_id,
      group,
      label: POLICY_LABELS[group],
      amount: `${value >= 0 ? "+" : ""}${value}${group === "tax_income" ? "%" : ""}`,
      months: Math.ceil((expires_at_tick - tick) / 300),
    }));
}
