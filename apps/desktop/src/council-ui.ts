import type { CommandResult, ProposalEffect, ProposalStatus } from "../../../packages/shared-protocol/src/generated";

export type CouncilChoice = "a" | "b";

export interface CouncilView {
  pending: ProposalStatus["pending"];
  open: boolean;
  submitting: boolean;
  error: string | null;
  notice: string | null;
}

export const EMPTY_COUNCIL_VIEW: CouncilView = {
  pending: null, open: false, submitting: false, error: null, notice: null,
};

function voteError(error: unknown): string {
  if (error && typeof error === "object" && "type" in error) {
    switch (error.type) {
      case "InsufficientFunds":
        return "国库余额不足，表决未生效。";
      case "Bankrupt":
        return "城市已破产，暂时无法表决。";
      case "IntegerOverflow":
      case "UnsafeIntegerRange":
        return "政策数值超出允许范围，表决未生效。";
    }
  }
  const message = error && typeof error === "object" && "message" in error ? error.message : error;
  return typeof message === "string" && message.trim()
    ? `表决未成功：${message}`
    : "表决未成功。";
}

export function createCouncilController(
  resolve: (id: number, choice: CouncilChoice) => Promise<CommandResult>,
  refreshOpinion: () => Promise<void>,
  publish: (view: CouncilView) => void,
) {
  let view = EMPTY_COUNCIL_VIEW;
  let generation = 0;
  let knownId = 0;
  const announced = new Set<number>();
  let timer: ReturnType<typeof setTimeout> | undefined;

  function update(changes: Partial<CouncilView>) {
    view = { ...view, ...changes };
    publish(view);
  }

  function replace(pending: CouncilView["pending"], notice: string | null) {
    clearTimeout(timer);
    update({ ...EMPTY_COUNCIL_VIEW, pending, notice });
    if (notice) timer = setTimeout(() => update({ notice: null }), 3000);
  }

  function onPending(pending: CouncilView["pending"]) {
    const previous = view.pending;
    if (pending && previous && pending.proposal_id === previous.proposal_id) {
      if (pending.topic !== previous.topic
        || pending.option_a !== previous.option_a
        || pending.option_b !== previous.option_b) {
        update({ pending });
      }
      return;
    }
    // 同一城市会话中已离开议会卡的 ID 不再有效，迟到的补拉也不能恢复它。
    if (pending && announced.has(pending.proposal_id)) return;
    knownId = pending?.proposal_id ?? 0;
    if (!pending && !previous) return;
    const ended = previous ? view.error ?? "该提案已结束。" : null;
    if (pending) {
      announced.add(pending.proposal_id);
      replace(pending, ended ? `${ended} 新提案待表决。` : "新提案已送达，点击查看。");
    } else {
      replace(pending, ended);
    }
  }

  function onFrame(id: number | undefined) {
    if (id === undefined || id === knownId) return;
    // 请求尚未返回时，连续多帧也只查一次。表决回执会主动刷新，合并先到的通知。
    knownId = id;
    if (view.submitting) return;
    // 清空帧已确认提案结束，即使随后的政策查询失败也不能继续表决。
    if (id === 0) onPending(null);
    void refreshOpinion();
  }

  async function choose(choice: CouncilChoice) {
    if (!view.open || !view.pending || view.submitting) return;
    const id = view.pending.proposal_id;
    const session = generation;
    // 先写控制器状态，React 下一次渲染前的双击和收起也受此锁保护。
    update({ submitting: true, error: null });
    let error: string | null = null;
    try {
      const result = await resolve(id, choice);
      if (!result.ok) error = voteError(result.error);
    } catch (reason) {
      error = voteError(reason);
    }
    if (session !== generation || view.pending?.proposal_id !== id) return;
    if (error && knownId === id) {
      update({ error });
    } else {
      // 若先到的帧已确认旧提案结束，保留失败提示以及可能的新提案 ID。
      if (knownId === id) knownId = 0;
      replace(null, error);
    }
    await refreshOpinion();
    if (session === generation && view.pending?.proposal_id === id && error) {
      update({ submitting: false });
    }
  }

  function invalidate() {
    generation += 1;
    clearTimeout(timer);
    announced.clear();
    knownId = 0;
    view = EMPTY_COUNCIL_VIEW;
  }

  return {
    onPending,
    onFrame,
    choose,
    open() {
      if (view.pending) update({ open: true });
    },
    defer() {
      if (!view.submitting) update({ open: false, error: null });
    },
    reset() {
      invalidate();
      publish(view);
    },
    dispose: invalidate,
  };
}

export function describeEffects(effects: readonly ProposalEffect[]) {
  const benefits: string[] = [];
  const drawbacks: string[] = [];
  function add(value: number, label: string, unit: string, months?: number) {
    const duration = months === undefined ? "一次性" : `持续 ${months} 个月`;
    const signed = `${value > 0 ? "+" : ""}${value}`;
    const group = value < 0 ? drawbacks : benefits;
    group.push(`${label} ${signed}${unit}（${duration}）`);
  }
  for (const effect of effects) {
    switch (effect.type) {
      case "TreasuryDelta":
        add(effect.amount_yuan, "国库", " 元");
        break;
      case "HappinessTempBonus":
        add(effect.delta, "满意度", "", effect.months);
        break;
      case "TaxIncomeMultiplierPct":
        add(effect.pct_delta, "税收倍率", "%", effect.months);
        break;
      case "EmploymentTempBonus":
        add(effect.jobs_delta, "就业补贴", " 个", effect.months);
        break;
    }
  }
  return { benefits, drawbacks };
}
