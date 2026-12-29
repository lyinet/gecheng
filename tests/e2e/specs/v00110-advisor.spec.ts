import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import type { SimCommand, StateFrame } from "../../../packages/shared-protocol/src/generated";
import { canvasCenter, emitFrame, getIpcStats, openApp, roadTile, tileIndex, zoneTile } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const RECOMMEND = { x: 7, y: 9 };
const ALERT = { x: 45, y: 42 };
type Scenario = "deficit" | "bankrupt" | "highlights";

const ms1 = { population: 100, milestoneMask: 1, unemploymentBp: 10_000 };
const deficit = {
  ...ms1, tick: 600, month: 3, treasuryCents: 3_767_800, lastMonthNetCents: -36_000,
  finance: { deficit_warning: true },
  monthlyRecords: [7_800, 18_000].map((tax, index) => ({
    year: 1, month: index + 1, residential_tax_cents: tax, commercial_tax_cents: 0,
    industrial_tax_cents: 0, road_upkeep_cents: 54_000, net_cents: tax - 54_000,
  })),
};

async function resetCity(request: APIRequestContext) {
  const response = await request.post(`${KERNEL_API}/sim_reset`, { data: {} });
  expect(response.ok(), "真内核服务未就绪").toBe(true);
}

test.afterEach(async ({ request }) => {
  if (RUN_REAL) await resetCity(request);
});

async function dispatch(request: APIRequestContext, command: SimCommand): Promise<StateFrame> {
  const response = await request.post(`${KERNEL_API}/sim_dispatch`, { data: { command } });
  expect(response.ok(), command.type).toBe(true);
  const { result, frame } = await response.json();
  expect(result, command.type).toMatchObject({ ok: true, rejected_tiles: [] });
  return frame;
}

async function setSpeed(request: APIRequestContext, speed: "x4" | "paused"): Promise<StateFrame> {
  const response = await request.post(`${KERNEL_API}/sim_set_speed`, { data: { speed } });
  expect(response.ok()).toBe(true);
  return response.json();
}

// 只取新增帧，避免每轮查询都拉取 4096 格。等浏览器也收到暂停帧再操作草案。
async function advanceTo(page: Page, request: APIRequestContext, tick: number) {
  let latest = await setSpeed(request, "x4");
  await expect.poll(async () => {
    const response = await request.get(`${KERNEL_API}/sim_frames?after_seq=${latest.state_seq}`);
    expect(response.ok()).toBe(true);
    const { frames }: { frames: StateFrame[] } = await response.json();
    latest = frames.at(-1) ?? latest;
    return latest.hud.tick;
  }, { timeout: 60_000, intervals: [500] }).toBeGreaterThanOrEqual(tick);
  const paused = await setSpeed(request, "paused");
  await expect.poll(async () => (await getIpcStats(page)).lastStateSeq).toBe(paused.state_seq);
  await expect(page.getByTestId("speed-paused")).toHaveAttribute("data-active", "true");
  return paused.hud;
}

async function buildCity(request: APIRequestContext, scenario: Scenario) {
  // 10 格住宅在首月入住 100 人，远离煤电污染。无岗位触发 A08，首个临路空地是 (7, 9)。
  await dispatch(request, {
    type: "PlaceBuilding", def_id: "power_coal_s", anchor: { x: 5, y: 8 }, rotation: 0,
  });
  await dispatch(request, {
    type: "PlaceRoadPath", start: { x: 5, y: 10 }, end: { x: 24, y: 10 }, bend: "horizontal_first",
  });
  await dispatch(request, {
    type: "PlaceBuilding", def_id: "water_tower_s", anchor: { x: 25, y: 10 }, rotation: 0,
  });
  await dispatch(request, {
    type: "PlaceZoneRect", zone: "residential", start: { x: 15, y: 11 }, end: { x: 24, y: 11 },
  });
  if (scenario === "highlights") {
    await dispatch(request, { type: "PlaceZoneRect", zone: "commercial", start: ALERT, end: ALERT });
  } else if (scenario === "bankrupt") {
    // 另花 ¥37,400，余 ¥100。首月维护费 ¥2,248，计入 MS1 补贴后仍会破产。
    for (const x of [0, 2, 4, 6]) {
      await dispatch(request, {
        type: "PlaceBuilding", def_id: "power_coal_s", anchor: { x, y: 50 }, rotation: 0,
      });
    }
    await dispatch(request, {
      type: "PlaceRoadPath", start: { x: 0, y: 49 }, end: { x: 53, y: 49 }, bend: "horizontal_first",
    });
  }
}

