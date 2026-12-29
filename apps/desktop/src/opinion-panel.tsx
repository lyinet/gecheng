import type { BuzzIssue } from "../../../packages/shared-protocol/src/generated";
import { policySummaries, type OpinionView } from "./opinion-ui";

export function ActivePolicies({ view, tick }: { view: OpinionView; tick: number }) {
  const policies = policySummaries(view.data?.policies ?? [], tick);
  if (!policies.length) return null;

  return (
    <ul className="hud-policies" data-testid="hud-active-policies" aria-label="生效政策">
      {policies.map(({ id, group, label, amount, months }) => (
        <li key={`${id}-${group}`} data-testid={`hud-policy-${group}`}>
          <span>{label} {amount}</span>
          <span>剩余 {months} 个月</span>
        </li>
      ))}
    </ul>
  );
}

function BuzzHeadlines({ issue }: { issue: BuzzIssue }) {
  return (
    <ol className="opinion-headlines">
      {issue.headlines.map((headline, index) => <li key={index}>{headline}</li>)}
    </ol>
  );
}

export function OpinionDrawer({ view, onClose }: { view: OpinionView; onClose: () => void }) {
  const { data, phase } = view;
  return (
    <aside className="advisor-drawer" id="opinion-drawer" data-testid="opinion-drawer" aria-label="市民舆情">
      <div className="advisor-drawer-header">
        <h2>市民舆情</h2>
        <span className="advisor-badge" data-testid="opinion-mode-badge">本地模式</span>
        <button type="button" className="hud-action-button" data-testid="opinion-close"
          aria-label="关闭市民舆情抽屉" onClick={onClose}>
          关闭
        </button>
      </div>
      <div className="advisor-drawer-body opinion-body" aria-busy={phase === "loading"}>
        {phase === "loading" && !data && <p role="status">正在读取市民热搜…</p>}
        {phase === "error" && <p role="alert">市民热搜刷新失败，请重新打开抽屉。</p>}
        {data && (
          <section data-testid="opinion-current">
            <h3>当期热搜</h3>
            {data.current
              ? <BuzzHeadlines issue={data.current} />
              : <p data-testid="opinion-empty">暂无市民热搜</p>}
          </section>
        )}
        {data && data.history.length > 0 && (
          <section data-testid="opinion-history">
            <h3>往期热搜</h3>
            {data.history.map((issue) => (
              <article key={issue.tick} data-testid={`opinion-issue-${issue.tick}`}>
                <h4>Tick {issue.tick}</h4>
                <BuzzHeadlines issue={issue} />
              </article>
            ))}
          </section>
        )}
      </div>
    </aside>
  );
}
