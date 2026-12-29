import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";
import type {
  AdvisorFreeQuestionRequest,
  AdvisorFreeQuestionResponse,
} from "@gecheng/shared-protocol";
import { AdvisorDrawer } from "../../apps/desktop/src/advisor-panel";
import {
  createFreeQuestionController,
  EMPTY_FREE_QUESTION,
  freeQuestionBadge,
  validateFreeQuestionText,
  type FreeQuestionView,
} from "../../apps/desktop/src/advisor-free-question";
import { EMPTY_ADVISOR } from "../../apps/desktop/src/advisor-ui";

const requireDesktop = createRequire(new URL("../../apps/desktop/package.json", import.meta.url));
const { createElement } = requireDesktop("react");
const { renderToStaticMarkup } = requireDesktop("react-dom/server");

function createPublisher() {
  let latest: FreeQuestionView = EMPTY_FREE_QUESTION;
  const publish = vi.fn((next: FreeQuestionView) => { latest = next; });
  return { publish, getView: () => latest };
}

function renderFreeQuestion(view: FreeQuestionView): string {
  return renderToStaticMarkup(createElement(AdvisorDrawer, {
    view: EMPTY_ADVISOR,
    tick: 0,
    onDiagnose: () => {},
    onDecide: () => {},
    onRefresh: () => {},
    onClose: () => {},
    freeQuestion: {
      view,
      onInput: () => {},
      onSubmit: () => {},
    },
  }));
}

