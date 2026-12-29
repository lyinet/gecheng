import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";
import { ActivePolicies, OpinionDrawer } from "../../apps/desktop/src/opinion-panel";
import {
  createOpinionController,
  EMPTY_OPINION_VIEW,
  type OpinionView,
} from "../../apps/desktop/src/opinion-ui";
import type { ActivePolicy, BuzzIssue, ProposalStatus } from "../../packages/shared-protocol/src/generated";

// React 与服务端渲染器都从桌面端解析，使用和组件相同的 React 实例。
const desktopRequire = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = desktopRequire("react");
const { renderToStaticMarkup } = desktopRequire("react-dom/server");

function drawerHtml(view: OpinionView): string {
  return renderToStaticMarkup(createElement(OpinionDrawer, { view, onClose: vi.fn() }));
}

function policiesHtml(view: OpinionView, tick: number): string {
  return renderToStaticMarkup(createElement(ActivePolicies, { view, tick }));
}

function setup(fields: Partial<ProposalStatus> = {}) {
  const status: ProposalStatus = {
    city_epoch: 0, pending: null, active_policies: [], current_buzz: null, buzz_history: [],
    ...fields,
  };
  const state = { epoch: status.city_epoch, view: EMPTY_OPINION_VIEW };
  const readStatus = vi.fn(async () => status);
  const controller = createOpinionController(readStatus, () => state.epoch, (view) => {
    state.view = view;
  });
  return { controller, readStatus, state, status };
}

const policy: ActivePolicy = {
  group: "happiness", value: 3, start_tick: 10, expires_at_tick: 910, proposal_id: 1,
};

describe("市民舆情抽屉", () => {
  it("没有当期热搜时显示空状态和本地模式，顶栏不占位", async () => {
    const { controller, state } = setup();
    await controller.refresh();
    const html = drawerHtml(state.view);
    expect(html).toContain("暂无市民热搜");
    expect(html).toContain("本地模式");
    expect(policiesHtml(state.view, 0)).toBe("");
  });

  it.each([2, 3])("按原顺序展示当期 %i 条热搜，保留壳层填好的文案", async (count) => {
    const population = "青河市人口突破 12,345 人";
    const jobs = "失业率降至 4.5%";
    const headlines: BuzzIssue["headlines"] = count === 2
      ? [population, jobs]
      : [population, jobs, "<b>{city_name}</b> 新公园开放"];
    const { controller, state } = setup({ current_buzz: { tick: 600, headlines } });
    await controller.refresh();
    const html = drawerHtml(state.view);
    expect(html.match(/<li>/g)).toHaveLength(count);
    expect(html).toContain(`<li>${population}</li><li>${jobs}</li>`);
    expect(html).not.toContain("暂无市民热搜");
    if (count === 3) {
      expect(html).toContain("&lt;b&gt;{city_name}&lt;/b&gt; 新公园开放");
      expect(html).not.toContain("<b>");
    }
  });

  it("往期按时间倒序展示，不改变桥接返回的升序列表", async () => {
    const history: BuzzIssue[] = [
      { tick: 0, headlines: ["老城通车", "车站启用"] },
      { tick: 300, headlines: ["新城开工", "学校扩建"] },
    ];
    const { controller, state } = setup({ buzz_history: history });
    await controller.refresh();
    expect(drawerHtml(state.view)).toMatch(/往期热搜.*新城开工.*老城通车/);
    expect(history.map((issue) => issue.tick)).toEqual([0, 300]);
  });
});

