import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";
import {
  MockSimBridge,
  type AdvisorRuleHit,
  type HudSnapshot,
} from "@gecheng/shared-protocol";
import { AdvisorDrawer } from "../../apps/desktop/src/advisor-panel";
import {
  ADVISOR_QUESTIONS,
  EMPTY_ADVISOR,
  createAdvisorController,
  shouldShowAdvisor,
} from "../../apps/desktop/src/advisor-ui";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");
const query = "diagnose_bottleneck";

const losses = [1, 2].map((month) => ({
  year: 1, month, residential_tax_cents: 0, commercial_tax_cents: 0,
  industrial_tax_cents: 0, ai_tax_cents: 0, road_upkeep_cents: 100, net_cents: -100,
}));

function setup() {
  const bridge = new MockSimBridge({ scenario: "empty_funds" });
  const api = {
    advisorDiagnose: vi.fn(bridge.advisorDiagnose.bind(bridge)),
    advisorPreviewDraft: vi.fn(bridge.advisorPreviewDraft.bind(bridge)),
    advisorApplyDraft: vi.fn(bridge.advisorApplyDraft.bind(bridge)),
    advisorIgnoreDraft: vi.fn(bridge.advisorIgnoreDraft.bind(bridge)),
  };
  let view = EMPTY_ADVISOR;
  const controller = createAdvisorController(api, (next) => { view = next; });

  async function frame(change: Partial<HudSnapshot>) {
    const snapshot = await bridge.getFullSnapshot();
    const hud = { ...snapshot.hud, ...change };
    bridge.controller.emitStateFrame({
      city_epoch: snapshot.city_epoch, state_seq: snapshot.state_seq + 1,
      hud, overlay_rev: snapshot.overlay_rev, dirty_tiles: [],
    });
    return hud;
  }

  async function diagnose() {
    await controller.diagnose(query, (await bridge.getFullSnapshot()).city_epoch);
  }

  function drawer(tick = 0): string {
    return renderToStaticMarkup(createElement(AdvisorDrawer, {
      view, tick, onDiagnose: vi.fn(), onDecide: controller.decide,
      onRefresh: controller.refresh, onClose: vi.fn(),
    }));
  }

  return {
    bridge, api, controller, frame, diagnose, drawer,
    view: () => view,
    id: (index = 0) => view.cards[index]!.draft!.draft_id,
  };
}

function expectButtonsDisabled(html: string, disabled: boolean, ruleKey = "A01") {
  const buttons = html.match(/<button[^>]*>/g) ?? [];
  for (const action of ["apply", "ignore"]) {
    const matches = buttons.filter((button) => button.includes(`data-testid="advisor-${action}-${ruleKey}"`));
    expect(matches).toHaveLength(1);
    expect(matches[0]!.includes("disabled")).toBe(disabled);
  }
}

