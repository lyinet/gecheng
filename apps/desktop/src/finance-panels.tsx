import { useEffect, useRef, useState } from "react";
import {
  FINANCE_EMPTY_MESSAGE,
  FINANCE_TABLE_COLUMNS,
  formatMonthLabel,
  formatSignedCurrencyYuan,
  formatYuan,
  selectRecentMonthlyRecords,
} from "@gecheng/renderer";
import type { HudSnapshot } from "@gecheng/shared-protocol";
import { BUDGET_FIELDS, TAX_FIELDS, type AidOffer, type FinanceField, type FinanceView } from "./finance-ui";

const BANKRUPT_NOTICE = "国库 ≤ ¥0，暂停付费建造。仍可拆除、调整税率和拨款。";

export function FinanceHudAlerts({ hud }: { hud: HudSnapshot | null }) {
  if (!hud?.deficit_warning && !hud?.is_bankrupt) return null;
  return (
    <div className="hud-finance-alerts" role="status">
      {hud.deficit_warning && <span data-testid="hud-deficit-warning">赤字预警</span>}
      {hud.is_bankrupt && <span className="hud-bankrupt" data-testid="hud-bankrupt">已破产</span>}
    </div>
  );
}

export function BankruptBuildNotice({ hud, rejected }: { hud: HudSnapshot | null; rejected: boolean }) {
  if (!hud?.is_bankrupt && !rejected) return null;
  return (
    <div className="bankrupt-build-notice" data-testid="bankrupt-build-notice" role="status">
      {BANKRUPT_NOTICE}
    </div>
  );
}

const LABELS: Record<FinanceField, string> = {
  tax_r: "住宅 R",
  tax_c: "商业 C",
  tax_i: "工业 I",
  budget_power: "电力",
  budget_water: "供水",
};

interface FinanceDrawerProps {
  hud: HudSnapshot;
  view: FinanceView;
  onChange: (field: FinanceField, value: number) => void;
  onOpenAid: () => void;
  onClose: () => void;
}

// React 的 range onChange 会逐次转发 input。只在浏览器确认本次拖动或键盘调整时提交。
export function bindRangeCommit(input: EventTarget & { valueAsNumber: number }, commit: (value: number) => void) {
  const handleChange = () => commit(input.valueAsNumber);
  input.addEventListener("change", handleChange);
  return () => input.removeEventListener("change", handleChange);
}

type SliderProps = Pick<FinanceDrawerProps, "hud" | "view" | "onChange"> & { field: FinanceField };

function FinanceSlider({ field, hud, view, onChange }: SliderProps) {
  const [draft, setDraft] = useState<number>();
  const edit = view.edits[field];
  const committed = edit?.pending?.value ?? edit?.confirmed?.value ?? hud[field];
  const value = draft ?? committed;
  const id = `finance-${field.replace("_", "-")}`;
  return (
    <div className="finance-slider">
      <label htmlFor={id}>{LABELS[field]}</label>
      <input
        type="range"
        id={id}
        data-testid={id}
        min={0}
        max={field.startsWith("tax_") ? 20 : 100}
        step={1}
        value={value}
        aria-valuetext={`${value}%`}
        aria-busy={!!edit?.pending}
        onInput={(event) => {
          const next = event.currentTarget.valueAsNumber;
          setDraft(next === committed ? undefined : next);
        }}
        onBlur={() => setDraft(undefined)}
        onPointerCancel={() => setDraft(undefined)}
        ref={(node) => {
          if (node) return bindRangeCommit(node, (next) => {
            setDraft(undefined);
            onChange(field, next);
          });
        }}
      />
      <output htmlFor={id} data-testid={`${id}-value`}>{value}%</output>
      {edit?.error && draft === undefined && (
        <p role="alert" className="finance-error" data-testid={`${id}-error`}>
          {LABELS[field]}调整失败，已恢复上次确认的值。{edit.error}
        </p>
      )}
    </div>
  );
}

