import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  type CommandResult,
  type HudSnapshot,
  type SimBridge,
  type StateFrame,
} from "@gecheng/shared-protocol";
import { commandErrorToast, utilityFeedback } from "../../apps/desktop/src/build-tools";
import {
  BankruptBuildNotice,
  bindRangeCommit,
  EmergencyAidDialog,
  FinanceDrawer,
  FinanceHudAlerts,
} from "../../apps/desktop/src/finance-panels";
import { createFinanceController, EMPTY_FINANCE } from "../../apps/desktop/src/finance-ui";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");
const initial = (await new MockSimBridge().getFullSnapshot()).hud;

function receipt(overrides: Partial<CommandResult> = {}): CommandResult {
  return {
    ok: true, command_id: 1, city_epoch: 1, state_seq: 1,
    accepted_tiles: [], rejected_tiles: [], total_cost_cents: 0, error: null,
    ...overrides,
  };
}

function reject(message: string) {
  return receipt({ ok: false, state_seq: 0, error: { type: "InvalidArgument", message } });
}

function deferred() {
  let resolve!: (result: CommandResult) => void;
  const promise = new Promise<CommandResult>((done) => { resolve = done; });
  return { promise, resolve };
}

function setup(overrides: Partial<HudSnapshot> = {}) {
  const dispatch = vi.fn<SimBridge["dispatch"]>().mockResolvedValue(receipt());
  let view = EMPTY_FINANCE;
  let hud = { ...initial, ...overrides };
  const controls = createFinanceController({ dispatch }, (next) => { view = next; });

  function frame(seq: number, change: Partial<HudSnapshot>, epoch = 1) {
    hud = { ...hud, ...change };
    const next: StateFrame = { city_epoch: epoch, state_seq: seq, hud, dirty_tiles: [], overlay_rev: 0 };
    controls.sync(next);
  }
  frame(0, {});

  function drawer(): string {
    return renderToStaticMarkup(createElement(FinanceDrawer, {
      hud, view, onChange: controls.change, onOpenAid: controls.openAid, onClose: vi.fn(),
    }));
  }
  function dialog(): string {
    return renderToStaticMarkup(createElement(EmergencyAidDialog, {
      aid: view.aid, onAccept: controls.acceptAid, onDismiss: controls.dismissAid,
    }));
  }
  return { controls, dispatch, frame, drawer, dialog, view: () => view };
}

describe("财政抽屉和 HUD", () => {
  it("跨年取最新 12 条，冻结输入可用，金额和上月摘要照抄 HUD", () => {
    const records = Array.from({ length: 13 }, (_, index) => ({
      year: index === 12 ? 2 : 1, month: index % 12 + 1,
      residential_tax_cents: 12300, commercial_tax_cents: 4500, industrial_tax_cents: 6700,
      ai_tax_cents: 0, road_upkeep_cents: 800, net_cents: 99900,
    }));
    Object.freeze(records);
    const html = setup({ monthly_records: records, treasury_cents: -123400, last_month_net_cents: -78900 }).drawer();
    const months = Array.from(html.matchAll(/data-testid="finance-row" data-year="(\d+)" data-month="(\d+)"/g),
      ([, year, month]) => [Number(year), Number(month)]);
    expect(months).toEqual(records.slice(-12).reverse().map(({ year, month }) => [year, month]));
    expect(html).toContain('data-testid="finance-treasury">-¥1,234');
    expect(html).toContain('data-testid="finance-last-month-net" data-sign="negative">-¥789');
    expect(html).toContain('data-sign="positive">+¥999');
    expect(html).toContain("高压线及城市设施维护费");
    expect(html).not.toContain("finance-empty");
  });

  it("首月保留七列表头并显示空状态", () => {
    const html = setup().drawer();
    expect(html).toContain('data-testid="finance-empty">还没有月结记录');
    expect(html.match(/<th /g)).toHaveLength(7);
    expect(html).toContain('data-testid="finance-col-ai-tax">AI 附加税');
    expect(html).not.toContain("finance-row");
  });

  it.each([
    [false, false], [true, false], [false, true], [true, true],
  ])("预警 %s、破产 %s 独立于余额和上月收支", (warning, bankrupt) => {
    const hud = {
      ...initial, treasury_cents: bankrupt ? 5000000 : -1000000, last_month_net_cents: warning ? 200 : -99999,
      deficit_warning: warning, is_bankrupt: bankrupt,
    };
    const alerts: string = renderToStaticMarkup(createElement(FinanceHudAlerts, { hud }));
    expect(alerts.includes("hud-deficit-warning")).toBe(warning);
    expect(alerts.includes("hud-bankrupt")).toBe(bankrupt);
    expect(setup(hud).drawer().includes("finance-bankrupt-notice")).toBe(bankrupt);
    const notice: string = renderToStaticMarkup(createElement(BankruptBuildNotice, { hud, rejected: false }));
    expect(notice.includes("bankrupt-build-notice")).toBe(bankrupt);
  });

  it("收到 Bankrupt 时保留原 toast，HUD 尚未破产也能看到自救提示", () => {
    const result = receipt({ ok: false, error: { type: "Bankrupt" } });
    const toast = commandErrorToast(result);
    expect(toast).toEqual({ text: "国库已用完，无法建造", tone: "error", bankrupt: true });
    expect(utilityFeedback("water_tower_s", result)).toEqual(toast);
    expect(utilityFeedback("power_line", result)).toEqual(toast);
    const html: string = renderToStaticMarkup(createElement(BankruptBuildNotice, {
      hud: initial, rejected: toast.bankrupt,
    }));
    expect(html).toContain("国库 ≤ ¥0，暂停付费建造");
    expect(html).toContain("仍可拆除、调整税率和拨款");
    expect(commandErrorToast(reject("无效")).bankrupt).toBe(false);
  });
});

