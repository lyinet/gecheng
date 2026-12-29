//! AI 供应商、本机配置和市政顾问自由提问协议（tech-architecture §7.5）。

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::AdvisorMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderPreset {
    Deepseek,
    Qwen,
    Doubao,
    Gemini,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AiProviderPresetInfo {
    pub preset: AiProviderPreset,
    pub label: String,
    pub default_base_url: String,
    pub default_model: String,
    pub model_editable: bool,
}

impl AiProviderPreset {
    fn info(self) -> AiProviderPresetInfo {
        let (label, base_url, model) = match self {
            Self::Deepseek => (
                "深度求索（DeepSeek）",
                "https://api.deepseek.com/v1",
                "deepseek-chat",
            ),
            Self::Qwen => (
                "通义千问（Qwen）",
                "https://dashscope.aliyuncs.com/compatible-mode/v1",
                "qwen-plus",
            ),
            Self::Doubao => ("豆包", "", ""),
            Self::Gemini => (
                "谷歌双子座（Gemini）",
                "https://generativelanguage.googleapis.com/v1beta/openai",
                "gemini-2.5-flash",
            ),
            Self::Custom => ("自定义", "", ""),
        };
        AiProviderPresetInfo {
            preset: self,
            label: label.into(),
            default_base_url: base_url.into(),
            default_model: model.into(),
            model_editable: true,
        }
    }
}

pub fn ai_provider_presets() -> Vec<AiProviderPresetInfo> {
    use AiProviderPreset::{Custom, Deepseek, Doubao, Gemini, Qwen};

    [Deepseek, Qwen, Doubao, Gemini, Custom]
        .into_iter()
        .map(AiProviderPreset::info)
        .collect()
}

/// 可回显的供应商配置。密钥仅通过 AiConfigUpdateRequest 写入壳层。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AiProviderConfig {
    pub enabled: bool,
    pub preset: AiProviderPreset,
    pub base_url: String,
    pub model: String,
    #[serde(default = "default_daily_limit")]
    #[serde(deserialize_with = "read_daily_limit")]
    pub daily_limit: u32,
}

impl AiProviderConfig {
    pub const MAX_DAILY_LIMIT: u32 = 200;
}

fn default_daily_limit() -> u32 {
    50
}

fn read_daily_limit<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let limit = u32::deserialize(deserializer)?;
    if limit > AiProviderConfig::MAX_DAILY_LIMIT {
        return Err(serde::de::Error::custom("每日限额应在 0–200 之间"));
    }
    Ok(limit)
}

impl Default for AiProviderConfig {
    fn default() -> Self {
        let info = AiProviderPreset::Deepseek.info();
        Self {
            enabled: false,
            preset: info.preset,
            base_url: info.default_base_url,
            model: info.default_model,
            daily_limit: default_daily_limit(),
        }
    }
}

/// api_key 只写，省略时保留本机密钥。清除密钥走单独的操作。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AiConfigUpdateRequest {
    pub config: AiProviderConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub api_key: Option<String>,
}

impl fmt::Debug for AiConfigUpdateRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiConfigUpdateRequest")
            .field("config", &self.config)
            .field("api_key", &self.api_key.as_ref().map(|_| "***"))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AiConfigView {
    pub config: AiProviderConfig,
    pub key_configured: bool,
}

/// 顾问回退到本地规则的原因（D-T-42）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiFallbackReason {
    NotConfigured,
    AuthFailed,
    DailyQuotaExhausted,
    CityQuotaExhausted,
    ConnectionFailed,
    Timeout,
    FormatError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AiConnectionTestResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub latency_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<AiFallbackReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorFreeQuestionRequest {
    pub question: String,
    pub city_epoch: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorFreeQuestionResponse {
    pub city_epoch: u32,
    pub mode: AdvisorMode,
    pub answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fallback_reason: Option<AiFallbackReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AiUsageToday {
    /// 本机自然日，格式为 YYYY-MM-DD。
    pub date: String,
    pub used_today: u32,
    pub daily_limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AiCityQuotaStatus {
    pub city_id: String,
    #[ts(type = "number")]
    pub tokens_used: u64,
    #[serde(default = "default_token_limit")]
    #[ts(type = "number")]
    pub token_limit: u64,
    pub exhausted: bool,
}

fn default_token_limit() -> u64 {
    200_000
}

impl Default for AiCityQuotaStatus {
    fn default() -> Self {
        Self {
            city_id: String::new(),
            tokens_used: 0,
            token_limit: default_token_limit(),
            exhausted: false,
        }
    }
}