export function FinanceDrawer({ hud, view, onChange, onOpenAid, onClose }: FinanceDrawerProps) {
  function slider(field: FinanceField) {
    return <FinanceSlider key={field} field={field} hud={hud} view={view} onChange={onChange} />;
  }

  return (
    <aside className="finance-drawer" data-testid="finance-drawer" aria-label="财政收支">
      <div className="finance-drawer-header">
        <h2 className="finance-drawer-title">财政收支</h2>
        <button type="button" className="finance-close-button" data-testid="finance-close"
          aria-label="关闭财政抽屉" onClick={onClose}>
          关闭
        </button>
      </div>
      <div className="finance-drawer-body">
        <dl className="finance-summary">
          <div>
            <dt>国库余额</dt>
            <dd data-testid="finance-treasury">{formatYuan(hud.treasury_cents)}</dd>
          </div>
          <div>
            <dt>上月净收支</dt>
            <dd data-testid="finance-last-month-net" data-sign={netSign(hud.last_month_net_cents)}>
              {formatSignedCurrencyYuan(hud.last_month_net_cents)}
            </dd>
          </div>
        </dl>
        {hud.is_bankrupt && (
          <p className="finance-bankrupt-notice" data-testid="finance-bankrupt-notice">{BANKRUPT_NOTICE}</p>
        )}
        {view.aid?.status === "dismissed" && (
          <button type="button" className="finance-primary" data-testid="finance-open-aid" onClick={onOpenAid}>
            查看紧急援助（+¥20,000）
          </button>
        )}
        <fieldset>
          <legend>分类税率 <span>0–20%</span></legend>
          {TAX_FIELDS.map(slider)}
        </fieldset>
        <fieldset>
          <legend>设施拨款 <span>0–100%</span></legend>
          {BUDGET_FIELDS.map(slider)}
          <p className="finance-note">降低拨款会同时减少维护费和可用产能。</p>
        </fieldset>
        <MonthlyReport hud={hud} />
      </div>
    </aside>
  );
}

function netSign(cents: number) {
  return cents > 0 ? "positive" : cents < 0 ? "negative" : "zero";
}

function MonthlyReport({ hud }: { hud: HudSnapshot }) {
  const rows = selectRecentMonthlyRecords(hud.monthly_records);
  return (
    <section className="finance-report">
      <h3>最近 12 个月</h3>
      <p className="finance-note">“道路维护”列合计道路、高压线及城市设施维护费。</p>
      <div className="finance-table-scroll">
        <table className="finance-table" data-testid="finance-table">
          <thead>
            <tr>
              {FINANCE_TABLE_COLUMNS.map((col) => (
                <th key={col.key} scope="col" className={col.key === "month" ? undefined : "finance-num-col"}
                  data-testid={col.testId}>
                  {col.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((record, index) => (
              <tr key={`${record.year}-${record.month}-${index}`} data-testid="finance-row"
                data-year={record.year} data-month={record.month}>
                <td>{formatMonthLabel(record.year, record.month)}</td>
                <td className="finance-num-col">{formatYuan(record.residential_tax_cents)}</td>
                <td className="finance-num-col">{formatYuan(record.commercial_tax_cents)}</td>
                <td className="finance-num-col">{formatYuan(record.industrial_tax_cents)}</td>
                <td className="finance-num-col" data-testid="finance-ai-tax">{formatYuan(record.ai_tax_cents)}</td>
                <td className="finance-num-col">{formatYuan(record.road_upkeep_cents)}</td>
                <td className="finance-num-col finance-net-cell" data-sign={netSign(record.net_cents)}>
                  {formatSignedCurrencyYuan(record.net_cents)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {!rows.length && <div className="finance-empty" data-testid="finance-empty">{FINANCE_EMPTY_MESSAGE}</div>}
    </section>
  );
}

interface AidDialogProps {
  aid: AidOffer | null;
  onAccept: () => void;
  onDismiss: () => void;
}

export function EmergencyAidDialog({ aid, onAccept, onDismiss }: AidDialogProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const open = aid?.status === "open" || aid?.status === "pending";
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog || !open) return;
    dialog.showModal();
    return () => dialog.close();
  }, [open]);

  if (!open) return null;
  const pending = aid.status === "pending";
  return (
    <dialog ref={ref} className="emergency-aid" data-testid="emergency-aid-dialog"
      aria-labelledby="aid-title" aria-describedby="aid-description"
      onKeyDown={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        if (!pending) onDismiss();
      }}>
      <h2 id="aid-title">紧急援助</h2>
      <p id="aid-description">
        每座城市只能领取一次 ¥20,000。选择继续后，仍可在符合条件时从财政抽屉领取。
      </p>
      {aid.error && <p role="alert" className="finance-error" data-testid="emergency-aid-error">{aid.error}</p>}
      <div className="emergency-aid-actions">
        <button type="button" className="finance-close-button" data-testid="emergency-aid-dismiss"
          disabled={pending} onClick={onDismiss}>继续</button>
        <button type="button" className="finance-primary" data-testid="emergency-aid-accept"
          disabled={pending} onClick={onAccept}>
          {pending ? "正在领取…" : "接受紧急援助（+¥20,000）"}
        </button>
      </div>
    </dialog>
  );
}
