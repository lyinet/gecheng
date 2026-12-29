//! 自由提问的两个入口共用同一套城市隔离与回退逻辑。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use sim_protocol::types::{
    AdvisorFreeQuestionRequest, AdvisorFreeQuestionResponse, AdvisorMode, AiCityQuotaStatus,
    AiConfigUpdateRequest, AiConfigView, AiConnectionTestResult, AiUsageToday, IpcError,
    IpcErrorCode,
};

use crate::ai_gateway::{self, AdvisorCity, AdvisorReply};
use crate::ai_secrets::{AiSecretsError, AiSecretsStore};
use crate::service::SimService;

pub struct AiAdvisor {
    store: Arc<AiSecretsStore>,
}

fn lock(service: &Mutex<SimService>) -> Result<MutexGuard<'_, SimService>, IpcError> {
    service.lock().map_err(|_| crate::lock_err("模拟核心状态"))
}

fn config_error(error: AiSecretsError) -> IpcError {
    let code = match error {
        AiSecretsError::InvalidKey | AiSecretsError::InvalidDailyLimit => {
            IpcErrorCode::InvalidArgument
        }
        _ => crate::lock_err("AI 配置").code,
    };
    // AiSecretsError 只含错误类别，不含文件内容或反序列化错误原文。
    IpcError {
        code,
        message: error.to_string(),
    }
}