describe("advisor free question controller", () => {
  it("rejects empty and whitespace-only questions without calling the bridge", async () => {
    const bridge = vi.fn(async (): Promise<AdvisorFreeQuestionResponse> => ({
      city_epoch: 1,
      mode: "local_rules",
      answer: "本地建议。",
    }));
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 1, publisher.publish);

    controller.setInput("");
    await controller.submit();
    expect(publisher.getView().error).toBe("问题须为 1 至 200 字");
    controller.setInput("  \t ");
    await controller.submit();

    expect(bridge).not.toHaveBeenCalled();
    expect(publisher.getView().error).toBe("问题须为 1 至 200 字");
  });

  it("trims one character and accepts exactly 200 Unicode characters", async () => {
    const bridge = vi.fn(async (request: AdvisorFreeQuestionRequest): Promise<AdvisorFreeQuestionResponse> => ({
      city_epoch: request.city_epoch,
      mode: "local_rules",
      answer: "本地建议。",
      fallback_reason: "not_configured",
    }));
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 8, publisher.publish);
    const twoHundredEmoji = "🙂".repeat(200);

    controller.setInput(" x ");
    await controller.submit();
    expect(bridge).toHaveBeenNthCalledWith(1, { question: "x", city_epoch: 8 });
    expect(validateFreeQuestionText(twoHundredEmoji)).toBe(twoHundredEmoji);
    expect(validateFreeQuestionText("🙂".repeat(201))).toBe("问题须为 1 至 200 字");
    controller.setInput(` ${"🙂".repeat(201)} `);
    await controller.submit();
    expect(bridge).toHaveBeenCalledTimes(1);

    controller.reset();
    controller.setInput(` ${twoHundredEmoji} `);
    await controller.submit();
    expect(bridge).toHaveBeenNthCalledWith(2, { question: twoHundredEmoji, city_epoch: 8 });
    expect([...bridge.mock.calls[1][0].question]).toHaveLength(200);
  });

  it("sends the current epoch and ignores repeated submits while busy", async () => {
    let resolveResponse: (response: AdvisorFreeQuestionResponse) => void = () => {};
    const bridge = vi.fn(() => new Promise<AdvisorFreeQuestionResponse>((resolve) => {
      resolveResponse = resolve;
    }));
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 12, publisher.publish);

    controller.setInput("财政预算如何安排？");
    const pending = controller.submit();
    expect(publisher.getView().busy).toBe(true);
    await controller.submit();
    expect(bridge).toHaveBeenCalledOnce();
    expect(bridge).toHaveBeenCalledWith({ question: "财政预算如何安排？", city_epoch: 12 });

    resolveResponse({ city_epoch: 12, mode: "local_rules", answer: "建议分阶段安排。" });
    await pending;
    expect(publisher.getView().busy).toBe(false);
  });

  it("shows the remote mode badge and answer", async () => {
    const bridge = vi.fn(async (): Promise<AdvisorFreeQuestionResponse> => ({
      city_epoch: 2,
      mode: "remote_llm",
      answer: "可以先检查供水设施。",
    }));
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 2, publisher.publish);

    controller.setInput("供水情况如何？");
    await controller.submit();

    expect(publisher.getView()).toMatchObject({
      busy: false,
      question: "供水情况如何？",
      answer: "可以先检查供水设施。",
      badge: "大模型模式",
    });
  });

  it.each([
    ["auth_failed", "本地规则模式 · 鉴权失败"],
    ["timeout", "本地规则模式 · 超时"],
    ["daily_quota_exhausted", "本地规则模式 · 额度用完"],
    ["connection_failed", "本地规则模式 · 连接失败"],
    ["format_error", "本地规则模式 · 格式错误"],
    ["city_quota_exhausted", "本地规则模式 · 本城额度用完"],
  ] as const)("maps %s to its precise local badge", (reason, expected) => {
    expect(freeQuestionBadge({
      city_epoch: 1,
      mode: "local_rules",
      answer: "本地建议。",
      fallback_reason: reason,
    })).toBe(expected);
  });

  it("uses the local badge for not_configured and an omitted fallback reason", () => {
    expect(freeQuestionBadge({
      city_epoch: 1,
      mode: "local_rules",
      answer: "本地建议。",
      fallback_reason: "not_configured",
    })).toBe("本地规则模式");
    expect(freeQuestionBadge({
      city_epoch: 1,
      mode: "local_rules",
      answer: "本地建议。",
    })).toBe("本地规则模式");
  });

  it("shows a failure and ends busy when the bridge throws", async () => {
    const bridge = vi.fn(async (): Promise<AdvisorFreeQuestionResponse> => {
      throw new Error("transport failed");
    });
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 5, publisher.publish);

    controller.setInput("道路需要维修吗？");
    await controller.submit();

    expect(publisher.getView()).toMatchObject({ busy: false, error: "提问失败，请重试。" });
  });

  it("drops an in-flight answer after the city epoch changes", async () => {
    let currentEpoch = 1;
    let resolveResponse: (response: AdvisorFreeQuestionResponse) => void = () => {};
    const bridge = vi.fn(() => new Promise<AdvisorFreeQuestionResponse>((resolve) => {
      resolveResponse = resolve;
    }));
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => currentEpoch, publisher.publish);

    controller.setInput("旧城市的问题");
    const pending = controller.submit();
    currentEpoch = 2;
    resolveResponse({ city_epoch: 1, mode: "remote_llm", answer: "旧回答。" });
    await pending;

    expect(publisher.getView()).toMatchObject({ busy: false, badge: "本地规则模式" });
    expect(publisher.getView().question).toBeUndefined();
    expect(publisher.getView().answer).toBeUndefined();
  });

  it("drops a late response after reset even when the epoch is unchanged", async () => {
    let resolveResponse: (response: AdvisorFreeQuestionResponse) => void = () => {};
    const bridge = vi.fn(() => new Promise<AdvisorFreeQuestionResponse>((resolve) => {
      resolveResponse = resolve;
    }));
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 6, publisher.publish);

    controller.setInput("读档前的问题");
    const pending = controller.submit();
    controller.reset();
    resolveResponse({ city_epoch: 6, mode: "remote_llm", answer: "迟到回答。" });
    await pending;

    expect(publisher.getView()).toEqual(EMPTY_FREE_QUESTION);
  });

  it("drops the backend stale marker with an empty local answer", async () => {
    const bridge = vi.fn(async (): Promise<AdvisorFreeQuestionResponse> => ({
      city_epoch: 7,
      mode: "local_rules",
      answer: "",
    }));
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 7, publisher.publish);

    controller.setInput("检查城市状态");
    await controller.submit();

    expect(publisher.getView()).toMatchObject({ busy: false, badge: "本地规则模式" });
    expect(publisher.getView().question).toBeUndefined();
    expect(publisher.getView().answer).toBeUndefined();
  });

  it("drops a response whose city_epoch differs from the current epoch", async () => {
    const bridge = vi.fn(async (): Promise<AdvisorFreeQuestionResponse> => ({
      city_epoch: 9,
      mode: "remote_llm",
      answer: "其他城市的回答。",
    }));
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 8, publisher.publish);

    controller.setInput("当前城市的问题");
    await controller.submit();

    expect(publisher.getView()).toMatchObject({ busy: false, badge: "本地规则模式" });
    expect(publisher.getView().answer).toBeUndefined();
  });

  it("can submit again after a stale response", async () => {
    let calls = 0;
    const bridge = vi.fn(async (request: AdvisorFreeQuestionRequest): Promise<AdvisorFreeQuestionResponse> => {
      calls += 1;
      return calls === 1
        ? { city_epoch: request.city_epoch, mode: "local_rules", answer: "" }
        : { city_epoch: request.city_epoch, mode: "remote_llm", answer: "新的回答。" };
    });
    const publisher = createPublisher();
    const controller = createFreeQuestionController({ advisorFreeQuestion: bridge }, () => 10, publisher.publish);

    controller.setInput("第一次提问");
    await controller.submit();
    expect(publisher.getView().answer).toBeUndefined();
    controller.setInput("第二次提问");
    await controller.submit();

    expect(publisher.getView()).toMatchObject({ question: "第二次提问", answer: "新的回答。", badge: "大模型模式" });
  });
});

describe("advisor free question drawer", () => {
  it("renders controls, badge, busy status, answer and error", () => {
    const idle = renderFreeQuestion({ ...EMPTY_FREE_QUESTION, badge: "大模型模式" });
    expect(idle).toContain('data-testid="advisor-free-input"');
    expect(idle).toContain('data-testid="advisor-free-submit"');
    expect(idle).toContain('data-testid="advisor-mode-badge">大模型模式');

    const busy = renderFreeQuestion({ ...EMPTY_FREE_QUESTION, busy: true });
    expect(busy).toContain("正在回答…");
    expect(busy).toContain('role="status"');

    const answered = renderFreeQuestion({
      ...EMPTY_FREE_QUESTION,
      question: "供水情况如何？",
      answer: "可以先检查供水设施。",
    });
    expect(answered).toContain('data-testid="advisor-free-answer"');
    expect(answered).toContain("供水情况如何？");
    expect(answered).toContain("可以先检查供水设施。");

    const failed = renderFreeQuestion({ ...EMPTY_FREE_QUESTION, error: "提问失败，请重试。" });
    expect(failed).toContain('role="alert"');
    expect(failed).toContain("提问失败，请重试。");
  });
});
