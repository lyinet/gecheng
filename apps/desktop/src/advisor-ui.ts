import type {
  AdvisorActionCard,
  AdvisorDiagnosis,
  AdvisorDraft,
  AdvisorDraftChange,
  AdvisorDraftField,
  AdvisorDraftResult,
  AdvisorDraftStatus,
  AdvisorFinanceActions,
  AdvisorQueryKind,
  AdvisorResponse,
  CommandErrorCode,
  SimBridge,
} from "@gecheng/shared-protocol";
import type { LobbyMode } from "./LaunchLobby";
import { POPULATION_MILESTONES } from "./milestones-ui";

export function shouldShowAdvisor(milestoneMask: number, lobbyMode: LobbyMode | null): boolean {
  return lobbyMode === null && (milestoneMask & POPULATION_MILESTONES[0].bit) !== 0;
}

export const ADVISOR_QUESTIONS = [
  { query: "diagnose_bottleneck", label: "排查当前最大经营瓶颈" },
  { query: "optimize_finances", label: "优化税率与收支" },
  { query: "recommend_expansion", label: "推荐扩建位置" },
] as const satisfies ReadonlyArray<{ query: AdvisorQueryKind; label: string }>;

export const ADVISOR_STATUS_LABELS: Record<AdvisorDraftStatus, string> = {
  pending: "待确认",
  applied: "已执行",
  ignored: "已忽略",
  expired: "已过期",
  invalid: "已失效",
};

const FIELD_LABELS: Record<AdvisorDraftField, string> = {
  tax_r: "住宅税率",
  tax_c: "商业税率",
  tax_i: "工业税率",
  budget_power: "电力拨款",
  budget_water: "供水拨款",
};

export function formatAdvisorChange({ field, before, after }: AdvisorDraftChange) {
  return { label: FIELD_LABELS[field], value: `${before}% → ${after}%` };
}

interface DraftView extends Pick<AdvisorDraft, "draft_id" | "status" | "expires_at_tick"> {
  changes?: AdvisorDraftChange[];
  error?: string;
}

export interface AdvisorCard {
  itemIndex: number;
  ruleId: string;
  action: AdvisorActionCard;
  draft?: DraftView;
}

function sameTargets(a: AdvisorFinanceActions, b: AdvisorFinanceActions): boolean {
  return a.taxes?.residential === b.taxes?.residential &&
    a.taxes?.commercial === b.taxes?.commercial &&
    a.taxes?.industrial === b.taxes?.industrial &&
    a.budget?.power === b.budget?.power &&
    a.budget?.water === b.budget?.water;
}

/** 只计有动作的诊断项。同一规则和目标可重复出现，每份草案按返回顺序只配一次。 */
export function advisorCards({ city_epoch, diagnosis, drafts }: AdvisorResponse): AdvisorCard[] {
  const cards: AdvisorCard[] = [];
  const used = new Set<number>();
  for (const [itemIndex, { rule_id, action }] of diagnosis.items.entries()) {
    if (!action) continue;
    const patch = action.patch;
    const draft = patch.type === "AdjustFinances"
      ? drafts.find((entry) => entry.city_epoch === city_epoch && entry.rule_id === rule_id &&
          !used.has(entry.draft_id) && sameTargets(entry.actions, patch))
      : undefined;
    if (draft) used.add(draft.draft_id);
    cards.push({ itemIndex, ruleId: rule_id, action, draft });
    if (cards.length === 3) break;
  }
  return cards;
}

export function advisorDraftStatus(draft: DraftView, tick: number): AdvisorDraftStatus {
  return draft.status === "pending" && tick >= draft.expires_at_tick ? "expired" : draft.status;
}

function rejectionReason(error: CommandErrorCode): string {
  switch (error.type) {
    case "InvalidArgument":
    case "InternalError": return error.message || error.type;
    case "UnsupportedInVersion": return `当前版本不支持${error.feature}`;
    case "InsufficientFunds": return "国库余额不足";
    case "Bankrupt": return "城市已破产";
    case "TooManyTiles": return `地块数超过上限（${error.count} / ${error.max}）`;
    case "IntegerOverflow": return "数值溢出";
    case "UnsafeIntegerRange": return "数值超出安全整数范围";
  }
}

