import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import type {
  ActivePolicy, CommandResult, LoadGameResponse, ProposalStatus, SaveGameResponse, SimCommand, StateFrame,
} from "../../../packages/shared-protocol/src/generated";
import { emitFrame, getIpcStats, openApp } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const SLOT = "slot-1";
const MONTH = 300;

async function post<T>(request: APIRequestContext, route: string, data = {}): Promise<T> {
  const response = await request.post(`${KERNEL_API}/${route}`, { data });
  expect(response.ok(), route).toBe(true);
  return response.json();
}

async function resetCity(request: APIRequestContext) {
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪").toBe(true);
}

function proposalStatus(request: APIRequestContext) {
  return post<ProposalStatus>(request, "proposal_status");
}

// 只有本项测试成功写过槽位才删除，避免建城失败时误删已有存档。
let wroteSlot = false;
test.afterEach(async ({ request }) => {
  if (!RUN_REAL) return;
  try {
    if (wroteSlot) await post(request, "sim_delete_save_slot", { slot: SLOT });
  } finally {
    wroteSlot = false;
    await resetCity(request);
  }
});

async function buildCity(request: APIRequestContext) {
  // 20 格路旁各建 10 格住宅、工业。10% 拨款可供电 100、供水 60，足够全部 Lv1 运转。
  const commands: SimCommand[] = [
    { type: "PlaceBuilding", def_id: "power_coal_s", anchor: { x: 5, y: 8 }, rotation: 0 },
    { type: "PlaceRoadPath", start: { x: 5, y: 10 }, end: { x: 24, y: 10 }, bend: "horizontal_first" },
    { type: "PlaceBuilding", def_id: "water_tower_s", anchor: { x: 25, y: 10 }, rotation: 0 },
    { type: "PlaceZoneRect", zone: "industrial", start: { x: 5, y: 11 }, end: { x: 14, y: 11 } },
    { type: "PlaceZoneRect", zone: "residential", start: { x: 15, y: 11 }, end: { x: 24, y: 11 } },
    { type: "SetBudget", power: 10, water: 10 },
  ];
  for (const command of commands) {
    const { result } = await post<{ result: CommandResult }>(request, "sim_dispatch", { command });
    expect(result, command.type).toMatchObject({ ok: true, rejected_tiles: [] });
  }
}

async function openRealCity(page: Page, request: APIRequestContext) {
  test.setTimeout(100_000);
  await resetCity(request);
  await page.goto("index.html?backend=http");
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  expect((await getIpcStats(page)).mode).toBe("http");
  await buildCity(request);

  let latest = await post<StateFrame>(request, "sim_set_speed", { speed: "x4" });
  await expect.poll(async () => {
    const response = await request.get(`${KERNEL_API}/sim_frames?after_seq=${latest.state_seq}`);
    expect(response.ok()).toBe(true);
    const { frames }: { frames: StateFrame[] } = await response.json();
    latest = frames.at(-1) ?? latest;
    return latest.hud.tick;
  }, { timeout: 60_000, intervals: [500] }).toBeGreaterThanOrEqual(MONTH);

  const paused = await post<StateFrame>(request, "sim_set_speed", { speed: "paused" });
  await expect.poll(async () => (await getIpcStats(page)).lastStateSeq).toBe(paused.state_seq);
  await expect(page.getByTestId("speed-paused")).toHaveAttribute("data-active", "true");
  expect(paused.hud.monthly_records[0]?.net_cents).toBeGreaterThan(0);
  const status = await proposalStatus(request);
  expect(status.city_epoch).toBe(paused.city_epoch);
  expect(status.pending?.arrived_tick).toBe(MONTH);
  expect(status.current_buzz?.tick).toBe(MONTH);
  expect(status.active_policies).toEqual([]);
  return { hud: paused.hud, pending: status.pending!, buzz: status.current_buzz! };
}

