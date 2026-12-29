import type {
  AdvisorFreeQuestionResponse,
  SimBridge,
} from "@gecheng/shared-protocol";

const FREE_QUESTION_ERROR = "问题须为 1 至 200 字";
const FREE_QUESTION_FAILURE = "提问失败，请重试。";
const LOCAL_RULES_BADGE = "本地规则模式";

export interface FreeQuestionView {
  input: string;
  busy: boolean;
  question?: string;
  answer?: string;
  badge: string;
  error?: string;
}

export const EMPTY_FREE_QUESTION: FreeQuestionView = {
  input: "",
  busy: false,
  badge: LOCAL_RULES_BADGE,
};

export function validateFreeQuestionText(text: string): string {
  const trimmed = text.trim();
  return [...trimmed].length >= 1 && [...trimmed].length <= 200
    ? trimmed
    : FREE_QUESTION_ERROR;
}

export function freeQuestionBadge(response: AdvisorFreeQuestionResponse): string {
  if (response.mode === "remote_llm") return "大模型模式";
  switch (response.fallback_reason) {
    case "auth_failed": return "本地规则模式 · 鉴权失败";
    case "timeout": return "本地规则模式 · 超时";
    case "daily_quota_exhausted": return "本地规则模式 · 额度用完";
    case "connection_failed": return "本地规则模式 · 连接失败";
    case "format_error": return "本地规则模式 · 格式错误";
    case "city_quota_exhausted": return "本地规则模式 · 本城额度用完";
    case "not_configured":
    case undefined:
    default: return LOCAL_RULES_BADGE;
  }
}

export function isStaleFreeQuestion(
  response: AdvisorFreeQuestionResponse,
  currentEpoch: number,
): boolean {
  return response.city_epoch !== currentEpoch
    || (response.mode === "local_rules"
      && response.answer.length === 0
      && response.fallback_reason === undefined);
}

function isValidFreeQuestionText(text: string): boolean {
  const length = [...text.trim()].length;
  return length >= 1 && length <= 200;
}

type FreeQuestionBridge = Pick<SimBridge, "advisorFreeQuestion">;

export function createFreeQuestionController(
  bridge: FreeQuestionBridge,
  getEpoch: () => number | null,
  publish: (view: FreeQuestionView) => void,
) {
  let view = EMPTY_FREE_QUESTION;
  let disposed = false;
  let requestSerial = 0;

  function update(next: FreeQuestionView): FreeQuestionView {
    view = next;
    if (!disposed) publish(next);
    return next;
  }

  function setInput(input: string) {
    if (disposed) return;
    update({ ...view, input, error: undefined });
  }

  async function submit() {
    if (disposed || view.busy) return;
    const question = validateFreeQuestionText(view.input);
    if (!isValidFreeQuestionText(view.input)) {
      update({ ...view, error: question });
      return;
    }
    const requestEpoch = getEpoch();
    if (requestEpoch === null) return;
    const requestNumber = requestSerial;
    update({
      ...view,
      busy: true,
      question: undefined,
      answer: undefined,
      error: undefined,
    });
    try {
      const response = await bridge.advisorFreeQuestion({
        question,
        city_epoch: requestEpoch,
      });
      if (requestSerial !== requestNumber) return;
      if (getEpoch() !== requestEpoch || isStaleFreeQuestion(response, requestEpoch)) {
        update({ ...view, busy: false, question: undefined, answer: undefined });
        return;
      }
      update({
        ...view,
        input: "",
        busy: false,
        question,
        answer: response.answer,
        badge: freeQuestionBadge(response),
      });
    } catch {
      if (requestSerial !== requestNumber) return;
      if (getEpoch() !== requestEpoch) {
        update({ ...view, busy: false, question: undefined, answer: undefined });
        return;
      }
      update({ ...view, busy: false, error: FREE_QUESTION_FAILURE });
    }
  }

  return {
    setInput,
    submit,
    reset() {
      if (disposed) return;
      requestSerial += 1;
      update(EMPTY_FREE_QUESTION);
    },
    dispose() {
      requestSerial += 1;
      disposed = true;
      view = EMPTY_FREE_QUESTION;
    },
  };
}
