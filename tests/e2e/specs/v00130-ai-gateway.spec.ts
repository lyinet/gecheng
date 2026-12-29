import { once } from "node:events";
import { readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { expect, test as base, type APIRequestContext, type Page } from "@playwright/test";
import type {
  AdvisorFreeQuestionResponse, AiCityQuotaStatus, AiConfigView, CommandResult, SimCommand, StateFrame,
} from "../../../packages/shared-protocol/src/generated";
import { emitFrame, getIpcStats, openApp } from "../support";

const RUN_REAL = process.env.SIMCITY_BROWSER_HTTP === "1";
const HTTP_PORT = process.env.SIMCITY_HTTP_PORT ?? "8787";
const KERNEL_API = `http://127.0.0.1:${HTTP_PORT}/api`;
const PLACEHOLDER = "demo-token-value";
const QUESTION = "如何改善供电？";
const SUMMARY = "请先检查沿海变电站的负荷。";
const LOCAL = "本地规则模式";
const MONTH = 300;
const ms1 = { population: 100, milestoneMask: 1, unemploymentBp: 10_000 };

type Model = {
  baseUrl: string;
  mode: "normal" | "unauthorized" | "rateLimited" | "disconnect" | "invalid" | "delay";
  calls: number;
  release?: () => void;
};

function modelServer(model: Model) {
  return createServer((req, res) => {
    req.resume();
    if (req.method !== "POST" || req.url !== "/v1/chat/completions") {
      res.writeHead(404).end();
      return;
    }
    model.calls++;
    const reply = () => {
      const content = JSON.stringify({ summary: SUMMARY, actions: [] });
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ choices: [{ message: { content } }] }));
    };
    switch (model.mode) {
      case "normal":
        reply();
        break;
      case "unauthorized":
        res.writeHead(401).end();
        break;
      case "rateLimited":
        res.writeHead(429).end();
        break;
      case "disconnect":
        req.socket.destroy();
        break;
      case "invalid":
        res.writeHead(200).end("invalid response");
        break;
      case "delay": {
        // 切城用例至少延迟 2 秒且等新城就绪。超时用例不主动放行。
        const earliest = Date.now() + 2_000;
        let timer = setTimeout(reply, 10_000);
        model.release = () => {
          clearTimeout(timer);
          timer = setTimeout(reply, Math.max(0, earliest - Date.now()));
        };
        res.once("close", () => clearTimeout(timer));
        break;
      }
    }
  });
}

const test = base.extend<{ model: Model }>({
  model: async ({ page }, use) => {
    // 立即读取响应，只保留检查结果，避免失败报告输出响应原文。
    const checks: Promise<string | null>[] = [];
    page.on("response", (response) => {
      const path = new URL(response.url()).pathname;
      if (!path.startsWith("/api/") || response.request().method() === "OPTIONS") return;
      checks.push(response.text().then(
        (body) => body.includes(PLACEHOLDER) ? path : null,
        () => `无法读取响应 ${path}`,
      ));
    });

    const model: Model = { baseUrl: "http://127.0.0.1:9/v1", mode: "normal", calls: 0 };
    if (RUN_REAL) {
      const server = modelServer(model);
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
    } else {
      await use(model);
    }
    expect((await Promise.all(checks)).filter(Boolean)).toEqual([]);
  },
});

async function post<T = unknown>(request: APIRequestContext, route: string, data = {}): Promise<T> {
  const response = await request.post(`${KERNEL_API}/${route}`, { data });
  expect(response.ok(), route).toBe(true);
  const body = await response.text();
  expect(body.includes(PLACEHOLDER), route).toBe(false);
  return JSON.parse(body) as T;
}

