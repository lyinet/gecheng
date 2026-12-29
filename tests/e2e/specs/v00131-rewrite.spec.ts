import { once } from "node:events";
import { createServer } from "node:http";
import { expect, test as base, type APIRequestContext, type Page } from "@playwright/test";
import type { MockSimBridgeController } from "../../../packages/shared-protocol/src/bridge";
import type { CommandResult, ProposalStatus, SimCommand, StateFrame } from "../../../packages/shared-protocol/src/generated";
import { getIpcStats, openApp } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const PLACEHOLDER = "demo-token-value";
const MONTH = 300;
const HEADLINES = ["改写热搜甲", "改写热搜乙", "改写热搜丙"] as const;
const PROPOSAL = { topic: "改写提案标题", option_a: "改写选项甲", option_b: "改写选项乙" };
const BACKGROUND = "改写背景";

type MockWindow = typeof window & { __SIMCITY_DEBUG__: { mock: MockSimBridgeController } };
type Call = { kind: "buzz"; tick: number } | { kind: "proposal" };
type Candidate = { template_id: string; text?: string; title?: string };
type Model = {
  baseUrl: string;
  mode: "normal" | "invalid" | "delay";
  calls: Call[];
  replies: Call[];
  selected: Promise<string>;
  release: (templateId: string) => void;
  failed: boolean;
};

async function identifyCall(request: APIRequestContext, candidates: Candidate[]): Promise<Call> {
  if (typeof candidates[0]?.title === "string") return { kind: "proposal" };
  // 请求没有期号。用登记时的整组标题匹配当期或往期，防止同一期重复请求被算成两期。
  const { current_buzz, buzz_history } = await proposalStatus(request);
  const issue = [...buzz_history, current_buzz].find((item) =>
    item && item.headlines.length === candidates.length
    && item.headlines.every((text, index) => text === candidates[index]?.text));
  if (!issue) throw new Error("热搜候选与登记记录不符");
  return { kind: "buzz", tick: issue.tick };
}

function modelServer(model: Model, request: APIRequestContext) {
  return createServer(async (req, res) => {
    if (req.method !== "POST" || req.url !== "/v1/chat/completions") {
      res.writeHead(404).end();
      return;
    }
    try {
      const earliest = Date.now() + 2_000;
      let body = "";
      req.setEncoding("utf8");
      for await (const chunk of req) body += chunk;
      const { messages }: { messages: { role: string; content: string }[] } = JSON.parse(body);
      const user = messages.find((message) => message.role === "user");
      if (!user) throw new Error("缺少用户消息");
      const { candidates }: { candidates: Candidate[] } = JSON.parse(user.content);
      const call = await identifyCall(request, candidates);
      model.calls.push(call);

      // 首月前可独立发刊。立即回复早期请求，避免它占住单飞调度器直到月结。
      if (call.kind === "buzz" && call.tick === MONTH) {
        await model.selected;
        if (model.mode === "delay") {
          await new Promise((resolve) => setTimeout(resolve, Math.max(0, earliest - Date.now())));
        }
      }
      res.once("finish", () => model.replies.push(call));
      if (model.mode === "invalid") {
        res.writeHead(200).end("invalid response");
      } else {
        let content: string;
        if (call.kind === "buzz") {
          const headlines = candidates.map(({ template_id, text }, index) => ({
            template_id, text: call.tick === MONTH ? HEADLINES[index] : text,
          }));
          content = JSON.stringify({ headlines });
        } else {
          // 候选按数据表排序，首项未必是内核选中的模板。
          const selected = await model.selected;
          const match = candidates.find((item) => item.template_id === selected);
          if (!match) throw new Error("本地选定的模板不在候选中");
          content = JSON.stringify({
            template_id: match.template_id, title: PROPOSAL.topic, background: BACKGROUND,
            option_a: PROPOSAL.option_a, option_b: PROPOSAL.option_b,
          });
        }
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ choices: [{ message: { content } }] }));
      }
    } catch {
      model.failed = true;
      res.writeHead(400).end();
    }
  });
}

