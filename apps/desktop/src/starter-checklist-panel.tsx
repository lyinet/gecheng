import { memo } from "react";
import type { LobbyMode } from "./LaunchLobby";
import {
  STARTER_STEP_IDS,
  STARTER_STEP_LABELS,
  countCompletedStarterSteps,
  formatStarterMilestone,
  isStarterChecklistComplete,
  type StarterChecklistProgress,
} from "./starter-checklist";

export function shouldShowStarterChecklist({ lobbyMode, skipped, cityEpoch, hasHud }: {
  lobbyMode: LobbyMode | null;
  skipped: boolean;
  cityEpoch: number | null;
  hasHud: boolean;
}): boolean {
  return lobbyMode === null && !skipped && cityEpoch !== null && hasHud;
}

interface StarterChecklistPanelProps {
  progress: StarterChecklistProgress;
  population: number;
  milestoneMask: number;
  collapsed: boolean;
  onToggleCollapsed: () => void;
  onSkip: () => void;
}

export const StarterChecklistPanel = memo(function StarterChecklistPanel({
  progress, population, milestoneMask, collapsed, onToggleCollapsed, onSkip,
}: StarterChecklistPanelProps) {
  const complete = isStarterChecklistComplete(progress);
  return (
    <section
      className="starter-checklist"
      data-testid="starter-checklist"
      data-collapsed={collapsed}
      aria-label="起步清单"
    >
      <header>
        <h2>起步清单</h2>
        <span className="starter-progress" aria-live="polite" aria-atomic="true" data-testid="starter-progress">
          {countCompletedStarterSteps(progress)}/{STARTER_STEP_IDS.length}
        </span>
        <button
          type="button"
          data-testid="starter-toggle"
          aria-label={collapsed ? "展开起步清单" : "收起步清单"}
          aria-expanded={!collapsed}
          aria-controls="starter-steps"
          onClick={onToggleCollapsed}
        >
          {collapsed ? "展开" : "收起"}
        </button>
      </header>
      <ol id="starter-steps" hidden={collapsed}>
        {STARTER_STEP_IDS.map((id, index) => {
          const done = progress[id];
          const label = STARTER_STEP_LABELS[id];
          return (
            <li
              key={id}
              data-testid={`starter-step-${index + 1}`}
              data-done={done}
              aria-label={`${label}，${done ? "已完成" : "未完成"}`}
            >
              <span aria-hidden="true">{done ? "✓" : "○"}</span>
              {label}
            </li>
          );
        })}
      </ol>
      {(!collapsed || complete) && (
        <footer>
          {complete && <strong role="status" data-testid="starter-done">起步完成</strong>}
          {!collapsed && <button type="button" data-testid="starter-skip" onClick={onSkip}>跳过</button>}
        </footer>
      )}
      {complete && (
        <p className="starter-milestone" data-testid="starter-milestone">
          {formatStarterMilestone(milestoneMask, population)}
        </p>
      )}
    </section>
  );
});