async function openCity(page: Page, request: APIRequestContext, scenario: Scenario) {
  if (RUN_REAL) {
    test.setTimeout(100_000);
    await resetCity(request);
    await page.goto("index.html?backend=http");
    await expect(page.getByTestId("game-canvas")).toBeVisible();
    await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  } else {
    await openApp(page, scenario === "highlights" ? "&scenario=advisor_highlights" : "");
  }
  const toggle = page.getByTestId("advisor-toggle");
  await expect(toggle).toHaveCount(0);
  expect((await getIpcStats(page)).mode).toBe(RUN_REAL ? "http" : "mock");

  let tick = scenario === "deficit" ? deficit.tick : 300;
  if (RUN_REAL) {
    await buildCity(request, scenario);
    const hud = await advanceTo(page, request, tick);
    tick = hud.tick;
    expect(hud.milestone_mask & 1).toBe(1);
    if (scenario === "deficit") {
      expect(hud.treasury_cents).toBeGreaterThan(0);
      const months = hud.monthly_records.slice(-2);
      expect(months).toHaveLength(2);
      for (const month of months) {
        expect(month.net_cents).toBeLessThan(0);
        expect(month.road_upkeep_cents).toBeGreaterThan(month.residential_tax_cents +
          month.commercial_tax_cents + month.industrial_tax_cents + month.ai_tax_cents);
      }
    } else if (scenario === "bankrupt") {
      expect(hud.is_bankrupt).toBe(true);
    }
  } else if (scenario === "deficit") {
    await emitFrame(page, deficit);
  } else if (scenario === "bankrupt") {
    await emitFrame(page, {
      ...ms1, tick, month: 2, treasuryCents: -107_000, lastMonthNetCents: -217_000,
      finance: { is_bankrupt: true, deficit_warning: true },
    });
  } else {
    await emitFrame(page, {
      ...ms1, tick, month: 2,
      tiles: [roadTile(tileIndex({ x: 7, y: 10 })), zoneTile(tileIndex(ALERT), 0, "commercial")],
    });
  }
  await expect(page.getByTestId("hud-population")).toHaveText("100");
  await expect(page.getByTestId("milestone-ms1")).toBeVisible();
  await page.getByTestId("milestone-close").click();
  await expect(toggle).toHaveText("AI 顾问");
  await toggle.click();
  await expect(page.getByTestId("advisor-drawer")).toBeVisible();
  await expect(page.getByTestId("advisor-mode-badge")).toHaveText("本地规则模式");
  return tick;
}

async function expectFinances(page: Page, tax: number, budget: number) {
  await page.getByTestId("finance-entry").click();
  for (const field of ["tax-r", "tax-c", "tax-i"]) {
    await expect(page.getByTestId(`finance-${field}`)).toHaveValue(String(tax));
  }
  for (const field of ["budget-power", "budget-water"]) {
    await expect(page.getByTestId(`finance-${field}`)).toHaveValue(String(budget));
  }
  await page.getByTestId("finance-close").click();
}

async function diagnoseDeficit(page: Page) {
  const query = page.getByTestId("advisor-query-diagnose_bottleneck");
  await expect(query).toHaveText("排查当前最大经营瓶颈");
  await query.click();
  await expect(page.getByTestId("advisor-summary")).toContainText("维护费过高");
  await expect(page.getByTestId("advisor-rule-A02")).toContainText("A02 · 维护费过高");
  await expect(page.getByTestId("advisor-card-A02").getByLabel("改动前 → 改动后")).toBeVisible();
  await expect(page.getByTestId("advisor-change-A02-budget_power")).toContainText("100% → 80%");
  await expect(page.getByTestId("advisor-change-A02-budget_water")).toContainText("100% → 80%");
}

async function diagnoseBankruptcy(page: Page) {
  await page.getByTestId("advisor-query-optimize_finances").click();
  await expect(page.getByTestId("advisor-rule-A01")).toContainText("已破产，先止血");
  for (const field of ["tax_r", "tax_c", "tax_i"]) {
    await expect(page.getByTestId(`advisor-change-A01-${field}`)).toContainText("9% → 11%");
  }
}