const test = base.extend<{ model: Model }>({
  model: async ({ request }, use) => {
    let release!: Model["release"];
    const selected = new Promise<string>((resolve) => { release = resolve; });
    const model: Model = {
      baseUrl: "", mode: "normal", calls: [], replies: [], selected, release, failed: false,
    };
    const server = modelServer(model, request);
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    try {
      const address = server.address();
      if (!address || typeof address === "string") throw new Error("无法获取本地模型端口");
      model.baseUrl = `http://127.0.0.1:${address.port}/v1`;
      await use(model);
    } finally {
      const closed = once(server, "close");
      server.close();
      server.closeAllConnections();
      await closed;
    }
  },
});

async function post<T = unknown>(request: APIRequestContext, route: string, data = {}): Promise<T> {
  const response = await request.post(`${KERNEL_API}/${route}`, { data });
  expect(response.ok(), route).toBe(true);
  const body = await response.text();
  expect(body.includes(PLACEHOLDER), route).toBe(false);
  return JSON.parse(body) as T;
}

function proposalStatus(request: APIRequestContext) {
  return post<ProposalStatus>(request, "proposal_status");
}

async function configureModel(page: Page, model: Model) {
  await page.getByTestId("settings-toggle").click();
  const drawer = page.getByTestId("settings-drawer");
  await expect(drawer.getByTestId("ai-key-status")).toContainText("未配置");
  const provider = drawer.getByLabel("厂商");
  const custom = provider.locator("option").filter({ hasText: "自定义" });
  await provider.selectOption({ label: (await custom.innerText()).trim() });
  await drawer.getByLabel(/端点.*base_url/).fill(model.baseUrl);
  await drawer.getByLabel("模型名").fill("sample-setting-value");
  await drawer.getByLabel("每日上限").fill("200");
  await drawer.getByLabel("启用大模型").check();
  await drawer.locator("#ai-settings-key").fill(PLACEHOLDER);
  await drawer.getByTestId("ai-save-config").click();
  await expect(drawer.getByTestId("ai-key-status")).toContainText("已配置");
  await drawer.getByTestId("settings-close").click();
}

async function createCityFromLobby(page: Page, name: string, coastal = false) {
  await page.getByTestId("btn-lobby-new").click();
  await page.getByTestId("lobby-city-name").fill(name);
  if (coastal) await page.getByTestId("lobby-map-coastal_plain").click();
  await page.getByTestId("btn-lobby-create").click();
  await expect(page.getByTestId("hud-city-name")).toHaveAttribute("aria-label", name);
}

function earlierBuzz(local: ProposalStatus): Call[] {
  return local.buzz_history.map(({ tick }) => ({ kind: "buzz", tick }));
}

async function openRealCity(page: Page, request: APIRequestContext, model: Model) {
  if (model.mode === "delay") {
    await page.goto("index.html?backend=http&lobby=1");
    await createCityFromLobby(page, "河畔城");
  } else {
    await page.goto("index.html?backend=http");
  }
  await expect(page.getByTestId("game-canvas")).toBeVisible();
  await expect(page.getByTestId("hud-treasury")).toHaveText("¥50,000");
  expect((await getIpcStats(page)).mode).toBe("http");
  await configureModel(page, model);

  // 与顾问用例共用第 30 行的道路位置，避开滨海平原西北部山地。
  const commands: SimCommand[] = [
    { type: "PlaceBuilding", def_id: "power_coal_s", anchor: { x: 5, y: 28 }, rotation: 0 },
    { type: "PlaceRoadPath", start: { x: 5, y: 30 }, end: { x: 24, y: 30 }, bend: "horizontal_first" },
    { type: "PlaceBuilding", def_id: "water_tower_s", anchor: { x: 25, y: 30 }, rotation: 0 },
    { type: "PlaceZoneRect", zone: "industrial", start: { x: 5, y: 31 }, end: { x: 14, y: 31 } },
    { type: "PlaceZoneRect", zone: "residential", start: { x: 15, y: 31 }, end: { x: 24, y: 31 } },
    { type: "SetBudget", power: 10, water: 10 },
  ];
  for (const command of commands) {
    const { result } = await post<{ result: CommandResult }>(request, "sim_dispatch", { command });
    expect(result, command.type).toMatchObject({ ok: true, rejected_tiles: [] });
  }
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
  if (await page.getByTestId("milestone-ms1").isVisible()) {
    await page.getByTestId("milestone-close").click();
  }
  const local = await proposalStatus(request);
  expect(local.city_epoch).toBe(paused.city_epoch);
  expect(local.pending?.arrived_tick).toBe(MONTH);
  expect(local.current_buzz?.tick).toBe(MONTH);
  // 独立热搜的冷却为 600 Tick，首月前至多一期。月结随提案发刊不受这项冷却限制。
  expect(local.buzz_history.length).toBeLessThanOrEqual(1);
  for (const issue of local.buzz_history) expect(issue.tick).toBeLessThan(MONTH);
  const earlier = earlierBuzz(local);
  await expect.poll(() => model.calls).toEqual([...earlier, { kind: "buzz", tick: MONTH }]);
  expect(model.replies).toEqual(earlier);
  return local;
}