describe("财政滑块", () => {
  it("连续 input 只预览，原生 change 才派发一次，解绑后不再派发", () => {
    const ui = setup();
    const input = Object.assign(new EventTarget(), { valueAsNumber: 100 });
    const unbind = bindRangeCommit(input, (value) => void ui.controls.change("budget_power", value));
    for (let value = 99; value >= 60; value--) {
      input.valueAsNumber = value;
      input.dispatchEvent(new Event("input"));
    }
    expect(ui.dispatch).not.toHaveBeenCalled();
    input.dispatchEvent(new Event("change"));
    expect(ui.dispatch).toHaveBeenCalledExactlyOnceWith({ type: "SetBudget", power: 60, water: null });
    unbind();
    input.dispatchEvent(new Event("change"));
    expect(ui.dispatch).toHaveBeenCalledTimes(1);
  });

  it.each([
    { field: "tax_r", id: "tax-r", max: 20, value: 20, command: { type: "SetTaxRates", r: 20, c: null, i: null } },
    { field: "tax_c", id: "tax-c", max: 20, value: 0, command: { type: "SetTaxRates", r: null, c: 0, i: null } },
    { field: "tax_i", id: "tax-i", max: 20, value: 12, command: { type: "SetTaxRates", r: null, c: null, i: 12 } },
    { field: "budget_power", id: "budget-power", max: 100, value: 60, command: { type: "SetBudget", power: 60, water: null } },
    { field: "budget_water", id: "budget-water", max: 100, value: 0, command: { type: "SetBudget", power: null, water: 0 } },
  ] as const)("破产、暂停时 $field 仍可调，未改项为 null", async ({ field, id, max, value, command }) => {
    const ui = setup({ is_bankrupt: true, speed: "paused", [field]: 7 });
    expect(ui.drawer()).toContain(`data-testid="finance-${id}" min="0" max="${max}" step="1"`);
    expect(ui.drawer()).toContain(`data-testid="finance-${id}-value">7%`);
    const request = ui.controls.change(field, value);
    expect(ui.dispatch).toHaveBeenCalledExactlyOnceWith(command);
    expect(ui.drawer()).toContain('aria-busy="true"');
    await request;
    expect(ui.drawer()).not.toContain('aria-busy="true"');
    expect(ui.drawer()).toContain(`data-testid="finance-${id}-value">${value}%`);
  });

  it("同值成功且序号不变，没有帧也能结束等待并再次提交", async () => {
    const ui = setup({ tax_r: 9 });
    ui.dispatch.mockResolvedValueOnce(receipt({ state_seq: 0 }));
    await ui.controls.change("tax_r", 9);
    expect(ui.view().edits.tax_r?.confirmed).toBeUndefined();
    expect(ui.drawer()).not.toContain('aria-busy="true"');
    expect(ui.drawer()).toContain('data-testid="finance-tax-r-value">9%');
    await ui.controls.change("tax_r", 11);
    expect(ui.drawer()).toContain('data-testid="finance-tax-r-value">11%');
  });

  it("同序号帧先到时，稍后的成功回执不会重新缓存已交付的值", async () => {
    const ui = setup();
    const pending = ui.controls.change("tax_r", 16);
    ui.frame(1, { tax_r: 16 });
    await pending;
    expect(ui.view().edits.tax_r?.confirmed).toBeUndefined();
    expect(ui.drawer()).not.toContain('aria-busy="true"');
    expect(ui.drawer()).toContain('data-testid="finance-tax-r-value">16%');
    ui.frame(2, { tax_r: 5 });
    expect(ui.drawer()).toContain('data-testid="finance-tax-r-value">5%');
  });

  it("拒绝回退到等待期间最新的 HUD，连接错误也能清除等待和重试", async () => {
    const ui = setup({ budget_water: 60 });
    ui.dispatch.mockResolvedValueOnce(reject("拨款超出范围"));
    const pending = ui.controls.change("budget_water", 80);
    ui.frame(1, { budget_water: 45 });
    await pending;
    expect(ui.drawer()).toContain('data-testid="finance-budget-water-value">45%');
    expect(ui.drawer()).toContain("拨款超出范围");
    ui.dispatch.mockRejectedValueOnce(new Error("offline"));
    await ui.controls.change("budget_water", 20);
    expect(ui.drawer()).toContain("未能连接模拟服务");
    expect(ui.drawer()).not.toContain('aria-busy="true"');
    await ui.controls.change("budget_water", 55);
    expect(ui.drawer()).not.toContain("finance-budget-water-error");
  });

  it("快速 A → B → A 时过滤过期成功和拒绝，旧帧追上前保留最新值", async () => {
    const ui = setup();
    const first = deferred();
    const second = deferred();
    ui.dispatch.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise)
      .mockResolvedValueOnce(receipt({ state_seq: 3 }));
    const a = ui.controls.change("tax_r", 10);
    const b = ui.controls.change("tax_r", 11);
    await ui.controls.change("tax_r", 10);
    second.resolve(receipt({ state_seq: 2 }));
    await b;
    first.resolve(reject("旧请求失败"));
    await a;
    ui.frame(2, { tax_r: 11 });
    expect(ui.drawer()).toContain('data-testid="finance-tax-r-value">10%');
    expect(ui.drawer()).not.toContain("旧请求失败");
    ui.frame(3, { tax_r: 10 });
    expect(ui.view().edits.tax_r?.confirmed).toBeUndefined();
    ui.frame(4, { tax_r: 7 });
    expect(ui.drawer()).toContain('data-testid="finance-tax-r-value">7%');
  });

  it("前一次回执和空地块帧先到，不结束新请求，最新拒绝后恢复该帧值", async () => {
    const ui = setup();
    const latest = deferred();
    ui.dispatch.mockResolvedValueOnce(receipt()).mockReturnValueOnce(latest.promise);
    const first = ui.controls.change("budget_power", 65);
    const second = ui.controls.change("budget_power", 55);
    await first;
    ui.frame(1, { budget_power: 65 });
    expect(ui.drawer()).toContain('aria-busy="true"');
    expect(ui.drawer()).toContain('data-testid="finance-budget-power-value">55%');
    latest.resolve(reject("调整未生效"));
    await second;
    expect(ui.drawer()).toContain('data-testid="finance-budget-power-value">65%');
    expect(ui.drawer()).toContain("调整未生效");
  });

  it("轮询帧未到时，前次成功仅用于最新请求被拒后的回退，后续帧仍可更新", async () => {
    const ui = setup();
    const latest = deferred();
    ui.dispatch.mockResolvedValueOnce(receipt()).mockReturnValueOnce(latest.promise);
    const first = ui.controls.change("budget_water", 72);
    const second = ui.controls.change("budget_water", 46);
    await first;
    expect(ui.drawer()).toContain('data-testid="finance-budget-water-value">46%');
    expect(ui.drawer()).toContain('aria-busy="true"');
    latest.resolve(receipt({ ok: false, error: { type: "InvalidArgument", message: "拒绝调整" } }));
    await second;
    expect(ui.drawer()).toContain("拒绝调整");
    expect(ui.drawer()).toContain('data-testid="finance-budget-water-value">72%');
    ui.frame(1, { budget_water: 72 });
    expect(ui.view().edits.budget_water?.confirmed).toBeUndefined();
    ui.frame(2, { budget_water: 81 });
    expect(ui.drawer()).toContain('data-testid="finance-budget-water-value">81%');
  });

  it("不同滑块互不覆盖，帧先于旧回执时优先采用更新的 HUD", async () => {
    const ui = setup();
    const old = deferred();
    ui.dispatch.mockReturnValueOnce(old.promise);
    const pending = ui.controls.change("budget_power", 50);
    await ui.controls.change("tax_i", 14);
    expect(ui.drawer()).toContain('data-testid="finance-budget-power-value">50%');
    expect(ui.drawer()).toContain('data-testid="finance-tax-i-value">14%');
    ui.frame(2, { budget_power: 80, tax_i: 14 });
    old.resolve(receipt());
    await pending;
    expect(ui.drawer()).toContain('data-testid="finance-budget-power-value">80%');
  });

  it("回执先到、下一次被拒时仍保留已确认值，空地块帧追上后交回 HUD", async () => {
    const ui = setup();
    await ui.controls.change("tax_c", 15);
    ui.dispatch.mockResolvedValueOnce(reject("无效"));
    await ui.controls.change("tax_c", 8);
    expect(ui.drawer()).toContain('data-testid="finance-tax-c-value">15%');
    ui.frame(1, { tax_c: 15, budget_power: 42 });
    expect(ui.view().edits.tax_c?.confirmed).toBeUndefined();
    expect(ui.drawer()).toContain('data-testid="finance-budget-power-value">42%');
  });
});

