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

export function createOpinionController(
  readStatus: () => Promise<ProposalStatus>,
  currentEpoch: () => number,
  publish: (view: OpinionView) => void,
) {
  let request = 0;
  let data: OpinionView["data"] = null;
  // 首次快照的纪元可能与同步状态的初始值相同（均为 0）。
  let needsSnapshotRefresh = true;

  function invalidate() {
    request += 1;
    data = null;
  }

  async function refresh() {
    const id = ++request;
    const epoch = currentEpoch();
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
    data = {
      pending: next.pending,
      current: next.current_buzz,
      // 协议按时间升序返回往期，仅在收到新数据时反转一份用于展示。
      history: [...next.buzz_history].reverse(),
      policies: next.active_policies,
    };
    publish({ data, phase: "ready" });
  }

  return {
    refresh,
    async onFullSnapshot(sameCityResync = false) {
      // 跳号或重同步期间可能漏掉唯一的提案清空帧，快照本身不包含提案。
      if (!needsSnapshotRefresh && !sameCityResync) return;
      needsSnapshotRefresh = false;
      await refresh();
    },
    reset() {
      invalidate();
      needsSnapshotRefresh = true;
      publish(EMPTY_OPINION_VIEW);
    },
    dispose: invalidate,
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
