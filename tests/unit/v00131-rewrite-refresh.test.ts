import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createCouncilController, EMPTY_COUNCIL_VIEW } from "../../apps/desktop/src/council-ui";
import { createOpinionController, EMPTY_OPINION_VIEW } from "../../apps/desktop/src/opinion-ui";
import type { ProposalStatus } from "../../packages/shared-protocol/src/generated";

function status(): ProposalStatus {
  return {
    city_epoch: 1,
    pending: {
      proposal_id: 1, arrived_tick: 300, template_id: "city_festival",
      topic: "本地标题", option_a: "本地甲", option_b: "本地乙",
      effects_a: [], effects_b: [],
    },
    current_buzz: { tick: 300, headlines: ["本地热搜甲", "本地热搜乙"] },
    buzz_history: [],
    active_policies: [],
  };
}

function setup() {
  let epoch = 1;
  let drawer = EMPTY_OPINION_VIEW;
  let card = EMPTY_COUNCIL_VIEW;
  const read = vi.fn(async () => status());
  const opinion = createOpinionController(read, () => epoch, (view) => {
    drawer = view;
    if (view.phase === "ready" && view.data) council.onPending(view.data.pending);
  });
  const council = createCouncilController(
    async () => { throw new Error("表决未完成"); },
    opinion.refresh,
    (view) => { card = view; },
  );
  return {
    read, opinion, council,
    get drawer() { return drawer; },
    get card() { return card; },
    switchCity() { epoch += 1; },
  };
}

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

it("两个面板都关闭时快照只查一次，单独打开议会卡后才补拉改写", async () => {
  const ui = setup();
  await ui.opinion.onFullSnapshot();
  expect(ui.card.pending?.topic).toBe("本地标题");
  expect(vi.getTimerCount()).toBe(1); // 仅保留新提案提示。
  await vi.advanceTimersByTimeAsync(12_000);
  expect(vi.getTimerCount()).toBe(0);
  expect(ui.read).toHaveBeenCalledTimes(1);

  ui.council.open();
  await ui.opinion.setVisible(ui.card.open);
  expect(ui.read).toHaveBeenCalledTimes(2);
  expect(vi.getTimerCount()).toBe(3);
  const next = status();
  next.pending!.topic = "改写标题";
  ui.read.mockResolvedValue(next);
  await vi.advanceTimersByTimeAsync(2_000);
  expect(ui.card).toMatchObject({ pending: { topic: "改写标题" }, open: true, notice: null });
  ui.council.defer();
  await ui.opinion.setVisible(ui.card.open);
  expect(vi.getTimerCount()).toBe(0);
  await vi.advanceTimersByTimeAsync(12_000);
  expect(ui.read).toHaveBeenCalledTimes(3);
});

it("抽屉与议会卡共用补拉，全部关闭时取消，重开只恢复剩余时点", async () => {
  const ui = setup();
  await ui.opinion.setVisible(true);
  ui.council.open();
  await ui.opinion.setVisible(true);
  expect(ui.read).toHaveBeenCalledTimes(1);
  ui.council.defer();
  await vi.advanceTimersByTimeAsync(3_000);
  expect(ui.read).toHaveBeenCalledTimes(2);
  await ui.opinion.setVisible(false);
  expect(vi.getTimerCount()).toBe(0);
  await vi.advanceTimersByTimeAsync(3_000);
  expect(ui.read).toHaveBeenCalledTimes(2);
  await ui.opinion.setVisible(true);
  expect(ui.read).toHaveBeenCalledTimes(3);
  expect(vi.getTimerCount()).toBe(1);
  await vi.advanceTimersByTimeAsync(4_999);
  expect(ui.read).toHaveBeenCalledTimes(3);
  await vi.advanceTimersByTimeAsync(1);
  expect(ui.read).toHaveBeenCalledTimes(4);
  await ui.opinion.setVisible(false);
  await ui.opinion.setVisible(true);
  await vi.advanceTimersByTimeAsync(12_000);
  expect(ui.read).toHaveBeenCalledTimes(5);
});

it("面板关闭后才返回的新一期热搜不会重新启动补拉", async () => {
  const ui = setup();
  ui.read.mockResolvedValue({ ...status(), pending: null });
  await ui.opinion.setVisible(true);
  ui.read.mockResolvedValue({ ...status(), pending: null, current_buzz: { ...status().current_buzz!, tick: 900 } });
  vi.advanceTimersByTime(2_000);
  await ui.opinion.setVisible(false);
  await vi.advanceTimersByTimeAsync(12_000);
  expect(ui.read).toHaveBeenCalledTimes(2);
  expect(vi.getTimerCount()).toBe(0);
});

it("新提案和同期热搜共用 2、5、11 秒补拉，手动刷新不重排", async () => {
  const { opinion, read } = setup();
  await opinion.setVisible(true);
  await vi.advanceTimersByTimeAsync(1_000);
  await opinion.refresh();
  for (const [elapsed, calls] of [[1_000, 3], [3_000, 4], [6_000, 5]] as const) {
    await vi.advanceTimersByTimeAsync(elapsed - 1);
    expect(read).toHaveBeenCalledTimes(calls - 1);
    await vi.advanceTimersByTimeAsync(1);
    expect(read).toHaveBeenCalledTimes(calls);
  }
  await vi.advanceTimersByTimeAsync(60_000);
  expect(read).toHaveBeenCalledTimes(5);
});