export function advisorDraftOutcome(result: AdvisorDraftResult): Pick<DraftView, "status" | "error"> {
  switch (result.type) {
    case "Applied": return { status: "applied" };
    case "Ignored": return { status: "ignored" };
    case "Rejected": return { status: result.status };
    case "CommandRejected": return { status: "pending", error: `内核拒绝执行：${rejectionReason(result.error)}` };
  }
}

export interface AdvisorView {
  diagnosis?: AdvisorDiagnosis;
  cards: AdvisorCard[];
  /** 数字表示正在确认或忽略的草案 ID。 */
  busy: "diagnose" | "preview" | number | null;
  error?: string;
}

export const EMPTY_ADVISOR: AdvisorView = { cards: [], busy: null };
export type AdvisorDecision = "apply" | "ignore";

type AdvisorBridge = Pick<SimBridge,
  "advisorDiagnose" | "advisorPreviewDraft" | "advisorApplyDraft" | "advisorIgnoreDraft"
>;

/** 关闭抽屉保留同城回答。每次请求捕获自己的视图，切城或重新预览后丢弃迟到的回执。 */
export function createAdvisorController(
  bridge: AdvisorBridge,
  publish: (view: AdvisorView) => void,
  clearHighlight?: () => void,
) {
  let view = EMPTY_ADVISOR;

  function update(next: AdvisorView) {
    view = next;
    publish(next);
    return next;
  }

  // 从诊断或提交直接进入预览，避免在最新改动前值返回前重新开放操作。
  async function previewPending(next: AdvisorView) {
    if (!next.cards.some(({ draft }) => draft?.status === "pending")) {
      if (next !== view) update(next);
      return;
    }
    const request = update({ ...next, busy: "preview" });
    const cards = await Promise.all(request.cards.map(async (card) => {
      const { draft } = card;
      if (draft?.status !== "pending") return card;
      try {
        const preview = await bridge.advisorPreviewDraft(draft.draft_id);
        if (preview.draft_id === draft.draft_id) {
          return { ...card, draft: { ...draft, ...preview } };
        }
      } catch {
        // 单张预览失败时保留其余卡片，禁止用旧值确认。
      }
      return { ...card, draft: { ...draft, changes: undefined } };
    }));
    if (view === request) update({ ...request, cards, busy: null });
  }

  async function refresh() {
    // 重新打开时若仍在诊断或提交，由在途请求完成后统一刷新。
    if (view.busy === "diagnose" || typeof view.busy === "number") return;
    await previewPending(view);
  }

  async function diagnose(query: AdvisorQueryKind, cityEpoch: number | null) {
    if (view.busy !== null || cityEpoch === null) return;
    // 只有真正开始新诊断才撤下上次回答的高亮。刷新财政预览仍保留定位。
    clearHighlight?.();
    const request = update({ ...EMPTY_ADVISOR, busy: "diagnose" });
    try {
      const response = await bridge.advisorDiagnose(query);
      if (view !== request) return;
      if (response.city_epoch !== cityEpoch) {
        update({ ...EMPTY_ADVISOR, error: "城市已切换，请重新提问。" });
        return;
      }
      await previewPending({ diagnosis: response.diagnosis, cards: advisorCards(response), busy: null });
    } catch {
      if (view === request) update({ ...EMPTY_ADVISOR, error: "诊断失败，请重新提问。" });
    }
  }

  async function decide(draftId: number, decision: AdvisorDecision) {
    const card = view.cards.find(({ draft }) => draft?.draft_id === draftId);
    const draft = card?.draft;
    if (view.busy !== null || draft?.status !== "pending" || !draft.changes?.length) return;
    const request = update({ ...view, busy: draftId });
    let outcome: Pick<DraftView, "status" | "error">;
    try {
      const result = decision === "apply"
        ? await bridge.advisorApplyDraft(draftId)
        : await bridge.advisorIgnoreDraft(draftId);
      outcome = advisorDraftOutcome(result);
    } catch {
      outcome = { status: "pending", error: "未收到操作结果，请核对草案状态。" };
    }
    if (view !== request) return;
    const cards = request.cards.map((item) => item === card
      ? { ...item, draft: { ...draft, status: outcome.status, error: outcome.error } }
      : item);
    await previewPending({ ...request, cards, busy: null });
  }

  return {
    diagnose, refresh, decide,
    reset() {
      clearHighlight?.();
      update(EMPTY_ADVISOR);
    },
    dispose() {
      clearHighlight?.();
      view = EMPTY_ADVISOR;
    },
  };
}
