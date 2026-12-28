import { useEffect, useRef, useSyncExternalStore } from "react";
import type { SaveSlotInfo } from "@gecheng/shared-protocol";
import { lobbyContinueAction, type LobbyUiController } from "./lobby-ui";
import { formatSaveSlotStatus, formatSaveSlotTime } from "./save-slots-ui";

export type LobbyMode = "launch" | "return" | "confirm";

interface LaunchLobbyProps {
  mode: LobbyMode;
  controller: LobbyUiController | null;
  currentCityName: string;
  hasUnsavedProgress: boolean;
  onReturn: () => void;
  onResume: () => void;
}

function LobbySlots({ title, slots, onLoad }: {
  title: string;
  slots: SaveSlotInfo[];
  onLoad: (slot: string) => void;
}) {
  return (
    <section className="save-slots-section">
      <h3>{title}</h3>
      <div className="save-slots-list">
        {!slots.length && <p className="save-slots-empty">暂无{title}</p>}
        {slots.map((info) => (
          <article key={info.slot} className="save-slot-card">
            <div className="save-slot-card-heading">
              <strong>{info.slot}</strong>
              <span className={`save-slot-status save-slot-status-${info.status}`}>
                {formatSaveSlotStatus(info.status)}
              </span>
            </div>
            <p className="save-slot-card-meta">
              Tick {info.tick ?? "-"} · {formatSaveSlotTime(info.saved_at_unix_ms)}
            </p>
            <button
              type="button"
              className="hud-action-button"
              data-testid={`btn-lobby-load-${info.slot}`}
              disabled={info.status === "empty"}
              onClick={() => onLoad(info.slot)}
            >
              读取
            </button>
          </article>
        ))}
      </div>
    </section>
  );
}