// 按钮禁用后，用相同 ID 直接向真内核重试，核对草案在服务端也已不可执行。
async function expectRejected(request: APIRequestContext, draftId: number, status: "ignored" | "applied" | "expired") {
  const response = await request.post(`${KERNEL_API}/advisor_apply_draft`, { data: { draft_id: draftId } });
  expect(response.ok()).toBe(true);
  expect(await response.json()).toEqual({ type: "Rejected", status });
}

for (const { scenario, rule, diagnose, tax, budget } of [
  { scenario: "deficit", rule: "A02", diagnose: diagnoseDeficit, tax: 9, budget: 80 },
  { scenario: "bankrupt", rule: "A01", diagnose: diagnoseBankruptcy, tax: 11, budget: 70 },
] as const) {
  test(`MS1 后 ${rule} 预览和忽略均不改城，连点确认只生效一次`, async ({ page, request }) => {
    await openCity(page, request, scenario);
    const card = page.getByTestId(`advisor-card-${rule}`);
    const apply = page.getByTestId(`advisor-apply-${rule}`);
    const toggle = page.getByTestId("advisor-toggle");
    const hud = page.locator(".hud-bar");
    const original = await hud.innerText();
    const { lastStateSeq, stateFrameCount, dispatchCount } = await getIpcStats(page);
    const expectUnchanged = async () => {
      await expect(hud).toHaveText(original, { useInnerText: true });
      expect(await getIpcStats(page)).toMatchObject({ lastStateSeq, stateFrameCount, dispatchCount });
      await expectFinances(page, 9, 100);
    };

    await diagnose(page);
    await expect(apply).toBeEnabled();
    const ignoredId = Number(await card.getAttribute("data-draft-id"));
    await expectUnchanged();

    await toggle.click();
    await expect(card).toHaveAttribute("data-draft-id", String(ignoredId));
    await page.getByTestId(`advisor-ignore-${rule}`).click();
    await expect(card.getByRole("status")).toHaveText("已忽略");
    await expect(apply).toBeDisabled();
    if (RUN_REAL) await expectRejected(request, ignoredId, "ignored");
    await expectUnchanged();

    await toggle.click();
    await diagnose(page);
    await expect(apply).toBeEnabled();
    const draftId = Number(await card.getAttribute("data-draft-id"));
    expect(draftId).toBeGreaterThan(ignoredId);
    const before = await getIpcStats(page);
    const [response] = await Promise.all([
      RUN_REAL ? page.waitForResponse("**/api/advisor_apply_draft") : null,
      apply.dblclick(),
    ]);
    await expect(card.getByRole("status")).toHaveText("已执行");
    await expect(apply).toBeDisabled();
    if (response) {
      expect(response.request().postDataJSON()).toEqual({ draft_id: draftId });
      expect(await response.json()).toMatchObject({
        type: "Applied", command: { ok: true, state_seq: lastStateSeq + 1 },
      });
      await expectRejected(request, draftId, "applied");
    }
    await expect.poll(async () => (await getIpcStats(page)).lastStateSeq).toBe(lastStateSeq + 1);
    expect(await getIpcStats(page)).toMatchObject({
      invokeCount: before.invokeCount + 1, stateFrameCount: stateFrameCount + 1, dispatchCount,
    });
    await expectFinances(page, tax, budget);
  });
}

