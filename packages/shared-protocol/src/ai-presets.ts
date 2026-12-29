import type { AiProviderConfig } from "./generated";

// 与 sim-protocol 的 AiProviderPreset::info 同步。豆包和自定义端点由用户填写。
export const AI_PRESETS = {
  deepseek: { label: "DeepSeek", base_url: "https://api.deepseek.com/v1", model: "deepseek-chat" },
  qwen: {
    label: "通义千问",
    base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    model: "qwen-plus",
  },
  doubao: { label: "豆包", base_url: "", model: "" },
  gemini: {
    label: "Gemini",
    base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
    model: "gemini-2.5-flash",
  },
  custom: { label: "自定义端点", base_url: "", model: "" },
} satisfies Record<AiProviderConfig["preset"], Pick<AiProviderConfig, "base_url" | "model"> & { label: string }>;

export function isAiPreset(value: unknown): value is AiProviderConfig["preset"] {
  return typeof value === "string" && Object.prototype.hasOwnProperty.call(AI_PRESETS, value);
}
