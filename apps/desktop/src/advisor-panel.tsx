import type { AdvisorHighlight, AdvisorQueryKind } from "@gecheng/shared-protocol";
import {
  ADVISOR_QUESTIONS,
  ADVISOR_STATUS_LABELS,
  advisorDraftStatus,
  formatAdvisorChange,
  type AdvisorCard,
  type AdvisorDecision,
  type AdvisorView,
} from "./advisor-ui";
import type { FreeQuestionView } from "./advisor-free-question";

interface AdvisorDrawerProps {
  view: AdvisorView;
  tick: number;
  highlightControls?: {
    activeRuleKey: string | null;
    onHighlight: (ruleKey: string, highlight: AdvisorHighlight) => void;
    onClear: () => void;
  };
  onDiagnose: (query: AdvisorQueryKind) => void;
  onDecide: (draftId: number, decision: AdvisorDecision) => void;
  onRefresh: () => void;
  onClose: () => void;
  freeQuestion?: {
    view: FreeQuestionView;
    onInput: (text: string) => void;
    onSubmit: () => void;
  };
}

interface ActionCardProps extends Pick<AdvisorDrawerProps, "tick" | "highlightControls" | "onDecide" | "onRefresh"> {
  card: AdvisorCard;
  ruleKey: string;
  busy: AdvisorView["busy"];
}

export function ClearAdvisorHighlightButton({ onClear }: { onClear: () => void }) {
  return (
    <button type="button" className="hud-action-button" data-testid="advisor-clear-highlight" onClick={onClear}>
      清除高亮
    </button>
  );
}

function ActionCard({ card, ruleKey, busy, tick, highlightControls, onDecide, onRefresh }: ActionCardProps) {
  const { action, draft } = card;
  if (action.patch.type === "HighlightTile") {
    const { highlight } = action.patch;
    const active = !!highlight && highlightControls?.activeRuleKey === ruleKey;
    return (
      <div className="advisor-card" data-testid={`advisor-card-${ruleKey}`}
        data-highlight={active ? highlight?.kind : undefined}>
        <strong>{action.label}</strong>
        <p>{highlight
          ? `${highlight.label} · (${highlight.x}, ${highlight.y}) · ${highlight.width} × ${highlight.height} 格`
          : "缺少高亮位置"}</p>
        {highlightControls && (
          <div className="advisor-actions">
            <button type="button" className="advisor-primary" data-testid={`advisor-highlight-${ruleKey}`}
              aria-pressed={active} disabled={!highlight}
              onClick={() => highlight && highlightControls.onHighlight(ruleKey, highlight)}>
              定位查看
            </button>
            {active && <ClearAdvisorHighlightButton onClear={highlightControls.onClear} />}
          </div>
        )}
      </div>
    );
  }

  const status = draft ? advisorDraftStatus(draft, tick) : "invalid";
  const loading = busy === "preview" && draft?.status === "pending";
  const disabled = busy !== null || status !== "pending" || !draft?.changes?.length;
  return (
    <div className="advisor-card" data-testid={`advisor-card-${ruleKey}`} data-draft-id={draft?.draft_id}>
      <div className="advisor-card-heading">
        <strong>{action.label}</strong>
        <span role="status" className="advisor-status" data-status={status}>
          {busy === draft?.draft_id ? "处理中…" : ADVISOR_STATUS_LABELS[status]}
        </span>
      </div>
      {loading ? <p role="status">正在获取预览…</p> : draft?.changes?.length ? (
        <dl className="advisor-changes" aria-label="改动前 → 改动后">
          {draft.changes.map((change) => {
            const { label, value } = formatAdvisorChange(change);
            return (
              <div key={change.field} data-testid={`advisor-change-${ruleKey}-${change.field}`}>
                <dt>{label}</dt>
                <dd>{value}</dd>
              </div>
            );
          })}
        </dl>
      ) : status === "pending" && (
        <div className="advisor-actions">
          <p role="alert" className="advisor-error">暂时无法预览。</p>
          <button type="button" className="hud-action-button" disabled={busy !== null} onClick={onRefresh}>
            重试预览
          </button>
        </div>
      )}
      {draft?.error && status === "pending" && <p role="alert" className="advisor-error">{draft.error}</p>}
      <div className="advisor-actions">
        <button type="button" className="advisor-primary" data-testid={`advisor-apply-${ruleKey}`}
          disabled={disabled} onClick={() => draft && onDecide(draft.draft_id, "apply")}>
          确认执行
        </button>
        <button type="button" className="hud-action-button" data-testid={`advisor-ignore-${ruleKey}`}
          disabled={disabled} onClick={() => draft && onDecide(draft.draft_id, "ignore")}>
          忽略
        </button>
      </div>
    </div>
  );
}