function LobbyMenu({ controller, currentCityName, hasUnsavedProgress, onResume }: {
  controller: LobbyUiController;
  currentCityName: string | null;
  hasUnsavedProgress: boolean;
  onResume: () => void;
}) {
  const state = useSyncExternalStore(controller.subscribe, controller.getSnapshot);
  const { busy, view, recentSave, slots } = state;
  const action = lobbyContinueAction({
    hasCurrentCity: currentCityName !== null,
    hasUnsavedProgress,
    hasRecentSave: recentSave !== null,
  });
  const summary = action === "resume" ? currentCityName : recentSave
    ? `${recentSave.slot} · Tick ${recentSave.tick ?? "-"} · ${formatSaveSlotTime(recentSave.saved_at_unix_ms)}`
    : "暂无可继续的存档";
  const fallback = state.loadFailure?.fallback;
  const load = (slot: string) => void controller.loadSlot(slot);
  return (
    <fieldset className="lobby-menu" disabled={busy} aria-busy={busy}>
      <button
        type="button"
        className="hud-action-button lobby-primary"
        data-testid="btn-lobby-continue"
        disabled={action === "disabled"}
        onClick={() => {
          if (action === "resume") onResume();
          else if (action === "load") void controller.continueRecent();
        }}
      >
        继续最近城市
      </button>
      <p className="lobby-summary" role="status">
        {busy ? "正在载入…" : summary}
      </p>
      <div className="lobby-actions">
        <button
          type="button"
          className="hud-action-button"
          data-testid="btn-lobby-new"
          aria-expanded={view === "new"}
          onClick={() => controller.setView(view === "new" ? "main" : "new")}
        >
          新建城市
        </button>
        <button
          type="button"
          className="hud-action-button"
          data-testid="btn-lobby-slots"
          aria-expanded={view === "slots"}
          onClick={() => controller.setView(view === "slots" ? "main" : "slots")}
        >
          读取存档
        </button>
      </div>
      {state.error && (
        <div className="save-slots-error" role="alert">
          {state.error}
          {fallback && (
            <>
              <span>{fallback.slot} · Tick {fallback.tick} · {formatSaveSlotTime(fallback.saved_at_unix_ms)}</span>
              <button type="button" className="hud-action-button" data-testid="btn-lobby-fallback"
                onClick={() => void controller.loadFallback()}>
                恢复最近自动存档
              </button>
            </>
          )}
        </div>
      )}
      {view === "new" && (
        <form className="lobby-create" onSubmit={(event) => {
          event.preventDefault();
          void controller.startNewCity();
        }}>
          <label htmlFor="lobby-city-name">城市名 <span>最多 16 个字符，留空使用「格城」</span></label>
          <input
            id="lobby-city-name"
            data-testid="lobby-city-name"
            placeholder="格城"
            value={state.cityName}
            onChange={(event) => controller.setCityName(event.target.value)}
          />
          <div className="lobby-actions" role="group" aria-label="预设地图">
            {state.presets.map(({ id, name }) => (
              <button
                key={id}
                type="button"
                className="hud-action-button lobby-map"
                data-testid={`lobby-map-${id}`}
                aria-pressed={id === state.selectedMapId}
                onClick={() => controller.selectMap(id)}
              >
                <svg viewBox="0 0 180 54" preserveAspectRatio="none" aria-hidden="true">
                  <rect width="180" height="54" fill="#bce4d2" />
                  {id === "coastal_plain" ? (
                    <path d="M0 47 Q50 22 88 32 T160 0 H180 V54 H0Z" fill="#7dc6ec" stroke="#fff3cb" strokeWidth="5" />
                  ) : (
                    <>
                      <path d="M0 0 H65 L37 21 L0 31Z M180 54 H109 L138 34 L180 23Z" fill="#79bea3" />
                      <path d="M37 60 C48 29 139 49 88 19 Q73 7 137 -5" fill="none" stroke="#5eb1e3" strokeWidth="10" />
                    </>
                  )}
                </svg>
                {name}
              </button>
            ))}
          </div>
          <button type="submit" className="hud-action-button lobby-primary" data-testid="btn-lobby-create">
            创建城市
          </button>
        </form>
      )}
      {view === "slots" && slots && (
        <div className="lobby-slots">
          <LobbySlots title="手动存档" slots={slots.manual_slots} onLoad={load} />
          <LobbySlots title="自动存档" slots={slots.autosaves} onLoad={load} />
        </div>
      )}
    </fieldset>
  );
}

export function LaunchLobby({
  mode, controller, currentCityName, hasUnsavedProgress, onReturn, onResume,
}: LaunchLobbyProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const confirming = mode === "confirm";
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    dialog.showModal();
    return () => dialog.close();
  }, []);

  return (
    <dialog
      ref={ref}
      className={confirming ? "lobby-confirm" : "launch-lobby"}
      data-testid={confirming ? "lobby-return-confirm" : "launch-lobby"}
      aria-labelledby="lobby-title"
      onCancel={(event) => {
        event.preventDefault();
        if (confirming) onResume();
      }}
    >
      <div className="lobby-panel">
        {confirming ? (
          <>
            <h2 id="lobby-title">返回大厅？</h2>
            <p>返回大厅会保留当前城市。新建城市或读取存档会丢失未保存的进度。有存档时，「继续最近城市」会读取最近存档。</p>
            <div className="lobby-actions">
              <button type="button" className="hud-action-button" data-testid="btn-lobby-return-cancel"
                onClick={onResume}>取消</button>
              <button type="button" className="hud-action-button lobby-primary" data-testid="btn-lobby-return-confirm"
                onClick={onReturn}>返回大厅</button>
            </div>
          </>
        ) : (
          <>
            <h1 id="lobby-title"><span className="hud-brand-dot" />格城</h1>
            {controller ? (
              <LobbyMenu
                controller={controller}
                currentCityName={mode === "return" ? currentCityName : null}
                hasUnsavedProgress={hasUnsavedProgress}
                onResume={onResume}
              />
            ) : <p role="status">正在载入…</p>}
          </>
        )}
      </div>
    </dialog>
  );
}
