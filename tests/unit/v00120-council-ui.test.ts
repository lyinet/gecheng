import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createCouncilController,
  describeEffects,
  EMPTY_COUNCIL_VIEW,
  type CouncilChoice,
} from "../../apps/desktop/src/council-ui";
import {
  createOpinionController,
  EMPTY_OPINION_VIEW,
} from "../../apps/desktop/src/opinion-ui";
import { MockSimBridge } from "../../packages/shared-protocol/src/mock-bridge";

const emptyStatus = {
  city_epoch: 1, pending: null, active_policies: [], current_buzz: null, buzz_history: [],
};

function setup() {
  const bridge = new MockSimBridge({ scenario: "pending_proposal" });
  const readStatus = vi.fn(() => bridge.proposalStatus());
  const resolve = vi.fn((id: number, choice: CouncilChoice) => bridge.proposalResolve(id, choice));
  const state = { epoch: 1, opinion: EMPTY_OPINION_VIEW, card: EMPTY_COUNCIL_VIEW };
  const opinion = createOpinionController(
    readStatus,
    () => state.epoch,
    (view) => {
      state.opinion = view;
      if (view.phase === "ready" && view.data) council.onPending(view.data.pending);
    },
  );
  const publish = vi.fn((view: typeof EMPTY_COUNCIL_VIEW) => { state.card = view; });
  const council = createCouncilController(resolve, () => opinion.refresh(), publish);
  return { state, opinion, council, publish, resolve, readStatus, bridge };
}

