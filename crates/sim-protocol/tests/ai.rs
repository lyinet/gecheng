//! AI 供应商的协议名称、额度边界和密钥回显约束。

use serde_json::json;
use sim_protocol::types::{
    ai_provider_presets, AdvisorFreeQuestionResponse, AdvisorMode, AiConfigUpdateRequest,
    AiConfigView, AiConnectionTestResult, AiFallbackReason as Reason, AiProviderConfig,
};

#[test]
fn provider_presets_have_stable_order_names_and_default_models() {
    let expected = [
        ("deepseek", "deepseek-chat"),
        ("qwen", "qwen-plus"),
        ("doubao", ""),
        ("gemini", "gemini-2.5-flash"),
        ("custom", ""),
    ];
    let presets = ai_provider_presets();
    assert_eq!(presets.len(), expected.len());
    for (info, (name, model)) in presets.iter().zip(expected) {
        assert_eq!(json!(info.preset), name);
        assert_eq!(info.default_model, model);
    }
}

#[test]
fn fallback_reasons_serialize_in_snake_case() {
    for (reason, name) in [
        (Reason::NotConfigured, "not_configured"),
        (Reason::AuthFailed, "auth_failed"),
        (Reason::DailyQuotaExhausted, "daily_quota_exhausted"),
        (Reason::CityQuotaExhausted, "city_quota_exhausted"),
        (Reason::ConnectionFailed, "connection_failed"),
        (Reason::Timeout, "timeout"),
        (Reason::FormatError, "format_error"),
    ] {
        assert_eq!(json!(reason), name);
    }
}

#[test]
fn daily_limit_defaults_to_fifty_and_accepts_zero_through_two_hundred() {
    let mut config = json!({
        "enabled": false,
        "preset": "deepseek",
        "base_url": "",
        "model": "deepseek-chat"
    });
    let decode = serde_json::from_value::<AiProviderConfig>;
    assert_eq!(decode(config.clone()).unwrap().daily_limit, 50);
    for limit in [0_u32, 200] {
        config["daily_limit"] = json!(limit);
        assert_eq!(decode(config.clone()).unwrap().daily_limit, limit);
    }
    config["daily_limit"] = json!(201);
    assert!(decode(config).is_err());
}

#[test]
fn config_view_exposes_only_key_presence() {
    let view = AiConfigView {
        config: AiProviderConfig::default(),
        key_configured: true,
    };
    let encoded = json!(view);
    assert_eq!(encoded["key_configured"], json!(true));
    assert!(!encoded.to_string().contains("api_key"));
}

#[test]
fn update_request_redacts_the_key_in_debug_output() {
    let key = "sk-protocol-redaction-test";
    let request = AiConfigUpdateRequest {
        config: AiProviderConfig::default(),
        api_key: Some(key.into()),
    };
    let debug = format!("{request:?}");
    assert!(debug.contains("***"));
    assert!(!debug.contains(key));
}

#[test]
fn absent_connection_and_answer_details_are_omitted() {
    let connection = AiConnectionTestResult {
        ok: true,
        latency_ms: None,
        reason: None,
    };
    assert_eq!(json!(connection), json!({"ok": true}));

    let response = AdvisorFreeQuestionResponse {
        city_epoch: 7,
        mode: AdvisorMode::LocalRules,
        answer: "本地答复".into(),
        fallback_reason: None,
    };
    assert_eq!(
        json!(response),
        json!({"city_epoch": 7, "mode": "local_rules", "answer": "本地答复"})
    );
}
