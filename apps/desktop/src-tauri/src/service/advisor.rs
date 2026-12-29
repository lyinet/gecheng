//! 草案仅属于当前城市会话。查询、确认、忽略都在同一把服务锁下按最新 Tick 判断。

use super::SimService;
use sim_protocol::{
    check_safe_u64, AdvisorActionPatch, AdvisorDraft, AdvisorDraftChange, AdvisorDraftField,
    AdvisorDraftPreview, AdvisorDraftResult, AdvisorDraftStatus, AdvisorFinanceActions,
    AdvisorQueryKind, AdvisorResponse, IpcError, SimCommand, StateFrame, ADVISOR_DRAFT_TICKS,
};

#[derive(Debug)]
pub struct AdvisorApplyOutcome {
    pub result: AdvisorDraftResult,
    pub frame: Option<StateFrame>,
}

impl SimService {
    pub(crate) fn ai_city_epoch(&self) -> u32 {
        self.engine.city_epoch()
    }

    pub(crate) fn ai_city_id(&self) -> String {
        self.engine.state().city_id.clone()
    }

    // 自由提问只需要摘要，不登记顾问草案。
    pub(crate) fn ai_local_summary(&self) -> String {
        self.engine
            .diagnose_advisor(AdvisorQueryKind::DiagnoseBottleneck)
            .summary
    }

    pub fn advisor_diagnose(
        &mut self,
        query: AdvisorQueryKind,
    ) -> Result<AdvisorResponse, IpcError> {
        let diagnosis = self.engine.diagnose_advisor(query);
        diagnosis.validate_safe_integers()?;
        let city_epoch = self.engine.city_epoch();
        let created_tick = diagnosis.state_tick;
        let mut last_id = self.last_draft_id;
        let mut drafts = Vec::new();
        for hit in &diagnosis.items {
            let Some(card) = &hit.action else { continue };
            let AdvisorActionPatch::AdjustFinances { taxes, budget } = &card.patch else {
                continue;
            };
            last_id = check_safe_u64(last_id + 1)?;
            drafts.push(AdvisorDraft {
                draft_id: last_id,
                city_epoch,
                created_tick,
                expires_at_tick: check_safe_u64(created_tick + ADVISOR_DRAFT_TICKS)?,
                rule_id: hit.rule_id.clone(),
                label: card.label.clone(),
                actions: AdvisorFinanceActions {
                    taxes: *taxes,
                    budget: *budget,
                },
                status: AdvisorDraftStatus::Pending,
            });
        }
        // 全部 ID 和 Tick 可跨 IPC 后再登记，避免只登记半份回答。
        self.last_draft_id = last_id;
        for draft in &drafts {
            self.advisor_drafts.insert(draft.draft_id, draft.clone());
        }
        self.count_ai(
            self.playtest_index(),
            &sim_protocol::AdvisorMode::LocalRules,
        );
        Ok(AdvisorResponse {
            city_epoch,
            diagnosis,
            drafts,
        })
    }

    fn draft_status(&self, draft_id: u64) -> Result<AdvisorDraftStatus, IpcError> {
        check_safe_u64(draft_id)?;
        let Some(draft) = self.advisor_drafts.get(&draft_id) else {
            return Ok(AdvisorDraftStatus::Invalid);
        };
        if draft.city_epoch != self.engine.city_epoch() {
            return Ok(AdvisorDraftStatus::Invalid);
        }
        if draft.status == AdvisorDraftStatus::Pending
            && self.engine.state().tick >= draft.expires_at_tick
        {
            return Ok(AdvisorDraftStatus::Expired);
        }
        Ok(draft.status)
    }

    pub fn advisor_preview_draft(&self, draft_id: u64) -> Result<AdvisorDraftPreview, IpcError> {
        use AdvisorDraftField::{BudgetPower, BudgetWater, TaxC, TaxI, TaxR};

        let status = self.draft_status(draft_id)?;
        let mut changes = Vec::new();
        if status != AdvisorDraftStatus::Invalid {
            let state = self.engine.state();
            let actions = self.advisor_drafts[&draft_id].actions;
            let taxes = actions.taxes.unwrap_or_default();
            let budget = actions.budget.unwrap_or_default();
            for (field, before, target) in [
                (TaxR, state.tax_r, taxes.residential),
                (TaxC, state.tax_c, taxes.commercial),
                (TaxI, state.tax_i, taxes.industrial),
                (BudgetPower, state.budget_power, budget.power),
                (BudgetWater, state.budget_water, budget.water),
            ] {
                if let Some(after) = target {
                    changes.push(AdvisorDraftChange {
                        field,
                        before,
                        after,
                    });
                }
            }
        }
        Ok(AdvisorDraftPreview {
            draft_id,
            status,
            changes,
        })
    }