describe("议会徽标与二选一提案", () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it("到达只显示徽标和 3 秒提示，同一提案重新查询不延长或重播提示", async () => {
    const { opinion, state, council } = setup();
    await opinion.onFullSnapshot();
    expect(state.card.pending?.topic).toBe("城市庆典");
    expect(state.card.open).toBe(false);
    expect(state.card.notice).toBeTruthy();
    vi.advanceTimersByTime(2999);
    await opinion.refresh();
    expect(state.card.notice).toBeTruthy();
    vi.advanceTimersByTime(1);
    expect(state.card.notice).toBeNull();
    await opinion.refresh();
    expect(state.card.notice).toBeNull();
    council.onPending({ ...state.card.pending!, proposal_id: 2 });
    expect(state.card.notice).toContain("新提案");
    expect(state.card.open).toBe(false);
  });

  it("稍后再议保留徽标，允许重开，不提交也不查询", async () => {
    const { opinion, council, state, resolve, readStatus } = setup();
    await opinion.onFullSnapshot();
    council.open();
    expect(state.card.open).toBe(true);
    council.defer();
    expect(state.card.open).toBe(false);
    expect(state.card.pending?.proposal_id).toBe(1);
    council.open();
    expect(state.card.open).toBe(true);
    expect(resolve).not.toHaveBeenCalled();
    expect(readStatus).toHaveBeenCalledTimes(1);
  });

  it("普通帧无查询，连续到达或清空帧在查询中和查询完成后均去重", async () => {
    const { council, readStatus, state } = setup();
    council.onFrame(undefined);
    council.onFrame(0);
    expect(readStatus).not.toHaveBeenCalled();
    council.onFrame(1);
    council.onFrame(1);
    expect(readStatus).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(0);
    expect(state.card.pending?.proposal_id).toBe(1);
    council.open();
    council.onFrame(1);
    council.onFrame(undefined);
    expect(readStatus).toHaveBeenCalledTimes(1);
    readStatus.mockResolvedValueOnce(emptyStatus);
    council.onFrame(0);
    council.onFrame(0);
    await vi.advanceTimersByTimeAsync(0);
    council.onFrame(0);
    expect(readStatus).toHaveBeenCalledTimes(2);
    expect(state.card.pending).toBeNull();
    expect(state.card.open).toBe(false);
    expect(state.card.notice).toContain("结束");
  });

  it("同城跳号丢失清空帧时，重同步补查后关闭过期提案", async () => {
    const { opinion, council, state, readStatus } = setup();
    await opinion.onFullSnapshot();
    council.open();
    readStatus.mockResolvedValueOnce(emptyStatus);
    await opinion.onFullSnapshot(true);
    expect(readStatus).toHaveBeenCalledTimes(2);
    expect(state.opinion.data?.pending).toBeNull();
    expect(state.card).toMatchObject({ open: false, pending: null });
    expect(state.card.notice).toContain("结束");
  });

  it("按利弊分组，显示正负号、单位及持续月数", () => {
    expect(describeEffects([
      { type: "TreasuryDelta", amount_yuan: -5000 },
      { type: "HappinessTempBonus", delta: 6, months: 3 },
      { type: "TaxIncomeMultiplierPct", pct_delta: -10, months: 2 },
      { type: "EmploymentTempBonus", jobs_delta: 80, months: 1 },
    ])).toEqual({
      benefits: ["满意度 +6（持续 3 个月）", "就业补贴 +80 个（持续 1 个月）"],
      drawbacks: ["国库 -5000 元（一次性）", "税收倍率 -10%（持续 2 个月）"],
    });
  });

  it.each([
    { choice: "a" as const, value: 6, months: 3 },
    { choice: "b" as const, value: -2, months: 2 },
  ])("只提交 ID 和 $choice，成功后立即刷新并替换 Mock 同组政策", async ({ choice, value, months }) => {
    const { opinion, council, state, readStatus, resolve } = setup();
    await opinion.onFullSnapshot();
    expect(state.opinion.data?.policies).toMatchObject([{ group: "happiness", value: 3, proposal_id: 2 }]);
    const pending = state.card.pending!;
    const effects = choice === "a" ? pending.effects_a : pending.effects_b;
    expect(effects).toContainEqual({ type: "HappinessTempBonus", delta: value, months });
    council.open();
    await council.choose(choice);
    expect(resolve.mock.calls).toEqual([[1, choice]]);
    expect(readStatus).toHaveBeenCalledTimes(2);
    expect(state.card).toEqual(EMPTY_COUNCIL_VIEW);
    expect(state.opinion.data?.pending).toBeNull();
    expect(state.opinion.data?.policies).toEqual([{
      group: "happiness", value, start_tick: 300, expires_at_tick: 300 + months * 300, proposal_id: 1,
    }]);
  });

  it("补拉在途时表决成功，旧查询不能覆盖回执后的状态", async () => {
    const { opinion, council, state, readStatus, bridge, publish } = setup();
    // 抽屉保持打开，表决后仍会补拉当期热搜。
    await opinion.setVisible(true);
    const old = await bridge.proposalStatus();
    let release!: (value: typeof old) => void;
    readStatus.mockReturnValueOnce(new Promise<typeof old>((resolve) => { release = resolve; }));
    council.open();
    vi.advanceTimersByTime(2_000);
    expect(readStatus).toHaveBeenCalledTimes(2);
    await council.choose("b");
    expect(state.card).toEqual(EMPTY_COUNCIL_VIEW);
    const voted = state.opinion.data;
    expect(voted?.pending).toBeNull();
    publish.mockClear();
    release(old);
    await vi.advanceTimersByTimeAsync(0);
    expect(state.opinion.data).toBe(voted);
    await vi.advanceTimersByTimeAsync(9_000);
    expect(readStatus).toHaveBeenCalledTimes(5);
    expect(state.card).toEqual(EMPTY_COUNCIL_VIEW);
    expect(publish).not.toHaveBeenCalled();
  });

  it("同步锁阻止重复表决和收起，提前到达的清空帧与回执合并刷新", async () => {
    const { opinion, council, state, readStatus, resolve } = setup();
    await opinion.onFullSnapshot();
    council.open();
    const first = council.choose("a");
    const second = council.choose("b");
    council.defer();
    council.onFrame(0);
    expect(state.card).toMatchObject({ open: true, submitting: true });
    expect(resolve.mock.calls).toEqual([[1, "a"]]);
    expect(readStatus).toHaveBeenCalledTimes(1);
    await Promise.all([first, second]);
    expect(readStatus).toHaveBeenCalledTimes(2);
    expect(state.card).toEqual(EMPTY_COUNCIL_VIEW);
  });

  it("内核拒绝后核对未决状态，保留错误并允许改选", async () => {
    const { opinion, council, state, readStatus, resolve } = setup();
    await opinion.onFullSnapshot();
    resolve.mockResolvedValueOnce({
      ok: false, command_id: 1, city_epoch: 1, state_seq: 0,
      accepted_tiles: [], rejected_tiles: [], total_cost_cents: 0,
      error: { type: "InvalidArgument", message: "预算不足" },
    });
    council.open();
    await council.choose("a");
    expect(readStatus).toHaveBeenCalledTimes(2);
    expect(state.card).toMatchObject({ open: true, submitting: false, pending: { proposal_id: 1 } });
    expect(state.card.error).toContain("预算不足");
    await council.choose("b");
    expect(resolve.mock.calls).toEqual([[1, "a"], [1, "b"]]);
    expect(state.card).toEqual(EMPTY_COUNCIL_VIEW);
  });

  it("桥接抛错后核对一次，仍未决可重试，已过期则收起并保留失败提示", async () => {
    const { opinion, council, state, readStatus, resolve } = setup();
    await opinion.onFullSnapshot();
    council.open();
    resolve.mockRejectedValueOnce(new Error("网络中断"));
    await council.choose("a");
    expect(readStatus).toHaveBeenCalledTimes(2);
    expect(state.card.error).toContain("网络中断");
    expect(state.card).toMatchObject({ open: true, submitting: false });
    readStatus.mockResolvedValueOnce(emptyStatus);
    resolve.mockRejectedValueOnce(new Error("提案已自动搁置"));
    await council.choose("a");
    expect(readStatus).toHaveBeenCalledTimes(3);
    expect(state.card).toMatchObject({ open: false, pending: null, submitting: false });
    expect(state.card.notice).toContain("提案已自动搁置");
  });

  it("切城后旧表决的迟到回执不能关闭新城同 ID 的卡片或触发查询", async () => {
    const { opinion, council, state, readStatus, resolve, bridge } = setup();
    await opinion.onFullSnapshot();
    const next = { ...state.card.pending!, topic: "新城庆典" };
    let release!: () => void;
    const gate = new Promise<void>((done) => { release = done; });
    resolve.mockImplementationOnce(async (id, choice) => {
      await gate;
      return bridge.proposalResolve(id, choice);
    });
    council.open();
    const late = council.choose("a");
    council.reset();
    opinion.reset();
    expect(state.card).toEqual(EMPTY_COUNCIL_VIEW);
    expect(vi.getTimerCount()).toBe(0);
    state.epoch += 1;
    readStatus.mockResolvedValueOnce({ ...emptyStatus, city_epoch: state.epoch, pending: next });
    await opinion.onFullSnapshot();
    council.open();
    release();
    await late;
    expect(state.card.pending?.topic).toBe("新城庆典");
    expect(state.card.open).toBe(true);
    expect(state.card.notice).toBeTruthy();
    expect(readStatus).toHaveBeenCalledTimes(2);
  });

  it("卸载取消提示和补拉计时器，不再查询或发布状态", async () => {
    const { opinion, council, publish, readStatus } = setup();
    await opinion.setVisible(true);
    expect(vi.getTimerCount()).toBe(4);
    publish.mockClear();
    council.dispose();
    expect(vi.getTimerCount()).toBe(3);
    opinion.dispose();
    expect(vi.getTimerCount()).toBe(0);
    await vi.advanceTimersByTimeAsync(12_000);
    expect(readStatus).toHaveBeenCalledTimes(1);
    expect(publish).not.toHaveBeenCalled();
  });

  it("默认 Mock 保持无提案、无政策", async () => {
    expect(await new MockSimBridge().proposalStatus()).toMatchObject({
      pending: null, active_policies: [], current_buzz: null, buzz_history: [],
    });
  });
});