async function releaseAndWait(model: Model, local: ProposalStatus) {
  const expected: Call[] = [...earlierBuzz(local), { kind: "buzz", tick: MONTH }, { kind: "proposal" }];
  model.release(local.pending!.template_id);
  await expect.poll(() => model.replies).toEqual(expected);
  return expected;
}

function expectCompletedCalls(model: Model, expected: Call[]) {
  // 面板刷新后再次核对，补拉本身不应追加远端请求。
  expect(model.calls).toEqual(expected);
  expect(model.replies).toEqual(expected);
  expect(model.failed).toBe(false);
}

function rewritten(local: ProposalStatus): ProposalStatus {
  const { pending, current_buzz } = local;
  if (!pending || !current_buzz) throw new Error("首月缺少提案或热搜");
  return {
    ...local,
    pending: { ...pending, ...PROPOSAL },
    current_buzz: {
      ...current_buzz,
      headlines: current_buzz.headlines.length === 2 ? [HEADLINES[0], HEADLINES[1]] : [...HEADLINES],
    },
  };
}

async function expectPanels(page: Page, status: ProposalStatus) {
  const current = page.getByTestId("opinion-current");
  const card = page.locator("dialog[open]");
  await expect(current).toBeVisible();
  await expect(card).toBeVisible();
  await expect(current.locator("li")).toHaveText(status.current_buzz!.headlines, { timeout: 12_000 });
  const { topic, option_a, option_b } = status.pending!;
  for (const text of [topic, option_a, option_b]) {
    await expect(card).toContainText(text, { timeout: 12_000 });
  }
  await expect(card).not.toContainText(BACKGROUND);
}

async function openPanels(page: Page, local: ProposalStatus) {
  await page.getByTestId("opinion-toggle").click();
  await expect(page.getByTestId("opinion-current").locator("li")).toHaveText(local.current_buzz!.headlines);
  await page.getByTestId("council-badge").click();
  await expectPanels(page, local);
}