impl AiAdvisor {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            store: Arc::new(AiSecretsStore::new(dir)),
        }
    }

    pub fn buzz_scheduler(&self) -> crate::ai_buzz::BuzzScheduler {
        crate::ai_buzz::BuzzScheduler::new(Arc::clone(&self.store))
    }

    pub fn playtest_recorder(&self, dir: PathBuf) -> crate::playtest_metrics::PlaytestRecorder {
        let store = Arc::clone(&self.store);
        crate::playtest_metrics::PlaytestRecorder::new(dir, move || {
            store.load_view().is_ok_and(|(view, _)| view.key_configured)
        })
    }

    #[cfg(all(test, debug_assertions))]
    pub(crate) fn with_store(store: Arc<AiSecretsStore>) -> Self {
        Self { store }
    }

    pub fn config_view(&self) -> Result<AiConfigView, IpcError> {
        self.store
            .load_view()
            .map(|(view, _)| view)
            .map_err(config_error)
    }

    pub fn save_config(&self, request: AiConfigUpdateRequest) -> Result<AiConfigView, IpcError> {
        self.store
            .save(request)
            .map(|(view, _)| view)
            .map_err(config_error)
    }

    pub fn clear_key(&self) -> Result<AiConfigView, IpcError> {
        self.store
            .clear_key()
            .map(|(view, _)| view)
            .map_err(config_error)
    }

    pub async fn test_connection(&self) -> Result<AiConnectionTestResult, IpcError> {
        Ok(ai_gateway::test_connection(self.store.clone()).await)
    }

    pub fn usage_today(&self) -> Result<AiUsageToday, IpcError> {
        let view = self.config_view()?;
        self.store
            .quota
            .usage_today(view.config.daily_limit)
            .map_err(|_| crate::lock_err("AI 配额"))
    }

    pub fn city_quota_status(
        &self,
        service: &Mutex<SimService>,
    ) -> Result<AiCityQuotaStatus, IpcError> {
        let city_id = lock(service)?.ai_city_id();
        self.store
            .quota
            .city_status(&city_id)
            .map_err(|_| crate::lock_err("AI 配额"))
    }

    pub async fn free_question(
        &self,
        service: &Mutex<SimService>,
        request: AdvisorFreeQuestionRequest,
    ) -> Result<AdvisorFreeQuestionResponse, IpcError> {
        let question = request.question.trim();
        if question.is_empty() || question.chars().count() > 200 {
            return Err(IpcError {
                code: IpcErrorCode::InvalidArgument,
                message: "问题须为 1 至 200 字".into(),
            });
        }

        let city_epoch = request.city_epoch;
        // 协议用请求纪元标识过期响应，不向其他城市交付任何摘要或错误。
        let discarded = || AdvisorFreeQuestionResponse {
            city_epoch,
            mode: AdvisorMode::LocalRules,
            answer: String::new(),
            fallback_reason: None,
        };
        let (id, summary) = {
            let sim = lock(service)?;
            if sim.ai_city_epoch() != city_epoch {
                return Ok(discarded());
            }
            (sim.ai_city_id(), sim.ai_local_summary())
        };
        // 预备请求和重试均可能与切城并发。只在短暂读取 epoch 时持锁。
        let is_current = || lock(service).is_ok_and(|sim| sim.ai_city_epoch() == city_epoch);
        let city = AdvisorCity {
            id: &id,
            is_current: &is_current,
        };
        let reply = ai_gateway::advise_city(self.store.clone(), question, city).await;
        let mut sim = lock(service)?;
        if sim.ai_city_epoch() != city_epoch {
            return Ok(discarded());
        }
        let response = match reply {
            Ok(AdvisorReply::Remote { summary, .. }) => AdvisorFreeQuestionResponse {
                city_epoch,
                mode: AdvisorMode::RemoteLlm,
                answer: summary,
                fallback_reason: None,
            },
            Err(reason) => AdvisorFreeQuestionResponse {
                city_epoch,
                mode: AdvisorMode::LocalRules,
                answer: summary,
                fallback_reason: Some(reason),
            },
        };
        let index = sim.playtest_index();
        sim.count_ai(index, &response.mode);
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_protocol::types::{AiFallbackReason, AiProviderConfig};

    #[test]
    fn config_round_trip_never_returns_key() {
        let dir = tempfile::tempdir().unwrap();
        let advisor = AiAdvisor::new(dir.path().to_owned());
        let initial = advisor.config_view().unwrap();
        assert!(!initial.key_configured);
        assert_eq!(initial.config, AiProviderConfig::default());

        let key = "test-credential";
        let mut config = AiProviderConfig {
            enabled: true,
            model: "demo-model".into(),
            ..initial.config
        };
        let saved = advisor
            .save_config(AiConfigUpdateRequest {
                config: config.clone(),
                api_key: Some(key.into()),
            })
            .unwrap();
        assert!(saved.key_configured);
        let loaded = advisor.config_view().unwrap();
        assert_eq!(loaded, saved);
        for view in [saved, loaded] {
            let text = serde_json::to_string(&view).unwrap();
            assert!(!text.contains(key));
            assert!(!text.contains("api_key"));
        }

        config.daily_limit = 23;
        let updated = advisor
            .save_config(AiConfigUpdateRequest {
                config: config.clone(),
                api_key: None,
            })
            .unwrap();
        assert!(updated.key_configured);
        assert_eq!(updated.config, config);
        assert_eq!(advisor.usage_today().unwrap().daily_limit, 23);
        let cleared = advisor.clear_key().unwrap();
        assert!(!cleared.key_configured);
        assert_eq!(cleared.config, config);
        assert_eq!(advisor.config_view().unwrap(), cleared);
    }

    #[test]
    fn invalid_config_is_rejected_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let advisor = AiAdvisor::new(dir.path().to_owned());
        let initial = advisor.config_view().unwrap();
        let mut request = AiConfigUpdateRequest {
            config: initial.config.clone(),
            api_key: Some("   ".into()),
        };
        let blank = advisor.save_config(request.clone()).unwrap_err();
        assert_eq!(blank.code, IpcErrorCode::InvalidArgument);
        assert_eq!(blank.message, "API Key 不能为空或全为空白");
        request.api_key = Some("sample-setting-value".into());
        request.config.daily_limit = 201;
        let limit = advisor.save_config(request).unwrap_err();
        assert_eq!(limit.code, IpcErrorCode::InvalidArgument);
        assert_eq!(limit.message, "每日限额应在 0–200 之间");
        assert_eq!(advisor.config_view().unwrap(), initial);
    }

    #[test]
    fn unconfigured_connection_test_does_not_charge() {
        let dir = tempfile::tempdir().unwrap();
        let advisor = AiAdvisor::new(dir.path().to_owned());
        let before = advisor.usage_today().unwrap().used_today;
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(advisor.test_connection())
            .unwrap();
        assert!(!result.ok);
        assert_eq!(result.reason, Some(AiFallbackReason::NotConfigured));
        assert_eq!(advisor.usage_today().unwrap().used_today, before);
    }

    #[test]
    fn unconfigured_question_uses_local_summary_without_charging() {
        let dir = tempfile::tempdir().unwrap();
        let advisor = AiAdvisor::new(dir.path().to_owned());
        let sim = crate::ManagedSim::new().unwrap();
        let (city_epoch, expected) = {
            let service = sim.service.lock().unwrap();
            (service.ai_city_epoch(), service.ai_local_summary())
        };
        let request = AdvisorFreeQuestionRequest {
            city_epoch,
            question: "  如何改善供电？  ".into(),
        };
        let response = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(advisor.free_question(&sim.service, request))
            .unwrap();
        assert_eq!(response.city_epoch, city_epoch);
        assert_eq!(response.mode, AdvisorMode::LocalRules);
        assert_eq!(response.answer, expected);
        assert_eq!(
            response.fallback_reason,
            Some(AiFallbackReason::NotConfigured)
        );
        assert_eq!(advisor.usage_today().unwrap().used_today, 0);
    }
}
