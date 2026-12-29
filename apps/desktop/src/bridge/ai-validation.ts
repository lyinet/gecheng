import type {
  AiConfigView,
  AiConnectionTestResult,
  AiFallbackReason,
} from "../../../../packages/shared-protocol/src/generated";
import { isAiPreset } from "../../../../packages/shared-protocol/src/ai-presets";

function isPublicRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value) && !("api_key" in value);
}

function isUint(value: unknown, max: number): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= max;
}

export function validateAiConfigView(response: unknown): AiConfigView {
  if (isPublicRecord(response) && typeof response.key_configured === "boolean" && isPublicRecord(response.config)) {
    const { enabled, preset, base_url, model, daily_limit } = response.config;
    if (
      typeof enabled === "boolean" && isAiPreset(preset) &&
      typeof base_url === "string" && typeof model === "string" && isUint(daily_limit, 200)
    ) {
      return { config: { enabled, preset, base_url, model, daily_limit }, key_configured: response.key_configured };
    }
  }
  throw new Error("AI 配置响应格式不合法");
}

const testFailureReasons: readonly AiFallbackReason[] = [
  "not_configured", "auth_failed", "daily_quota_exhausted", "city_quota_exhausted",
  "connection_failed", "timeout", "format_error",
];

export function validateAiConnectionTest(response: unknown): AiConnectionTestResult {
  if (isPublicRecord(response)) {
    const { ok, latency_ms, reason } = response;
    if (ok === true && isUint(latency_ms, 0xffff_ffff) && reason === undefined) {
      return { ok, latency_ms };
    }
    if (ok === false && latency_ms === undefined) {
      const failure = testFailureReasons.find((value) => value === reason);
      if (failure) return { ok, reason: failure };
    }
  }
  throw new Error("AI 连接测试响应格式不合法");
}

export function validateFreeQuestion<T extends { mode: string; answer: string; city_epoch: number }>(
  response: T,
): T {
  if (
    !response ||
    (response.mode !== "local_rules" && response.mode !== "remote_llm") ||
    typeof response.answer !== "string" ||
    !Number.isSafeInteger(response.city_epoch) ||
    response.city_epoch < 0 ||
    response.city_epoch > 0xffff_ffff
  ) {
    throw new Error("顾问自由提问响应格式不合法");
  }
  return response;
}