describe("生效政策与舆情查询", () => {
  it("只用 HUD tick 向上取整剩余月数，生效区间外移除政策", async () => {
    const { controller, readStatus, state } = setup({ active_policies: [policy] });
    await controller.onFullSnapshot();
    expect(policiesHtml(state.view, 9)).toBe("");
    for (const [tick, months] of [[10, 3], [309, 3], [310, 2], [609, 2], [610, 1], [909, 1]] as const) {
      const html = policiesHtml(state.view, tick);
      expect(html).toContain("满意度 +3");
      expect(html).toContain(`剩余 ${months} 个月`);
    }
    expect(policiesHtml(state.view, 910)).toBe("");
    expect(policiesHtml(state.view, 911)).toBe("");
    expect(readStatus).toHaveBeenCalledTimes(1);
  });

  it("同一顶栏展示多组政策的中文名和带符号的数值", async () => {
    const { controller, state } = setup({ active_policies: [
      policy,
      { ...policy, group: "tax_income", value: -5, proposal_id: 2 },
      { ...policy, group: "employment", value: 100, proposal_id: 3 },
    ] });
    await controller.onFullSnapshot();
    const html = policiesHtml(state.view, 10);
    expect(html).toContain("满意度 +3");
    expect(html).toContain("税收倍率 -5%");
    expect(html).toContain("就业补贴 +100");
  });

  it("纪元为 0 的首次快照也查询一次，同城重复快照跳过，强制读档和打开抽屉各刷新一次", async () => {
    const { controller, readStatus, state } = setup({ active_policies: [policy] });
    await controller.onFullSnapshot();
    expect(readStatus).toHaveBeenCalledTimes(1);
    expect(state.view.data?.policies).toEqual([policy]);
    await controller.onFullSnapshot();
    expect(readStatus).toHaveBeenCalledTimes(1);
    controller.reset();
    expect(state.view.data).toBeNull();
    await controller.onFullSnapshot();
    expect(readStatus).toHaveBeenCalledTimes(2);
    await controller.refresh();
    expect(readStatus).toHaveBeenCalledTimes(3);
  });

  it("切城后丢弃旧城响应，即使新查询先返回", async () => {
    const { controller, readStatus, state, status } = setup({ active_policies: [policy] });
    let finishOld!: (value: ProposalStatus) => void;
    const old = new Promise<ProposalStatus>((resolve) => { finishOld = resolve; });
    readStatus.mockReturnValueOnce(old);
    const first = controller.onFullSnapshot();
    controller.reset();
    state.epoch = 1;
    readStatus.mockResolvedValueOnce({ ...status, city_epoch: 1, active_policies: [] });
    await controller.onFullSnapshot();
    finishOld(status);
    await first;
    expect(state.view.data?.policies).toEqual([]);
    expect(readStatus).toHaveBeenCalledTimes(2);
  });

  it("最新查询返回的纪元与当前城市不符时，不展示旧城热搜或政策", async () => {
    const { controller, state } = setup({
      city_epoch: 1,
      current_buzz: { tick: 300, headlines: ["旧城通车", "旧城扩建"] },
      active_policies: [policy],
    });
    state.epoch = 2;
    await controller.onFullSnapshot();
    expect(state.view.data).toBeNull();
    expect(drawerHtml(state.view)).not.toContain("旧城");
    expect(policiesHtml(state.view, 300)).toBe("");
  });

  it("同城重同步补查一次，首次快照和重置后的快照各自只查一次", async () => {
    const { controller, readStatus, state, status } = setup();
    await controller.onFullSnapshot();
    await controller.onFullSnapshot();
    expect(readStatus).toHaveBeenCalledTimes(1);
    await controller.onFullSnapshot(true);
    await controller.onFullSnapshot();
    expect(readStatus).toHaveBeenCalledTimes(2);
    controller.reset();
    status.city_epoch = ++state.epoch;
    await controller.onFullSnapshot(false);
    expect(readStatus).toHaveBeenCalledTimes(3);
    controller.reset();
    await controller.onFullSnapshot(true);
    await controller.onFullSnapshot();
    expect(readStatus).toHaveBeenCalledTimes(4);
  });

  it("普通状态帧不触发查询，舆情和顾问入口分别刷新各自的抽屉", () => {
    const app = readFileSync(new URL("../../apps/desktop/src/App.tsx", import.meta.url), "utf8");
    expect(app.match(/\bproposalStatus\s*\(/g)).toHaveLength(1);
    expect(app).toContain("() => bundle.bridge.proposalStatus()");
    expect(app.match(/\b(?:opinionController|opinionRef\.current\??)\.(?:onFullSnapshot|refresh|setVisible)\(/g))
      .toEqual(["opinionController.refresh(", "opinionController.onFullSnapshot(", "opinionRef.current?.setVisible("]);
    expect(app).toMatch(/createCouncilController\(\s*\(id, choice\) => bundle\.bridge\.proposalResolve\(id, choice\),\s*\(\) => opinionController\.refresh\(\),/);
    expect(app).toContain("const sameCityResync = fromResync && !force && sync.cityEpoch === snapshot.city_epoch;");
    expect(app).toContain("applyFullSnapshot(snapshot, false, true);");
    expect(app).toMatch(/sync\.stateSeq = snapshot\.state_seq;\s*void opinionController\.onFullSnapshot\(sameCityResync\)/);
    const handler = app.match(/const handleStateFrame = [\s\S]*?\n    \};/)?.[0] ?? "";
    expect(handler).not.toMatch(/proposalStatus|opinionController|opinionRef/);
    expect(handler).toMatch(/if \(!sync\.resyncing\) \{\s*councilController\.onFrame\(frame\.council_pending_id\);/);
    expect(handler.match(/councilController\./g)).toHaveLength(1);
    expect(app).toContain('const opinionDrawerOpen = drawer === "opinion";');
    expect(app).toContain("const opinionVisible = lobbyMode === null && (opinionDrawerOpen || council.open);");
    expect(app).toMatch(/void opinionRef\.current\?\.setVisible\(opinionVisible\);\s*\}, \[opinionVisible\]\);/);
    expect(app).toContain('if (next === "advisor") void advisorRef.current?.refresh()');
  });
});
