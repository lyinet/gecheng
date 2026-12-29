//! 自由提问的两个入口共用同一套城市隔离与回退逻辑。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use sim_protocol::types::{
    AdvisorFreeQuestionRequest, AdvisorFreeQuestionResponse, AdvisorMode, AiCityQuotaStatus,
    AiUsageToday, IpcError, IpcErrorCode,
};

use crate::ai_gateway::{self, AdvisorCity, AdvisorReply};
use crate::ai_secrets::AiSecretsStore;
use crate::service::SimService;

pub struct AiAdvisor {
    store: Arc<AiSecretsStore>,
}

fn lock(service: &Mutex<SimService>) -> Result<MutexGuard<'_, SimService>, IpcError> {
    service.lock().map_err(|_| crate::lock_err("模拟核心状态"))
}

impl AiAdvisor {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            store: Arc::new(AiSecretsStore::new(dir)),
        }
    }

    #[cfg(all(test, debug_assertions))]
    pub(crate) fn with_store(store: Arc<AiSecretsStore>) -> Self {
        Self { store }
    }

    pub fn usage_today(&self) -> Result<AiUsageToday, IpcError> {
        let (view, _) = self
            .store
            .load_view()
            .map_err(|_| crate::lock_err("AI 配置"))?;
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
        if lock(service)?.ai_city_epoch() != city_epoch {
            return Ok(discarded());
        }
        Ok(match reply {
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
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_protocol::types::AiFallbackReason;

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