async function openCity(page: Page, request: APIRequestContext) {
  if (RUN_REAL) return openRealCity(page, request);
  await openApp(page, "&scenario=pending_proposal");
  expect((await getIpcStats(page)).mode).toBe("mock");
  return null;
}

test("市民舆情显示本地模式、本城当期热搜和往期内容", async ({ page, request }) => {
  const city = await openCity(page, request);
  const cityName = await page.getByTestId("hud-city-name").getAttribute("aria-label");
  expect(cityName).toBeTruthy();
  await page.getByTestId("opinion-toggle").click();
  const drawer = page.getByTestId("opinion-drawer");
  await expect(drawer).toBeVisible();
  await expect(drawer.getByTestId("opinion-mode-badge")).toHaveText("本地模式");
  const current = drawer.getByTestId("opinion-current");
  const headlines = current.getByRole("listitem");
  if (city) {
    await expect(headlines).toHaveText(city.buzz.headlines);
    const text = await current.innerText();
    const facts = [cityName!, `${city.hud.population}人`, `${(city.hud.unemployment_bp / 100).toFixed(2)}%`];
    expect(facts.some((fact) => text.includes(fact)), text).toBe(true);
  } else {
    await expect(headlines).toHaveText([`${cityName}要办庆典了？`, "市民热议庆典预算"]);
    const history = drawer.getByTestId("opinion-history");
    await expect(history).toBeVisible();
    await expect(history.getByTestId("opinion-issue-0").getByRole("listitem"))
      .toHaveText(["新公园开门迎客", "居民盼增设夜间公交"]);
  }
  expect([2, 3]).toContain(await headlines.count());
  await expect(current).not.toContainText(/\{(city_name|population|unemployment_rate)\}/);
  await drawer.getByTestId("opinion-close").click();
  await expect(drawer).toBeHidden();
});

async function expectPolicies(page: Page, policies: ActivePolicy[], tick: number) {
  const list = page.getByTestId("hud-active-policies");
  await expect(list).toBeVisible();
  await expect(list.getByRole("listitem")).toHaveCount(policies.length);
  for (const { group, value, expires_at_tick } of policies) {
    const item = list.getByTestId(`hud-policy-${group}`);
    const months = Math.ceil((expires_at_tick - tick) / MONTH);
    await expect(item).toContainText(`${value >= 0 ? "+" : ""}${value}${group === "tax_income" ? "%" : ""}`);
    await expect(item).toContainText(`剩余 ${months} 个月`);
  }
}

