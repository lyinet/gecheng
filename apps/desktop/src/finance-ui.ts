import type { CommandResult, SimBridge, SimCommand, StateFrame } from "@gecheng/shared-protocol";

export const TAX_FIELDS = ["tax_r", "tax_c", "tax_i"] as const;
export const BUDGET_FIELDS = ["budget_power", "budget_water"] as const;
export type FinanceField = typeof TAX_FIELDS[number] | typeof BUDGET_FIELDS[number];

export function financeCommand(field: FinanceField, value: number): SimCommand {
  switch (field) {
    case "tax_r": return { type: "SetTaxRates", r: value, c: null, i: null };
    case "tax_c": return { type: "SetTaxRates", r: null, c: value, i: null };
    case "tax_i": return { type: "SetTaxRates", r: null, c: null, i: value };
    case "budget_power": return { type: "SetBudget", power: value, water: null };
    case "budget_water": return { type: "SetBudget", power: null, water: value };
  }
}

interface SliderEdit {
  pending?: { value: number };
  confirmed?: { value: number; seq: number };
  error?: string;
}

export interface AidOffer {
  status: "open" | "dismissed" | "pending" | "accepted";
  error?: string;
}

export interface FinanceView {
  cityEpoch?: number;
  edits: Partial<Record<FinanceField, SliderEdit>>;
  aid: AidOffer | null;
}

export const EMPTY_FINANCE: FinanceView = { edits: {}, aid: null };

function failureMessage(result: CommandResult | null): string {
  if (result?.error?.type === "InvalidArgument" && result.error.message) return result.error.message;
  return result ? "操作未生效，请重试。" : "未能连接模拟服务，请重试。";
}

/** 只保存交互状态，资格和收支均来自内核。关闭抽屉不会丢弃在途请求。 */
export function createFinanceController(bridge: Pick<SimBridge, "dispatch">, publish: (view: FinanceView) => void) {
  let view = EMPTY_FINANCE;
  let seq = 0;

  function update(change: Partial<FinanceView>) {
    view = { ...view, ...change };
    publish(view);
  }

  function sync(source: Pick<StateFrame, "city_epoch" | "state_seq" | "hud">) {
    const { city_epoch, state_seq, hud } = source;
    const previous = city_epoch === view.cityEpoch ? view : EMPTY_FINANCE;
    seq = state_seq;
    const aid: AidOffer | null = hud.emergency_aid_available && !hud.emergency_aid_claimed
      ? previous.aid ?? { status: "open" }
      : null;

    // HTTP 回执可以先于轮询帧。只在 HUD 追上回执后移交显示，期间保留新的拖动。
    let edits = previous.edits;
    for (const field of [...TAX_FIELDS, ...BUDGET_FIELDS]) {
      const edit = edits[field];
      if (edit?.confirmed && edit.confirmed.seq <= seq) {
        edits = { ...edits, [field]: { ...edit, confirmed: undefined } };
      }
    }
    if (city_epoch !== view.cityEpoch || edits !== view.edits || aid !== view.aid) {
      update({ cityEpoch: city_epoch, edits, aid });
    }
  }

  async function change(field: FinanceField, value: number) {
    // 每次拖动有独立的对象标识，即使 A → B → A 也能过滤迟到的回执。
    const epoch = view.cityEpoch;
    const pending = { value };
    const confirmed = view.edits[field]?.confirmed;
    update({ edits: { ...view.edits, [field]: { pending, confirmed } } });
    const result = await bridge.dispatch(financeCommand(field, value)).catch(() => null);
    const current = view.edits[field];
    if (view.cityEpoch !== epoch || !current?.pending) return;

    const success = result?.ok && result.city_epoch === epoch;
    // HUD 序号相等时已包含本次结果，同值成功也无需等待或留下覆盖值。
    const ahead = success && result.state_seq > seq ? { value, seq: result.state_seq } : undefined;
    let edit: SliderEdit;
    if (current.pending !== pending) {
      // 新请求仍在途时，先到的旧成功只能作为拒绝后的回退值，不能改变拖动值。
      if (!ahead || (current.confirmed && current.confirmed.seq >= ahead.seq)) return;
      edit = { ...current, confirmed: ahead };
    } else if (success) {
      edit = { confirmed: ahead };
    } else {
      edit = { confirmed: current.confirmed, error: failureMessage(result) };
    }
    update({ edits: { ...view.edits, [field]: edit } });
  }

  function dismissAid() {
    if (view.aid?.status === "open") update({ aid: { status: "dismissed" } });
  }

  function openAid() {
    if (view.aid?.status === "dismissed") update({ aid: { status: "open" } });
  }

  async function acceptAid() {
    if (view.aid?.status !== "open") return;
    const pending: AidOffer = { status: "pending" };
    update({ aid: pending });
    const result = await bridge.dispatch({ type: "AcceptEmergencyAid" }).catch(() => null);
    if (view.aid !== pending) return;
    // 领取回执与 HUD 可能先后到达，旧 HUD 不能重新开放领取入口。
    update({
      aid: result?.ok && result.city_epoch === view.cityEpoch
        ? { status: "accepted" }
        : { status: "open", error: failureMessage(result) },
    });
  }

  function dispose() {
    view = EMPTY_FINANCE;
  }

  return { sync, change, dismissAid, openAid, acceptAid, dispose };
}