if (RUN_REAL) {
  test.beforeEach(async ({ request }) => {
    // 切城场景需要分别推进两座城的首月。
    test.setTimeout(150_000);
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
}

async function openCity(page: Page) {
  if (RUN_REAL) {
    await page.goto("index.html?backend=http");
    await expect(page.getByTestId("game-canvas")).toBeVisible();
  } else {
    await openApp(page);
    expect((await getIpcStats(page)).mode).toBe("mock");
  }
}

async function saveModel(page: Page, request: APIRequestContext, model: Model) {
  await page.getByTestId("settings-toggle").click();
  const drawer = page.getByTestId("settings-drawer");
  await expect(drawer).toBeVisible();
  const status = drawer.getByTestId("ai-key-status");
  await expect(status).toHaveText("未配置");
  await drawer.getByLabel("厂商").selectOption("custom");
  await drawer.getByLabel("端点（base_url）").fill(model.baseUrl);
  await drawer.getByLabel("模型名").fill("demo-model");
  const password = drawer.locator("#ai-settings-key");
  await expect(password).toHaveAttribute("type", "password");
  await password.fill(PLACEHOLDER);
  await drawer.getByTestId("ai-save-config").click();
  await expect(drawer.getByRole("status")).toHaveText("已保存");
  await expect(status).toHaveText("已配置");
  await expect(password).toHaveValue("");
  await expect(drawer.getByRole("switch")).toBeChecked();

  expect((await page.content()).includes(PLACEHOLDER)).toBe(false);
  const leaks = await page.evaluate((value) => {
    // HTML 序列化不一定包含表单控件当前的 value。
    const fields = document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>(
      "input, textarea, select",
    );
    return {
      fields: Array.from(fields).some((field) => field.value.includes(value)),
      local: JSON.stringify(localStorage).includes(value),
      session: JSON.stringify(sessionStorage).includes(value),
    };
  }, PLACEHOLDER);
  expect(leaks).toEqual({ fields: false, local: false, session: false });
  if (RUN_REAL) {
    const view = await post<AiConfigView>(request, "ai_get_config");
    expect(view.key_configured).toBe(true);
    expect(view).not.toHaveProperty("api_key");
    expect(view.config).toMatchObject({
      enabled: true, preset: "custom", base_url: model.baseUrl, model: "demo-model",
    });
  }
  return drawer;
}

async function closeSettings(page: Page) {
  await page.getByTestId("settings-close").click();
  await expect(page.getByTestId("settings-drawer")).toBeHidden();
}

async function unlockAdvisor(page: Page, request: APIRequestContext) {
  if (RUN_REAL) {
    // 滨海平原的 (10, 10) 是山地。把顾问用例的布局整体南移 20 格，两张地图均可建。
    const commands: SimCommand[] = [
      { type: "PlaceBuilding", def_id: "power_coal_s", anchor: { x: 5, y: 28 }, rotation: 0 },
      { type: "PlaceRoadPath", start: { x: 5, y: 30 }, end: { x: 24, y: 30 }, bend: "horizontal_first" },
      { type: "PlaceBuilding", def_id: "water_tower_s", anchor: { x: 25, y: 30 }, rotation: 0 },
      { type: "PlaceZoneRect", zone: "residential", start: { x: 15, y: 31 }, end: { x: 24, y: 31 } },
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
    expect(paused.hud.milestone_mask & 1).toBe(1);
    await expect.poll(async () => (await getIpcStats(page)).lastStateSeq).toBe(paused.state_seq);
    await expect(page.getByTestId("speed-paused")).toHaveAttribute("data-active", "true");
  } else {
    await emitFrame(page, { ...ms1, tick: MONTH, month: 2 });
  }
  await expect(page.getByTestId("hud-population")).toHaveText("100");
  if (await page.getByTestId("milestone-ms1").isVisible()) {
    await page.getByTestId("milestone-close").click();
  }
  await expect(page.getByTestId("advisor-toggle")).toBeVisible();
}

async function openAdvisor(page: Page, request: APIRequestContext) {
  await unlockAdvisor(page, request);
  await page.getByTestId("advisor-toggle").click();
  await expect(page.getByTestId("advisor-free-input")).toBeVisible();
}

async function submitQuestion(page: Page) {
  await page.getByTestId("advisor-free-input").fill(QUESTION);
  await page.getByTestId("advisor-free-submit").click();
}

async function ask(page: Page, badge: string, answer: string | RegExp = /\S/) {
  await submitQuestion(page);
  await expect(page.getByTestId("advisor-mode-badge")).toHaveText(badge, { timeout: 12_000 });
  const result = page.getByTestId("advisor-free-answer");
  await expect(result).toBeVisible();
  await expect(result.locator("p")).toHaveText([QUESTION, answer]);
  if (badge.startsWith(LOCAL)) await expect(result).not.toContainText(SUMMARY);
}

test("模型设置保存后不回显，测试连接计次，清除后自由提问走本地规则", async ({ page, request, model }) => {
  await openCity(page);
  const drawer = await saveModel(page, request, model);
  const notice = drawer.getByRole("status");
  const usage = drawer.getByTestId("ai-usage-today");
  const probe = drawer.getByTestId("ai-test-connection");
  await expect(probe).toBeEnabled();
  const before = (await usage.innerText()).match(/^今日已用 (\d+) \/ (\d+) 次$/);
  if (!before) throw new Error("无法读取今日用量");
  await probe.click();
  await expect(notice).toHaveText(/^连接成功 · 延迟 \d+ ms$/);
  await expect(usage).toHaveText(`今日已用 ${Number(before[1]) + 1} / ${before[2]} 次`);
  if (RUN_REAL) expect(model.calls).toBe(1);

  await drawer.getByTestId("ai-clear-key").click();
  await expect(notice).toHaveText("已清除 Key");
  await expect(drawer.getByTestId("ai-key-status")).toHaveText("未配置");
  await probe.click();
  await expect(notice).toHaveText("未配置");
  await closeSettings(page);
  await openAdvisor(page, request);
  await ask(page, LOCAL);
  if (RUN_REAL) expect(model.calls).toBe(1);
});

async function createCity(page: Page, name: string) {
  await expect(page.getByTestId("launch-lobby")).toBeVisible();
  await page.getByTestId("btn-lobby-new").click();
  await page.getByTestId("lobby-city-name").fill(name);
  const map = page.getByTestId("lobby-map-coastal_plain");
  await map.click();
  await expect(map).toHaveAttribute("aria-pressed", "true");
  await page.getByTestId("btn-lobby-create").click();
  await expect(page.getByTestId("launch-lobby")).toBeHidden();
  await expect(page.getByTestId("hud-city-name")).toHaveText(name);
}

async function openFirstCity(page: Page, request: APIRequestContext, model: Model) {
  await page.goto(RUN_REAL ? "index.html?backend=http&lobby=1" : "index.html?e2e=1&lobby=1");
  await createCity(page, "海云城");
  if (RUN_REAL) {
    await saveModel(page, request, model);
    await closeSettings(page);
  }
  await openAdvisor(page, request);
}

async function switchCity(page: Page) {
  await page.getByTestId("advisor-close").click();
  await page.getByTestId("btn-open-lobby").click();
  const lobby = page.getByTestId("launch-lobby");
  const confirm = page.getByTestId("lobby-return-confirm");
  await expect.poll(async () => await lobby.isVisible() || await confirm.isVisible()).toBe(true);
  if (await confirm.isVisible()) await page.getByTestId("btn-lobby-return-confirm").click();
  await createCity(page, "海风城");
}

async function expectFreshAdvisor(page: Page, request: APIRequestContext) {
  await openAdvisor(page, request);
  await expect(page.getByTestId("advisor-free-answer")).toHaveCount(0);
  await expect(page.getByTestId("advisor-mode-badge")).toHaveText(LOCAL);
}

test("从大厅再建一城后清除上一座城的回答并重置角标", async ({ page, request, model }) => {
  await openFirstCity(page, request, model);
  if (RUN_REAL) await ask(page, "大模型模式", SUMMARY);
  else await ask(page, LOCAL);
  await switchCity(page);
  await expectFreshAdvisor(page, request);
});

async function openRemoteAdvisor(page: Page, request: APIRequestContext, model: Model) {
  await openCity(page);
  await saveModel(page, request, model);
  await closeSettings(page);
  await openAdvisor(page, request);
}

if (RUN_REAL) {
  test.describe("真内核 AI 网关", () => {
    test("返回模型摘要，鉴权失败、断连、格式错误和限流时退回本地规则", async ({ page, request, model }) => {
      await openRemoteAdvisor(page, request, model);
      await ask(page, "大模型模式", SUMMARY);
      for (const [mode, reason] of [
        ["unauthorized", "鉴权失败"],
        ["disconnect", "连接失败"],
        ["invalid", "格式错误"],
        ["rateLimited", "额度用完"],
      ] as const) {
        const previous = model.calls;
        model.mode = mode;
        await ask(page, `${LOCAL} · ${reason}`);
        expect(model.calls).toBeGreaterThan(previous);
      }
    });

    test("模型超过总时限后显示超时角标", async ({ page, request, model }) => {
      await openRemoteAdvisor(page, request, model);
      model.mode = "delay";
      await ask(page, `${LOCAL} · 超时`);
      expect(model.calls).toBeGreaterThan(0);
    });

    test("提问在途时切城，迟到响应只标识旧纪元且不展示", async ({ page, request, model }) => {
      await openFirstCity(page, request, model);
      model.mode = "delay";
      const pending = page.waitForResponse((response) =>
        response.request().method() === "POST" && response.url().endsWith("/api/advisor_free_question"),
      );
      await submitQuestion(page);
      await expect.poll(() => Boolean(model.release)).toBe(true);
      await switchCity(page);
      // 新城已切换纪元，先让旧请求返回，避免新城推进首月耗尽网关时限。
      model.release?.();
      const response = await pending;
      const stale: AdvisorFreeQuestionResponse = await response.json();
      expect(stale).toEqual({
        city_epoch: response.request().postDataJSON().city_epoch,
        mode: "local_rules",
        answer: "",
      });
      await expectFreshAdvisor(page, request);
    });

    const aiDir = process.env.SIMCITY_AI_DIR;
    if (aiDir) {
      test("本城累计 Token 达到上限后直接使用本地规则", async ({ page, request, model }) => {
        await openRemoteAdvisor(page, request, model);
        // 先正常提问，让内核在全新的专用目录里创建额度文件。
        await ask(page, "大模型模式", SUMMARY);
        const status = await post<AiCityQuotaStatus>(request, "ai_city_quota_status");
        expect(status.token_limit).toBe(200_000);
        expect(status.exhausted).toBe(false);
        const path = join(aiDir, "ai-quota.dev.json");
        const original = await readFile(path, "utf8");
        const quota = JSON.parse(original);
        const city = quota.cities[status.city_id];
        quota.cities[status.city_id] = { ...city, tokens_used: 200_000 };
        const previous = model.calls;
        try {
          await writeFile(path, JSON.stringify(quota));
          await ask(page, `${LOCAL} · 本城额度用完`);
          expect(model.calls).toBe(previous);
        } finally {
          await writeFile(path, original);
        }
      });
    }
  });
}