export function AdvisorDrawer({
  view, tick, highlightControls, onDiagnose, onDecide, onRefresh, onClose, freeQuestion,
}: AdvisorDrawerProps) {
  const { diagnosis, cards, busy, error } = view;
  return (
    <aside className="advisor-drawer" id="advisor-drawer" data-testid="advisor-drawer" aria-label="AI 市政顾问">
      <div className="advisor-drawer-header">
        <h2>AI 市政顾问</h2>
        <span className="advisor-badge" data-testid="advisor-mode-badge">{freeQuestion?.view.badge ?? "本地规则模式"}</span>
        <button type="button" className="hud-action-button" data-testid="advisor-close"
          aria-label="关闭顾问抽屉" onClick={onClose}>
          关闭
        </button>
      </div>
      <div className="advisor-drawer-body" aria-busy={busy !== null}>
        <div className="advisor-questions" role="group" aria-label="快捷问题">
          {ADVISOR_QUESTIONS.map(({ query, label }) => (
            <button key={query} type="button" className="hud-action-button" data-testid={`advisor-query-${query}`}
              data-active={diagnosis?.query === query} disabled={busy !== null} onClick={() => onDiagnose(query)}>
              {label}
            </button>
          ))}
        </div>
        <p className="advisor-hint">配置模型后可自由提问</p>
        {freeQuestion && (
          <form className="advisor-free-question" onSubmit={(event) => {
            event.preventDefault();
            freeQuestion.onSubmit();
          }}>
            <div className="advisor-free-question-controls">
              <input
                data-testid="advisor-free-input"
                aria-label="自由提问"
                type="text"
                value={freeQuestion.view.input}
                disabled={freeQuestion.view.busy}
                onChange={(event) => freeQuestion.onInput(event.target.value)}
              />
              <button
                type="submit"
                className="hud-action-button"
                data-testid="advisor-free-submit"
                disabled={freeQuestion.view.busy}
              >
                {freeQuestion.view.busy ? "正在回答…" : "提问"}
              </button>
            </div>
            {freeQuestion.view.busy && <p role="status">正在回答…</p>}
            {freeQuestion.view.error && <p role="alert" className="advisor-error">{freeQuestion.view.error}</p>}
            {freeQuestion.view.answer !== undefined && (
              <div className="advisor-free-answer" data-testid="advisor-free-answer">
                <p>{freeQuestion.view.question}</p>
                <p>{freeQuestion.view.answer}</p>
              </div>
            )}
          </form>
        )}
        {busy === "diagnose" && <p role="status">正在诊断…</p>}
        {error && <p role="alert" className="advisor-error">{error}</p>}
        {diagnosis && (
          <>
            <p className="advisor-summary" data-testid="advisor-summary" role="status">{diagnosis.summary}</p>
            {diagnosis.items.map((hit, index) => {
              const first = diagnosis.items.findIndex((item) => item.rule_id === hit.rule_id);
              const ruleKey = first === index ? hit.rule_id : `${hit.rule_id}-${index + 1}`;
              const card = cards.find(({ itemIndex }) => itemIndex === index);
              return (
                <section className="advisor-rule" key={ruleKey} data-testid={`advisor-rule-${ruleKey}`}>
                  <h3>{hit.rule_id} · {hit.summary}</h3>
                  <p>{hit.detail}</p>
                  {card && (
                    <ActionCard card={card} ruleKey={ruleKey} busy={busy} tick={tick}
                      highlightControls={highlightControls} onDecide={onDecide} onRefresh={onRefresh} />
                  )}
                </section>
              );
            })}
          </>
        )}
      </div>
    </aside>
  );
}