    pub fn advisor_apply_draft(&mut self, draft_id: u64) -> Result<AdvisorApplyOutcome, IpcError> {
        let status = self.draft_status(draft_id)?;
        if status != AdvisorDraftStatus::Pending {
            return Ok(AdvisorApplyOutcome {
                result: AdvisorDraftResult::Rejected { status },
                frame: None,
            });
        }
        let actions = self.advisor_drafts[&draft_id].actions;
        // 财政指令没有脏格和费用，HUD 的 64 位字段不变，指令序号和帧序号至多各加一。
        check_safe_u64(self.engine.state().command_seq.saturating_add(1))?;
        check_safe_u64(self.engine.state_seq().saturating_add(1))?;
        self.engine.hud_snapshot().validate_safe_integers()?;

        let outcome = self.execute_command(SimCommand::ApplyAdvisorDraft { draft_id, actions })?;
        let result = if outcome.result.ok {
            self.advisor_drafts.get_mut(&draft_id).unwrap().status = AdvisorDraftStatus::Applied;
            AdvisorDraftResult::Applied {
                command: outcome.result,
            }
        } else {
            AdvisorDraftResult::CommandRejected {
                error: outcome.result.error.expect("拒绝指令须附原因"),
            }
        };
        Ok(AdvisorApplyOutcome {
            result,
            frame: outcome.frame,
        })
    }

    pub fn advisor_ignore_draft(&mut self, draft_id: u64) -> Result<AdvisorDraftResult, IpcError> {
        let status = self.draft_status(draft_id)?;
        if status != AdvisorDraftStatus::Pending {
            return Ok(AdvisorDraftResult::Rejected { status });
        }
        self.advisor_drafts.get_mut(&draft_id).unwrap().status = AdvisorDraftStatus::Ignored;
        Ok(AdvisorDraftResult::Ignored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_protocol::{AdvisorBudgetPatch, AdvisorTaxPatch, CommandErrorCode};

    #[test]
    fn invalid_half_of_a_card_cannot_commit_the_other_half_or_consume_the_draft() {
        let mut service = SimService::new([11; 32], "advisor-invalid").unwrap();
        let mut city = service.engine.state().clone();
        city.treasury_cents = 0;
        service
            .load_payload(&sim_core::save::encode_state_payload(&city).unwrap())
            .unwrap();
        let response = service
            .advisor_diagnose(AdvisorQueryKind::OptimizeFinances)
            .unwrap();
        let draft = &response.drafts[0];
        let id = draft.draft_id;
        let before = service.engine.state().clone();
        for (rate, power) in [(11, 101), (21, 70)] {
            let actions = AdvisorFinanceActions {
                taxes: Some(AdvisorTaxPatch {
                    residential: Some(rate),
                    ..Default::default()
                }),
                budget: Some(AdvisorBudgetPatch {
                    power: Some(power),
                    water: Some(70),
                }),
            };
            // 模拟登记表里出现越界补丁，不能从 IPC 注入。
            service.advisor_drafts.get_mut(&id).unwrap().actions = actions;
            let outcome = service.advisor_apply_draft(id).unwrap();
            assert!(matches!(
                outcome.result,
                AdvisorDraftResult::CommandRejected {
                    error: CommandErrorCode::InvalidArgument { .. }
                }
            ));
            assert!(outcome.frame.is_none());
            assert!(service.engine.state() == &before);
            assert_eq!(
                service.draft_status(id).unwrap(),
                AdvisorDraftStatus::Pending
            );

            assert_eq!(service.engine.state_seq(), 0);
        }
        service.advisor_drafts.get_mut(&id).unwrap().actions = draft.actions;
        assert!(service.advisor_apply_draft(id).unwrap().frame.is_some());
    }
}
