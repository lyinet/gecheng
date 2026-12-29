import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { createPortal } from "react-dom";
import type { ProposalEffect } from "../../../packages/shared-protocol/src/generated";
import { describeEffects, type CouncilChoice, type CouncilView } from "./council-ui";

interface CouncilPanelProps {
  view: CouncilView;
  fallbackFocus: RefObject<HTMLButtonElement | null>;
  onOpen: () => void;
  onDefer: () => void;
  onChoose: (choice: CouncilChoice) => void;
}

function EffectList({ title, items }: { title: string; items: string[] }) {
  return (
    <div className="council-effects">
      <strong>{title}</strong>
      {items.length ? (
        <ul>{items.map((item, index) => <li key={index}>{item}</li>)}</ul>
      ) : <span>无</span>}
    </div>
  );
}

// 顶栏可横向滚动，会裁掉其下方的绝对定位元素；提示条挂到 body 并跟随徽标定位。
function CouncilNotice({ text, anchor }: { text: string; anchor: HTMLDivElement }) {
  const noticeRef = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<{ top: number; right: number } | null>(null);
  useLayoutEffect(() => {
    const element = anchor;
    const update = () => {
      const rect = element.getBoundingClientRect();
      const noticeWidth = noticeRef.current?.offsetWidth ?? 0;
      const maxRight = Math.max(8, window.innerWidth - noticeWidth - 8);
      const right = Math.max(8, window.innerWidth - rect.right);
      setPosition({ top: rect.bottom + 10, right: Math.min(right, maxRight) });
    };
    update();
    const bar = element.closest(".hud-bar");
    window.addEventListener("resize", update);
    bar?.addEventListener("scroll", update);
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(update) : null;
    if (bar) {
      observer?.observe(bar);
      for (const child of Array.from(bar.children)) observer?.observe(child);
    }
    return () => {
      window.removeEventListener("resize", update);
      bar?.removeEventListener("scroll", update);
      observer?.disconnect();
    };
  }, [anchor]);
  return createPortal(
    <div ref={noticeRef} role="status" className="council-notice" data-testid="council-notice"
      style={position ?? { visibility: "hidden" }}>{text}</div>,
    document.body,
  );
}

function Option({ choice, text, effects, disabled, onChoose }: {
  choice: CouncilChoice;
  text: string;
  effects: readonly ProposalEffect[];
  disabled: boolean;
  onChoose: CouncilPanelProps["onChoose"];
}) {
  const { benefits, drawbacks } = describeEffects(effects);
  const label = choice.toUpperCase();
  return (
    <section className="council-option" data-testid={`council-option-${choice}`}>
      <h3><span>选项 {label}</span>{text}</h3>
      <EffectList title="利" items={benefits} />
      <EffectList title="弊" items={drawbacks} />
      <button
        type="button"
        data-testid={`council-choose-${choice}`}
        disabled={disabled}
        onClick={() => onChoose(choice)}
      >
        选择 {label}
      </button>
    </section>
  );
}

export function CouncilPanel({ view, fallbackFocus, onOpen, onDefer, onChoose }: CouncilPanelProps) {
  const [container, setContainer] = useState<HTMLDivElement | null>(null);
  const badge = useRef<HTMLButtonElement>(null);
  const card = useRef<HTMLDialogElement>(null);
  const wasOpen = useRef(false);
  const { pending, open, submitting, notice, error } = view;

  useLayoutEffect(() => {
    const dialog = card.current;
    const restoreFocus = wasOpen.current && !open;
    wasOpen.current = open;
    if (restoreFocus) (badge.current ?? fallbackFocus.current)?.focus({ preventScroll: true });
    if (!open || !dialog) return;

    // Chromium 连按 Esc 时可能跳过可取消的 cancel 事件。
    const showCard = () => {
      if (!dialog.isConnected || dialog.open) return;
      dialog.showModal();
      dialog.focus({ preventScroll: true });
    };
    dialog.addEventListener("close", showCard);
    showCard();
    return () => {
      dialog.removeEventListener("close", showCard);
      dialog.close();
    };
  }, [open, fallbackFocus]);

  if (!pending && !notice) return null;
  return (
    <div className="council" ref={setContainer}>
      {pending && (
        <button
          type="button"
          ref={badge}
          className="hud-action-button council-badge"
          data-testid="council-badge"
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={onOpen}
        >
          议会提案
        </button>
      )}
      {notice && container && <CouncilNotice text={notice} anchor={container} />}
      {pending && open && (
        <dialog
          ref={card}
          className="council-card"
          data-testid="council-card"
          aria-labelledby="council-topic"
          tabIndex={-1}
          onCancel={(event) => event.preventDefault()}
          onKeyDown={(event) => {
            event.stopPropagation();
            if (event.key === "Escape") event.preventDefault();
          }}
        >
          <header>
            <span>议会提案</span>
            <h2 id="council-topic">{pending.topic}</h2>
          </header>
          <div className="council-options">
            <Option
              choice="a" text={pending.option_a} effects={pending.effects_a ?? []}
              disabled={submitting} onChoose={onChoose}
            />
            <Option
              choice="b" text={pending.option_b} effects={pending.effects_b ?? []}
              disabled={submitting} onChoose={onChoose}
            />
          </div>
          {error && <p role="alert" className="council-error" data-testid="council-error">{error}</p>}
          <button
            type="button"
            className="council-defer"
            data-testid="council-defer"
            disabled={submitting}
            onClick={onDefer}
          >
            稍后再议
          </button>
        </dialog>
      )}
    </div>
  );
}