describe("0.0.11.0 顾问入口与本地规则抽屉", () => {
  it("仅在游戏内按 MS1 位解锁，人口回落仍保留入口", async () => {
    expect(shouldShowAdvisor(0, null)).toBe(false);
    expect(shouldShowAdvisor(0b1110, null)).toBe(false);
    const ui = setup();
    const reached = await ui.frame({ population: 100, milestone_mask: 1 });
    expect(shouldShowAdvisor(reached.milestone_mask, null)).toBe(true);
    const later = await ui.frame({ population: 75 });
    expect(shouldShowAdvisor(later.milestone_mask, null)).toBe(true);
    expect(shouldShowAdvisor(0b1111, null)).toBe(true);
    for (const mode of ["launch", "confirm", "return"] as const) {
      expect(shouldShowAdvisor(1, mode)).toBe(false);
    }
  });

  it("显示本地角标和三个快捷问题，无自由输入框，首次打开不请求诊断或预览", async () => {
    const ui = setup();
    await ui.controller.refresh();
    const html = ui.drawer();
    expect(html).toContain('data-testid="advisor-mode-badge">本地规则模式');
    expect(html).toContain("配置模型后可自由提问");
    expect(html).not.toMatch(/<(input|textarea)\b/);
    expect(ADVISOR_QUESTIONS).toEqual([
      { query, label: "排查当前最大经营瓶颈" },
      { query: "optimize_finances", label: "优化税率与收支" },
      { query: "recommend_expansion", label: "推荐扩建位置" },
    ]);
    const buttons = [...html.matchAll(/data-testid="advisor-query-(\w+)"[^>]*>([^<]+)</g)];
    expect(buttons.map(([, query, label]) => ({ query, label }))).toEqual(ADVISOR_QUESTIONS);
    expect(ui.api.advisorDiagnose).not.toHaveBeenCalled();
    expect(ui.api.advisorPreviewDraft).not.toHaveBeenCalled();
  });

  it("跳过纯提示后只取前三个动作，草案乱序不影响对应，高亮只展示位置", async () => {
    const ui = setup();
    await ui.frame({ monthly_records: losses });
    const response = await ui.bridge.advisorDiagnose(query);
    const [a, b] = response.diagnosis.items;
    const ids = response.drafts.map(({ draft_id }) => draft_id);
    const hint = { rule_id: "A19", summary: "附加税", detail: "仅供参考" };
    const location: AdvisorRuleHit = {
      rule_id: "A18", summary: "可以上算力中心", detail: "请确认水电接入",
      action: { label: "查看推荐位置", patch: { type: "HighlightTile", highlight: {
        kind: "recommend", label: "算力中心选址", x: 3, y: 7, width: 2, height: 2,
      } } },
    };
    response.diagnosis.items = [hint, a!, location, b!, a!];
    response.drafts.reverse();
    ui.api.advisorDiagnose.mockResolvedValueOnce(response);
    await ui.diagnose();
    expect(ui.view().cards.map(({ ruleId, draft }) => [ruleId, draft?.draft_id])).toEqual([
      ["A01", ids[0]], ["A18", undefined], ["A02", ids[1]],
    ]);
    expect(ui.api.advisorPreviewDraft.mock.calls).toEqual(ids.map((id) => [id]));
    const html = ui.drawer();
    expect(html).toContain(response.diagnosis.summary);
    expect(html).toContain("仅供参考");
    expect(html).toContain("A02 · 维护费过高");
    expect(html).toContain("100% → 80%");
    expect(html.match(/data-testid="advisor-card-/g)).toHaveLength(3);
    const section = html.match(/data-testid="advisor-rule-A18".*?<\/section>/)?.[0];
    expect(section).toContain("查看推荐位置");
    expect(section).toContain("算力中心选址 · (3, 7) · 2 × 2 格");
    expect(section).not.toMatch(/<button|data-draft-id/);
  });

  it("同规则的不同目标按内容配对，相同目标依次消费，每个按钮对应独立草案", async () => {
    const ui = setup();
    await ui.frame({ monthly_records: losses });
    const response = await ui.bridge.advisorDiagnose(query);
    const extra = await ui.bridge.advisorDiagnose(query);
    const [first, second] = response.drafts;
    const third = extra.drafts[0]!;
    response.diagnosis.items[1]!.rule_id = "A01";
    response.diagnosis.items.push(response.diagnosis.items[0]!);
    response.drafts = [{ ...second!, rule_id: "A01" }, first!, third];
    ui.api.advisorDiagnose.mockResolvedValueOnce(response);
    await ui.diagnose();
    const ids = [first!.draft_id, second!.draft_id, third.draft_id];
    expect(ui.api.advisorPreviewDraft.mock.calls).toEqual(ids.map((id) => [id]));
    const html = ui.drawer();
    expect([...html.matchAll(/data-draft-id="(\d+)"/g)].map((m) => Number(m[1]))).toEqual(ids);
    expect(new Set(html.match(/data-testid="advisor-apply-[^"]+"/g)).size).toBe(3);
    await ui.controller.decide(ui.id(1), "apply");
    expect(ui.api.advisorApplyDraft).toHaveBeenCalledWith(second!.draft_id);
    expect(ui.view().cards.map(({ draft }) => draft?.status)).toEqual(["pending", "applied", "pending"]);
  });

  it("不借用旧城或已经匹配过的草案，缺少草案的卡片不可提交", async () => {
    const ui = setup();
    const response = await ui.bridge.advisorDiagnose(query);
    const draft = response.drafts[0]!;
    response.diagnosis.items.push(response.diagnosis.items[0]!);
    response.drafts.unshift({ ...draft, city_epoch: draft.city_epoch + 1, draft_id: 999 });
    ui.api.advisorDiagnose.mockResolvedValueOnce(response);
    await ui.diagnose();
    expect(ui.api.advisorPreviewDraft.mock.calls).toEqual([[draft.draft_id]]);
    expect(ui.view().cards[1]!.draft).toBeUndefined();
    const html = ui.drawer();
    expect(html).toContain("已失效");
    expectButtonsDisabled(html, false);
    expectButtonsDisabled(html, true, "A01-2");
  });
});

describe("顾问草案预览与提交", () => {
  it("重新打开时刷新五个字段的改动前值，保留目标值和原诊断，推帧不轮询", async () => {
    const ui = setup();
    await ui.diagnose();
    const id = ui.id();
    expect(ui.drawer()).toContain("9% → 11%");
    await ui.frame({ tax_r: 4, tax_c: 5, tax_i: 6, budget_power: 55, budget_water: 88 });
    expect(ui.api.advisorPreviewDraft).toHaveBeenCalledTimes(1);
    await ui.controller.refresh();
    expect(ui.api.advisorDiagnose).toHaveBeenCalledTimes(1);
    expect(ui.api.advisorPreviewDraft.mock.calls).toEqual([[id], [id]]);
    const changes = [...ui.drawer().matchAll(/<dt>([^<]+)<\/dt><dd>([^<]+)<\/dd>/g)];
    expect(changes.map(([, label, value]) => [label, value])).toEqual([
      ["住宅税率", "4% → 11%"], ["商业税率", "5% → 11%"], ["工业税率", "6% → 11%"],
      ["电力拨款", "55% → 70%"], ["供水拨款", "88% → 70%"],
    ]);
  });

  it("刷新失败后清掉旧预览并锁住操作，重试成功才允许提交", async () => {
    const ui = setup();
    await ui.diagnose();
    ui.api.advisorPreviewDraft.mockRejectedValueOnce(new Error("offline"));
    await ui.controller.refresh();
    const html = ui.drawer();
    expect(html).toContain("重试预览");
    expect(html).not.toContain("9% → 11%");
    expectButtonsDisabled(html, true);
    await ui.controller.decide(ui.id(), "apply");
    await ui.controller.decide(ui.id(), "ignore");
    expect(ui.api.advisorApplyDraft).not.toHaveBeenCalled();
    expect(ui.api.advisorIgnoreDraft).not.toHaveBeenCalled();
    await ui.controller.refresh();
    expect(ui.drawer()).toContain("9% → 11%");
    expectButtonsDisabled(ui.drawer(), false);
  });

  it.each(["apply", "ignore"] as const)("%s 完成后只刷新其余待确认卡", async (decision) => {
    const ui = setup();
    await ui.frame({ monthly_records: losses });
    await ui.diagnose();
    const a = ui.id();
    const b = ui.id(1);
    expect(ui.drawer()).toContain("100% → 80%");
    await ui.controller.decide(a, decision);
    expect(ui.api.advisorPreviewDraft.mock.calls).toEqual([[a], [b], [b]]);
    expect(ui.drawer()).toContain(decision === "apply" ? "70% → 80%" : "100% → 80%");
  });

  it("确认在途时连续确认和忽略只提交一次，成功后显示已执行并阻止重放", async () => {
    const ui = setup();
    await ui.diagnose();
    const id = ui.id();
    const first = ui.controller.decide(id, "apply");
    expectButtonsDisabled(ui.drawer(), true);
    await Promise.all([first, ui.controller.decide(id, "apply"), ui.controller.decide(id, "ignore")]);
    expect(ui.drawer()).toContain("已执行");
    expectButtonsDisabled(ui.drawer(), true);
    await ui.controller.decide(id, "apply");
    expect(ui.api.advisorApplyDraft.mock.calls).toEqual([[id]]);
    expect(ui.api.advisorIgnoreDraft).not.toHaveBeenCalled();
    expect((await ui.bridge.getFullSnapshot()).hud.tax_r).toBe(11);
    expect(await ui.bridge.advisorApplyDraft(id)).toEqual({ type: "Rejected", status: "applied" });
  });

  it("忽略在途时也禁止重复提交，已忽略不改变城市", async () => {
    const ui = setup();
    await ui.diagnose();
    const before = await ui.bridge.getFullSnapshot();
    const id = ui.id();
    const first = ui.controller.decide(id, "ignore");
    expectButtonsDisabled(ui.drawer(), true);
    await Promise.all([first, ui.controller.decide(id, "ignore"), ui.controller.decide(id, "apply")]);
    expect(ui.api.advisorIgnoreDraft.mock.calls).toEqual([[id]]);
    expect(ui.api.advisorApplyDraft).not.toHaveBeenCalled();
    expect(ui.drawer()).toContain("已忽略");
    expectButtonsDisabled(ui.drawer(), true);
    expect(await ui.bridge.getFullSnapshot()).toEqual(before);
  });

  it("本地以创建 Tick 为起点，+899 待确认，+900 已过期，重新预览与内核一致", async () => {
    const ui = setup();
    await ui.frame({ tick: 123 });
    await ui.diagnose();
    await ui.frame({ tick: 1022 });
    expect(ui.drawer(1022)).toContain("待确认");
    expectButtonsDisabled(ui.drawer(1022), false);
    await ui.frame({ tick: 1023 });
    expect(ui.drawer(1023)).toContain("已过期");
    expectButtonsDisabled(ui.drawer(1023), true);
    expect(ui.api.advisorPreviewDraft).toHaveBeenCalledTimes(1);
    await ui.controller.refresh();
    expect(ui.view().cards[0]?.draft?.status).toBe("expired");
    expectButtonsDisabled(ui.drawer(1023), true);
  });

  const terminal = [
    ["expired", "已过期"], ["invalid", "已失效"], ["applied", "已执行"], ["ignored", "已忽略"],
  ] as const;

  it.each(terminal)("预览返回 %s 时显示对应终态并禁用操作", async (status, label) => {
    const ui = setup();
    await ui.diagnose();
    ui.api.advisorPreviewDraft.mockResolvedValueOnce({ draft_id: ui.id(), status, changes: [] });
    await ui.controller.refresh();
    expect(ui.drawer()).toContain(label);
    expectButtonsDisabled(ui.drawer(), true);
    await ui.controller.decide(ui.id(), "apply");
    expect(ui.api.advisorApplyDraft).not.toHaveBeenCalled();
  });

  it.each(terminal)("Rejected(%s) 以回执状态为准，不再刷新该卡", async (status, label) => {
    const ui = setup();
    await ui.diagnose();
    ui.api.advisorApplyDraft.mockResolvedValueOnce({ type: "Rejected", status });
    await ui.controller.decide(ui.id(), "apply");
    await ui.controller.refresh();
    expect(ui.api.advisorPreviewDraft).toHaveBeenCalledTimes(1);
    expect(ui.drawer()).toContain(label);
    expectButtonsDisabled(ui.drawer(), true);
  });

  it("CommandRejected 显示拒绝原因并保留待确认，仍可忽略", async () => {
    const ui = setup();
    await ui.diagnose();
    ui.api.advisorApplyDraft.mockResolvedValueOnce({
      type: "CommandRejected", error: { type: "InvalidArgument", message: "拨款超出范围" },
    });
    await ui.controller.decide(ui.id(), "apply");
    const html = ui.drawer();
    expect(html).toContain("拨款超出范围");
    expect(html).toContain("待确认");
    expect(html).not.toContain("已执行");
    expectButtonsDisabled(html, false);
    await ui.controller.decide(ui.id(), "ignore");
    expect(ui.drawer()).toContain("已忽略");
    expect(ui.drawer()).not.toContain("拨款超出范围");
  });

  it("诊断和提交的桥接错误留在抽屉内，回执丢失时重新核实草案状态", async () => {
    const ui = setup();
    ui.api.advisorDiagnose.mockRejectedValueOnce(new Error("offline"));
    await ui.diagnose();
    expect(ui.drawer()).toContain("诊断失败");
    await ui.diagnose();
    ui.api.advisorApplyDraft.mockImplementationOnce(async (id) => {
      await ui.bridge.advisorApplyDraft(id);
      throw new Error("lost response");
    });
    await ui.controller.decide(ui.id(), "apply");
    expect(ui.api.advisorPreviewDraft).toHaveBeenCalledTimes(2);
    expect(ui.drawer()).toContain("已执行");
    expectButtonsDisabled(ui.drawer(), true);
  });
});

function delayed<T>(value: T) {
  let release!: () => void;
  const promise = new Promise<T>((resolve) => { release = () => resolve(value); });
  return { promise, release };
}

describe("顾问异步回执", () => {
  it("诊断回执的城市纪元与提问时不符，放弃回答且不预览旧草案", async () => {
    const ui = setup();
    const old = await ui.bridge.advisorDiagnose(query);
    ui.bridge.controller.reset();
    ui.api.advisorDiagnose.mockResolvedValueOnce(old);
    await ui.diagnose();
    expect(ui.drawer()).toContain("城市已切换");
    expect(ui.view().diagnosis).toBeUndefined();
    expect(ui.view().cards).toHaveLength(0);
    expect(ui.api.advisorPreviewDraft).not.toHaveBeenCalled();
  });

  it("关闭后重新打开，前一次的慢预览不会覆盖最新税率", async () => {
    const ui = setup();
    await ui.diagnose();
    const old = delayed(await ui.bridge.advisorPreviewDraft(ui.id()));
    ui.api.advisorPreviewDraft.mockReturnValueOnce(old.promise);
    const pending = ui.controller.refresh();
    expectButtonsDisabled(ui.drawer(), true);
    await ui.frame({ tax_r: 6 });
    await ui.controller.refresh();
    expect(ui.drawer()).toContain("6% → 11%");
    old.release();
    await pending;
    expect(ui.drawer()).toContain("6% → 11%");
  });

  it.each(["diagnose", "preview", "apply", "ignore"] as const)(
    "切城 reset 后旧城的 %s 回执不覆盖新城回答",
    async (operation) => {
      const { bridge, controller, api, diagnose, id, view } = setup();
      let release: () => void;
      let pending: Promise<void>;
      if (operation === "diagnose") {
        const response = await bridge.advisorDiagnose(query);
        const old = delayed(response);
        api.advisorDiagnose.mockReturnValueOnce(old.promise);
        pending = controller.diagnose(query, response.city_epoch);
        release = old.release;
      } else {
        await diagnose();
        if (operation === "preview") {
          const old = delayed(await bridge.advisorPreviewDraft(id()));
          api.advisorPreviewDraft.mockReturnValueOnce(old.promise);
          pending = controller.refresh();
          release = old.release;
        } else {
          const method = operation === "apply" ? "advisorApplyDraft" : "advisorIgnoreDraft";
          const old = delayed(await bridge[method](id()));
          api[method].mockReturnValueOnce(old.promise);
          pending = controller.decide(id(), operation);
          release = old.release;
        }
      }
      expect(view().busy).not.toBeNull();
      controller.reset();
      expect(view()).toEqual(EMPTY_ADVISOR);
      bridge.controller.reset({ treasuryCents: 0 });
      await diagnose();
      const fresh = view();
      expect(fresh.cards[0]?.draft?.status).toBe("pending");
      const previews = api.advisorPreviewDraft.mock.calls.length;
      release();
      await pending;
      expect(view()).toBe(fresh);
      expect(api.advisorPreviewDraft).toHaveBeenCalledTimes(previews);
    },
  );
});