// 在响应发出后跨过首次补拉，逐次核对状态，避免只检查写回前的瞬间。
async function expectStableStatus(request: APIRequestContext, expected: ProposalStatus) {
  const until = Date.now() + 2_500;
  for (;;) {
    expect(await proposalStatus(request)).toEqual(expected);
    if (Date.now() >= until) return;
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
}

async function openMock(page: Page) {
  await page.clock.install();
  await openApp(page, "&scenario=pending_proposal");
  expect((await getIpcStats(page)).mode).toBe("mock");
  await expect(page.getByTestId("council-badge")).toBeVisible();
  return page.evaluate(() => (window as MockWindow).__SIMCITY_DEBUG__.mock.getProposalStatus());
}

async function injectRewrite(page: Page, expected: ProposalStatus) {
  await page.evaluate(({ pending, current_buzz }: ProposalStatus) => {
    (window as MockWindow).__SIMCITY_DEBUG__.mock.setProposalStatusOverride({ pending, current_buzz });
  }, expected);
}

if (!RUN_REAL) {
  test("Mock 面板关闭时不增加调用，单独打开议会卡也能补拉", async ({ page }) => {
    const local = await openMock(page);
    const before = await getIpcStats(page);
    await page.clock.fastForward(12_000);
    expect((await getIpcStats(page)).invokeCount).toBe(before.invokeCount);

    await page.getByTestId("council-badge").click();
    const card = page.getByTestId("council-card");
    await expect(card).toContainText(local.pending!.topic);
    await expect(page.getByTestId("opinion-drawer")).toBeHidden();
    await injectRewrite(page, rewritten(local));
    await page.clock.fastForward(2_000);
    await expect(card).toContainText(PROPOSAL.topic);
    await card.getByTestId("council-defer").click();
    await expect(card).toBeHidden();
    const closed = await getIpcStats(page);
    await page.clock.fastForward(12_000);
    expect((await getIpcStats(page)).invokeCount).toBe(closed.invokeCount);
  });

  for (const inject of [true, false]) {
    test(inject ? "Mock 补拉在打开的抽屉和议会卡内更新文案" : "Mock 未改写时补拉后保留本地文案", async ({ page }) => {
      const local = await openMock(page);
      await openPanels(page, local);
      const expected = inject ? rewritten(local) : local;
      if (inject) await injectRewrite(page, expected);
      await page.clock.fastForward(11_000);
      await expectPanels(page, expected);
    });
  }
} else {
  test.beforeEach(async ({ request }) => {
    test.setTimeout(100_000);
    await post(request, "sim_reset");
    await post(request, "ai_clear_key");
  });

  test.afterEach(async ({ request }) => {
    try {
      await post(request, "ai_clear_key");
    } finally {
      await post(request, "sim_reset");
    }
  });

  test("真内核分别改写热搜和选定提案，已打开的面板自动刷新", async ({ page, request, model }) => {
    const local = await openRealCity(page, request, model);
    await openPanels(page, local);
    const calls = await releaseAndWait(model, local);
    const expected = rewritten(local);
    await expect.poll(() => proposalStatus(request)).toEqual(expected);
    await expectPanels(page, expected);
    expectCompletedCalls(model, calls);
  });

  test("真内核收到非 JSON 响应后两处都保留本地文案", async ({ page, request, model }) => {
    model.mode = "invalid";
    const local = await openRealCity(page, request, model);
    await openPanels(page, local);
    const calls = await releaseAndWait(model, local);
    await expectStableStatus(request, local);
    await expectPanels(page, local);
    expectCompletedCalls(model, calls);
  });

  test("真内核切城后丢弃旧城迟到的改写", async ({ page, request, model }) => {
    model.mode = "delay";
    const local = await openRealCity(page, request, model);
    await page.getByTestId("btn-open-lobby").click();
    const confirm = page.getByTestId("btn-lobby-return-confirm");
    const create = page.getByTestId("btn-lobby-new");
    await expect(confirm.or(create).first()).toBeVisible();
    if (await confirm.isVisible()) await confirm.click();
    await createCityFromLobby(page, "海风城", true);
    const next = await proposalStatus(request);
    expect(next.city_epoch).not.toBe(local.city_epoch);
    expect(next).toMatchObject({ pending: null, current_buzz: null, buzz_history: [] });
    expect(model.replies).toEqual(earlierBuzz(local));
    model.release(local.pending!.template_id);
    await expect.poll(() => model.replies).toContainEqual({ kind: "buzz", tick: MONTH });
    await expectStableStatus(request, next);
    await page.getByTestId("opinion-toggle").click();
    await expect(page.getByTestId("opinion-empty")).toBeVisible();
    await expect(page.getByTestId("opinion-drawer")).not.toContainText(HEADLINES[0]);
    await expect(page.getByTestId("council-badge")).toBeHidden();
    expect(model.failed).toBe(false);
  });
}