test("议会卡只能主动收起或表决，选择 B 立即刷新政策且不可重复表决", async ({ page, request }) => {
  const city = await openCity(page, request);
  const badge = page.getByTestId("council-badge");
  const card = page.getByTestId("council-card");
  await expect(badge).toBeVisible();
  await expect(card).toBeHidden();
  if (!city) await expect(page.getByTestId("hud-policy-happiness")).toContainText("剩余 3 个月");
  await badge.click();
  await expect(card).toBeFocused();
  await expect(card).toContainText(city?.pending.topic ?? "城市庆典");
  await expect(card.getByTestId("council-option-a")).toBeVisible();
  await expect(card.getByTestId("council-option-b")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(card).toBeVisible();
  await page.mouse.click(4, 4);
  await expect(card).toBeVisible();
  await card.getByTestId("council-defer").click();
  await expect(card).toBeHidden();
  await expect(badge).toBeVisible();
  await badge.click();
  await card.getByTestId("council-choose-b").click();
  await expect(card).toBeHidden();
  await expect(badge).toBeHidden();

  // 例行议会可能选中招商引资或城市庆典。按卡片的 B 选项核对政策，避免用表决回执作预期。
  const tick = city?.hud.tick ?? MONTH;
  const effect = city
    ? city.pending.effects_b.find((item) => item.type !== "TreasuryDelta")
    : { type: "HappinessTempBonus", delta: -2, months: 2 } as const;
  if (effect?.type !== "EmploymentTempBonus" && effect?.type !== "HappinessTempBonus") {
    throw new Error("例行议会选项 B 缺少就业或满意度政策");
  }
  const policy: ActivePolicy = {
    group: effect.type === "EmploymentTempBonus" ? "employment" : "happiness",
    value: effect.type === "EmploymentTempBonus" ? effect.jobs_delta : effect.delta,
    start_tick: tick, expires_at_tick: tick + effect.months * MONTH,
    proposal_id: city?.pending.proposal_id ?? 1,
  };
  await expectPolicies(page, [policy], tick);
  if (city) {
    const duplicate = await request.post(`${KERNEL_API}/proposal_resolve`, {
      data: { proposal_id: city.pending.proposal_id, option: "b" },
    });
    expect(duplicate.ok()).toBe(false);
    expect(await duplicate.json()).toMatchObject({
      code: expect.stringMatching(/\S/), message: expect.stringMatching(/提案.*(不存在|已经处理)/),
    });
    expect(await proposalStatus(request)).toMatchObject({ pending: null, active_policies: [policy] });
  } else {
    await emitFrame(page, { tick: tick + MONTH, month: 3 });
    await expectPolicies(page, [policy], tick + MONTH);
    await emitFrame(page, { tick: tick + 2 * MONTH, month: 4 });
    await expect(page.getByTestId("hud-policy-happiness")).toHaveCount(0);
    await expect(page.getByTestId("hud-active-policies")).toHaveCount(0);
  }
});

async function saveAndReload(page: Page, request: APIRequestContext) {
  const saved = await post<SaveGameResponse>(request, "sim_save_slot", { slot: SLOT });
  expect(saved.slot).toBe(SLOT);
  wroteSlot = true;
  const loaded = await post<LoadGameResponse>(request, "sim_load_slot", { slot: SLOT });
  expect(loaded).toMatchObject({ slot: SLOT, revision: saved.revision, city_id: saved.city_id, tick: saved.tick });
  expect(loaded.snapshot.city_epoch).not.toBe(saved.city_epoch);
  // 直接调 HTTP 读档绕过浏览器桥接，重新挂载页面以载入新会话的完整快照和提案状态。
  const refreshed = page.waitForResponse((response) =>
    response.request().method() === "POST" && response.url().endsWith("/api/proposal_status") && response.ok());
  await page.reload();
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  const status: ProposalStatus = await (await refreshed).json();
  await expect.poll(async () => (await getIpcStats(page)).lastCityEpoch).toBe(loaded.snapshot.city_epoch);
  expect(status.city_epoch).toBe(loaded.snapshot.city_epoch);
  expect(status.pending).toBeNull();
  await expect(page.getByTestId("council-badge")).toBeHidden();
  return status;
}

if (RUN_REAL) {
  test.describe("真内核议会存读档", () => {
    test("未决提案不跨存档", async ({ page, request }) => {
      await openRealCity(page, request);
      await expect(page.getByTestId("council-badge")).toBeVisible();
      const status = await saveAndReload(page, request);
      expect(status.active_policies).toEqual([]);
    });

    test("选项 A 的限时政策跨存档保留原值和到期 Tick", async ({ page, request }) => {
      const { hud, pending } = await openRealCity(page, request);
      await page.getByTestId("council-badge").click();
      await page.getByTestId("council-choose-a").click();
      await expect(page.getByTestId("council-card")).toBeHidden();
      await expect(page.getByTestId("council-badge")).toBeHidden();
      const { active_policies } = await proposalStatus(request);
      expect(active_policies.length).toBeGreaterThan(0);
      for (const policy of active_policies) expect(policy.proposal_id).toBe(pending.proposal_id);
      await expectPolicies(page, active_policies, hud.tick);
      const loaded = await saveAndReload(page, request);
      expect(loaded.active_policies).toEqual(active_policies);
      await expectPolicies(page, active_policies, hud.tick);
    });
  });
}