describe("紧急援助", () => {
  it.each([
    [false, false, false], [false, true, false], [true, true, false], [true, false, true],
  ])("可用 %s、已领取 %s 时弹窗显示 %s，抽屉不重复显示入口", (available, claimed, visible) => {
    const ui = setup({
      treasury_cents: available ? 5000000 : -5000000,
      emergency_aid_available: available, emergency_aid_claimed: claimed,
    });
    expect(ui.dialog().includes("emergency-aid-dialog")).toBe(visible);
    expect(ui.drawer()).not.toContain("finance-open-aid");
  });

  it("继续后不随帧重弹，可从抽屉再打开，失去资格后下次可再次自动弹出", () => {
    const ui = setup();
    ui.frame(1, { emergency_aid_available: true });
    expect(ui.dialog()).toContain("接受紧急援助（+¥20,000）");
    expect(ui.dialog()).toContain("emergency-aid-dismiss");
    ui.controls.dismissAid();
    ui.frame(2, { treasury_cents: -1234567 });
    expect(ui.dialog()).toBe("");
    expect(ui.drawer()).toContain("finance-open-aid");
    ui.controls.openAid();
    expect(ui.drawer()).not.toContain("finance-open-aid");
    expect(ui.dialog()).toContain("emergency-aid-dialog");
    ui.controls.dismissAid();
    ui.frame(3, { emergency_aid_available: false });
    ui.controls.openAid();
    expect(ui.dialog()).toBe("");
    expect(ui.drawer()).not.toContain("finance-open-aid");
    ui.frame(4, { emergency_aid_available: true });
    expect(ui.dialog()).toContain("emergency-aid-dialog");
    expect(ui.dispatch).not.toHaveBeenCalled();
  });

  it("暂停时只发一次领取，等待期间禁用，成功立即关闭且旧 HUD 不会再次开放入口", async () => {
    const ui = setup({ emergency_aid_available: true, speed: "paused", treasury_cents: -1234500 });
    const success = deferred();
    ui.dispatch.mockReturnValueOnce(success.promise);
    const request = ui.controls.acceptAid();
    expect(ui.dialog()).toContain('data-testid="emergency-aid-accept" disabled=""');
    expect(ui.drawer()).not.toContain("finance-open-aid");
    ui.controls.dismissAid();
    await ui.controls.acceptAid();
    expect(ui.dispatch).toHaveBeenCalledExactlyOnceWith({ type: "AcceptEmergencyAid" });
    success.resolve(receipt({ state_seq: 2, total_cost_cents: -2000000 }));
    await request;
    expect(ui.dialog()).toBe("");
    expect(ui.drawer()).not.toContain("finance-open-aid");
    ui.frame(1, {});
    ui.controls.openAid();
    await ui.controls.acceptAid();
    expect(ui.dispatch).toHaveBeenCalledTimes(1);
    expect(ui.drawer()).toContain('data-testid="finance-treasury">-¥12,345');
    ui.frame(2, { emergency_aid_claimed: true, emergency_aid_available: false, treasury_cents: 765500 });
    expect(ui.drawer()).toContain('data-testid="finance-treasury">¥7,655');
    expect(ui.drawer()).not.toContain("finance-open-aid");
  });

  it("薄桩同序号成功且无帧时立即关闭，不自行加钱，后续旧资格不重复打开", async () => {
    const mock = new MockSimBridge();
    const ui = setup({ emergency_aid_available: true, treasury_cents: -1500000 });
    ui.dispatch.mockImplementation(mock.dispatch.bind(mock));
    await ui.controls.acceptAid();
    expect(ui.dialog()).toBe("");
    expect(ui.drawer()).toContain('data-testid="finance-treasury">-¥15,000');
    ui.frame(1, {});
    ui.controls.openAid();
    await ui.controls.acceptAid();
    expect(ui.dispatch).toHaveBeenCalledTimes(1);
    expect(ui.drawer()).not.toContain("finance-open-aid");
  });

  it("InvalidArgument 无帧时显示错误，异常也允许重试，已领取帧先到时保持关闭", async () => {
    const ui = setup({ emergency_aid_available: true });
    ui.dispatch.mockResolvedValueOnce(reject("当前无法领取紧急援助"));
    await ui.controls.acceptAid();
    expect(ui.dialog()).toContain('data-testid="emergency-aid-error">当前无法领取紧急援助');
    expect(ui.dialog()).not.toContain("disabled");
    ui.dispatch.mockRejectedValueOnce(new Error("offline"));
    await ui.controls.acceptAid();
    expect(ui.dialog()).toContain("未能连接模拟服务");
    const retry = ui.controls.acceptAid();
    ui.frame(1, { emergency_aid_claimed: true, emergency_aid_available: false });
    expect(ui.dialog()).toBe("");
    await retry;
    expect(ui.dialog()).toBe("");
    expect(ui.drawer()).not.toContain("finance-open-aid");
  });

  it("卸载后迟到的滑块和援助回执不再发布视图", async () => {
    const ui = setup({ emergency_aid_available: true });
    const slider = ui.controls.change("tax_i", 17);
    const aid = ui.controls.acceptAid();
    const lastPublished = ui.view();
    ui.controls.dispose();
    await slider;
    await aid;
    expect(ui.view()).toBe(lastPublished);
  });

  it("切换城市清空滑块和援助请求，旧城回执不能覆盖新城", async () => {
    const ui = setup({ emergency_aid_available: true });
    const oldTax = ui.controls.change("tax_r", 20);
    const oldAid = ui.controls.acceptAid();
    ui.frame(0, { tax_r: 3, emergency_aid_available: true }, 2);
    await oldTax;
    await oldAid;
    expect(ui.drawer()).toContain('data-testid="finance-tax-r-value">3%');
    expect(ui.drawer()).not.toContain("finance-tax-r-error");
    expect(ui.dialog()).toContain("emergency-aid-accept");
    expect(ui.dialog()).not.toContain("disabled");
    expect(ui.dialog()).not.toContain("emergency-aid-error");
  });
});