it("只有热搜换期或只有提案换 ID 也会触发补拉", async () => {
  const { opinion, read } = setup();
  const first = status();
  const second = { ...first, current_buzz: { ...first.current_buzz!, tick: 900 } };
  read.mockResolvedValueOnce({ ...first, pending: null, current_buzz: null });
  await opinion.setVisible(true);
  read.mockClear();
  for (const next of [
    { ...first, pending: null },
    { ...second, pending: null },
    second,
    { ...second, pending: { ...first.pending!, proposal_id: 2 } },
  ]) {
    read.mockResolvedValue(next);
    await opinion.refresh();
    await vi.advanceTimersByTimeAsync(12_000);
    expect(read).toHaveBeenCalledTimes(4);
    read.mockClear();
  }
});

it("补拉保留抽屉内容，同 ID 改写不重弹提示或打断表决", async () => {
  const ui = setup();
  await ui.opinion.setVisible(true);
  ui.council.open();
  expect(ui.card.notice).toContain("新提案已送达");
  const local = ui.drawer.data;
  const next = status();
  const pending = { ...next.pending!, topic: "改写标题", option_a: "改写甲", option_b: "改写乙" };
  const current: NonNullable<ProposalStatus["current_buzz"]> = {
    ...next.current_buzz!, headlines: ["改写热搜甲", "改写热搜乙"],
  };
  ui.read.mockResolvedValue({ ...next, pending, current_buzz: current });
  vi.advanceTimersByTime(2_000);
  expect(ui.drawer.phase).toBe("loading");
  expect(ui.drawer.data).toBe(local);
  await vi.advanceTimersByTimeAsync(1_000);
  expect(ui.drawer.data?.current).toEqual(current);
  expect(ui.card).toMatchObject({ pending, open: true, submitting: false, notice: null });

  const vote = ui.council.choose("a");
  const revised = { ...pending, option_b: "另一选项" };
  ui.council.onPending(revised);
  expect(ui.card).toMatchObject({ pending: revised, open: true, submitting: true, notice: null });
  await vote;
});

it("提案清空后旧补拉不能恢复卡片或替换下一张卡，重置后可复用 ID", async () => {
  const ui = setup();
  await ui.opinion.setVisible(true);
  ui.council.open();
  vi.advanceTimersByTime(2_000);
  ui.council.onPending(null);
  const ended = ui.card;
  expect(ended).toMatchObject({ pending: null, open: false });
  await vi.advanceTimersByTimeAsync(0);
  expect(ui.card).toBe(ended);

  const next = { ...status().pending!, proposal_id: 2 };
  ui.council.onPending(next);
  ui.council.open();
  await vi.advanceTimersByTimeAsync(3_000);
  expect(ui.card).toMatchObject({ pending: next, open: true });
  ui.council.reset();
  ui.council.onPending(status().pending);
  expect(ui.card.pending?.proposal_id).toBe(1);
});

it.each(["reset", "dispose"] as const)("%s 后取消所有补拉", async (action) => {
  const { opinion, council, read } = setup();
  await opinion.setVisible(true);
  opinion[action]();
  council[action]();
  await vi.advanceTimersByTimeAsync(30_000);
  expect(read).toHaveBeenCalledTimes(1);
});

it("同纪元读档后旧补拉不能覆盖新快照，复用 ID 仍能补拉", async () => {
  const ui = setup();
  await ui.opinion.setVisible(true);
  let finish!: (old: ProposalStatus) => void;
  ui.read.mockReturnValueOnce(new Promise<ProposalStatus>((resolve) => { finish = resolve; }));
  vi.advanceTimersByTime(2_000);
  ui.opinion.reset();
  ui.council.reset();
  const loaded = status();
  loaded.pending!.topic = "读档标题";
  ui.read.mockResolvedValue(loaded);
  await ui.opinion.onFullSnapshot();
  finish(status());
  await vi.advanceTimersByTimeAsync(0);
  expect(ui.card.pending?.topic).toBe("读档标题");
  await ui.opinion.setVisible(true);
  await vi.advanceTimersByTimeAsync(2_000);
  expect(ui.read).toHaveBeenCalledTimes(5);
  expect(ui.card.pending?.topic).toBe("读档标题");
});

it("纪元变化后丢弃在途补拉结果并停止旧城补拉", async () => {
  const ui = setup();
  await ui.opinion.setVisible(true);
  const local = ui.drawer.data;
  ui.read.mockResolvedValue({ ...status(), pending: null, current_buzz: null });
  vi.advanceTimersByTime(2_000);
  ui.switchCity();
  await vi.advanceTimersByTimeAsync(20_000);
  expect(ui.read).toHaveBeenCalledTimes(2);
  expect(ui.drawer.data).toBe(local);
  expect(ui.card.pending).toEqual(local?.pending);
  ui.read.mockResolvedValue({ ...status(), city_epoch: 2 });
  await ui.opinion.onFullSnapshot();
  await vi.advanceTimersByTimeAsync(2_000);
  expect(ui.read).toHaveBeenCalledTimes(4);
});