test("同一张 A02 重开后读取最新拨款，超过 900 Tick 自动过期且不再允许确认", async ({ page, request }) => {
  const created = await openCity(page, request, "deficit");
  await diagnoseDeficit(page);
  const card = page.getByTestId("advisor-card-A02");
  const apply = page.getByTestId("advisor-apply-A02");
  const draftId = Number(await card.getAttribute("data-draft-id"));
  await page.getByTestId("advisor-close").click();

  const changed = { ...deficit, finance: { ...deficit.finance, budget_power: 90, budget_water: 90 } };
  if (RUN_REAL) {
    const frame = await dispatch(request, { type: "SetBudget", power: 90, water: 90 });
    await expect.poll(async () => (await getIpcStats(page)).lastStateSeq).toBe(frame.state_seq);
  } else {
    await emitFrame(page, changed);
  }
  await expectFinances(page, 9, 90);
  await page.getByTestId("advisor-toggle").click();
  await expect(card).toHaveAttribute("data-draft-id", String(draftId));
  await expect(page.getByTestId("advisor-change-A02-budget_power")).toContainText("90% → 80%");
  await expect(page.getByTestId("advisor-change-A02-budget_water")).toContainText("90% → 80%");
  await expect(apply).toBeEnabled();

  const before = await getIpcStats(page);
  if (RUN_REAL) {
    await advanceTo(page, request, created + 901);
  } else {
    const date = page.getByTestId("hud-date");
    const start = await date.innerText();
    await emitFrame(page, { ...changed, tick: created + 899, month: 5, day: 30 });
    await expect(date).not.toHaveText(start);
    await expect(apply).toBeEnabled();
    await emitFrame(page, { ...changed, tick: created + 900, month: 6 });
    await expect(card.getByRole("status")).toHaveText("已过期");
    await emitFrame(page, { ...changed, tick: created + 901, month: 6 });
  }
  await expect(card.getByRole("status")).toHaveText("已过期");
  await expect(apply).toBeDisabled();
  await expect(page.getByTestId("advisor-ignore-A02")).toBeDisabled();
  const after = await getIpcStats(page);
  expect(after.stateFrameCount).toBeGreaterThan(before.stateFrameCount);
  expect(after.invokeCount).toBe(before.invokeCount);
  if (RUN_REAL) await expectRejected(request, draftId, "expired");
  await expectFinances(page, 9, 90);
});

test("A08 青色推荐与 A14 橙红告警飞至目标并互相替换，抽屉和提示条均可清除", async ({ page, request }) => {
  await openCity(page, request, "highlights");
  const canvas = page.getByTestId("game-canvas");
  const drawer = page.getByTestId("advisor-drawer");
  const bar = page.getByTestId("advisor-highlight-bar");
  const hud = page.locator(".hud-bar");
  const original = await hud.innerText();
  const before = await getIpcStats(page);
  await page.getByTestId("advisor-query-recommend_expansion").click();
  await expect(page.getByTestId("advisor-rule-A08")).toContainText("岗位不够");
  await expect(page.getByTestId("advisor-rule-A14")).toContainText("区划没连路");
  await expect(drawer.locator("[data-draft-id]")).toHaveCount(0);
  await expect(canvas).not.toHaveAttribute("data-advisor-highlight", /.*/);

  async function locate(rule: "A08" | "A14") {
    const kind = rule === "A08" ? "recommend" : "alert";
    const { x, y } = rule === "A08" ? RECOMMEND : ALERT;
    const button = page.getByTestId(`advisor-highlight-${rule}`);
    await expect(button).toHaveText("定位查看");
    await button.click();
    await expect(button).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByTestId(`advisor-card-${rule}`)).toHaveAttribute("data-highlight", kind);
    await expect.poll(async () => JSON.parse(await canvas.getAttribute("data-advisor-highlight") ?? "null"))
      .toEqual({ kind, x, y, width: 1, height: 1 });
    // HTTP 模式镜头有阻尼，等待画布中心实际命中目标格。
    const center = await canvasCenter(page);
    await page.mouse.move(center.x, center.y);
    await expect(page.locator(".hover-pill")).toContainText(`(${x}, ${y})`);
  }

  await locate("A08");
  await locate("A14");
  await expect(page.getByTestId("advisor-highlight-A08")).toHaveAttribute("aria-pressed", "false");
  await drawer.getByTestId("advisor-clear-highlight").click();
  await expect(canvas).not.toHaveAttribute("data-advisor-highlight", /.*/);
  await expect(drawer.getByTestId("advisor-clear-highlight")).toHaveCount(0);

  await locate("A08");
  await page.getByTestId("advisor-close").click();
  await expect(bar).toContainText("已高亮 · 商业区选址");
  await expect(canvas).toHaveAttribute("data-advisor-highlight", /recommend/);
  await bar.getByTestId("advisor-clear-highlight").click();
  await expect(bar).toHaveCount(0);
  await expect(canvas).not.toHaveAttribute("data-advisor-highlight", /.*/);
  await expect(hud).toHaveText(original, { useInnerText: true });
  // 除诊断外没有预览、派发或状态帧。
  expect(await getIpcStats(page)).toMatchObject({
    invokeCount: before.invokeCount + 1, dispatchCount: before.dispatchCount,
    stateFrameCount: before.stateFrameCount, lastStateSeq: before.lastStateSeq,
  });
  await expectFinances(page, 9, 100);
});
