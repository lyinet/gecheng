//! §9.1–§9.4。壳层和回放使用相同的确定效果，内核只按当前 Tick 判定生效区间。

use sim_protocol::{
    check_safe_i64, check_safe_u64, ActivePolicy, CommandErrorCode, CommandResult, PolicyGroup,
    ProposalEffect, ProposalHistoryEntry, ProposalResult,
};

use super::{command_success, SimEngine, SimState};
use crate::{clock::TICKS_PER_MONTH, command, finance};

const MAX_POLICIES: usize = 3;

fn invalid(message: &str) -> CommandErrorCode {
    CommandErrorCode::InvalidArgument {
        message: message.into(),
    }
}

impl SimState {
    /// 过滤月中已到期、尚待 K2 移除的条目。展示和模拟共用此口径。
    pub fn active_policies(&self) -> impl Iterator<Item = &ActivePolicy> {
        self.active_policies
            .iter()
            .filter(move |policy| policy.is_active_at(self.tick))
    }

    pub fn policy_value(&self, group: PolicyGroup) -> i16 {
        self.active_policies()
            .find(|policy| policy.group == group)
            .map_or(0, |policy| policy.value)
    }

    /// 先校验整份提案并算出两笔余额，再一次性提交。返回指令净费用（收入为负）。
    fn apply_proposal(
        &mut self,
        entry: ProposalHistoryEntry,
        effects: &[ProposalEffect],
    ) -> Result<i64, CommandErrorCode> {
        if self
            .ai_proposal_history
            .iter()
            .any(|past| past.proposal_id == entry.proposal_id)
        {
            return Err(invalid("提案已经处理"));
        }
        if entry.arrived_tick > self.tick {
            return Err(invalid("提案到达时间晚于当前 Tick"));
        }
        entry
            .validate_safe_integers()
            .map_err(|_| CommandErrorCode::UnsafeIntegerRange)?;
        match entry.result {
            ProposalResult::Shelved if !effects.is_empty() => {
                return Err(invalid("搁置提案不能携带效果"));
            }
            ProposalResult::A | ProposalResult::B if effects.is_empty() => {
                return Err(invalid("提案选项必须包含效果"));
            }
            _ => {}
        }

        let (delta, policies) = self.plan_effects(entry.proposal_id, effects)?;
        // §7.5 破产只限制付费建造，提案负增量可以使国库变负。
        let balance = finance::credit(self.treasury_cents, delta)?;
        let one_time = finance::credit(self.month_one_time_cents, delta)?;
        for cents in [delta, balance, one_time] {
            check_safe_i64(cents).map_err(|_| CommandErrorCode::UnsafeIntegerRange)?;
        }

        self.treasury_cents = balance;
        self.month_one_time_cents = one_time;
        self.active_policies = policies;
        // 壳层分配 ID。回放只需按已消费 ID 更新上界，不能再分配一次。
        self.proposal_seq = self.proposal_seq.max(entry.proposal_id);
        self.last_proposal_tick = entry.arrived_tick;
        self.ai_proposal_history.push(entry);
        Ok(-delta)
    }

    /// §9.1 的范围按单个效果校验。一次性收支可合并，政策按组替换。
    fn plan_effects(
        &self,
        proposal_id: u64,
        effects: &[ProposalEffect],
    ) -> Result<(i64, Vec<ActivePolicy>), CommandErrorCode> {
        let mut policies = Vec::<ActivePolicy>::new();
        let mut delta_yuan = 0i128;
        for &effect in effects {
            let (group, value, months) = match effect {
                ProposalEffect::TreasuryDelta { amount_yuan } => {
                    if !(-5_000..=5_000).contains(&amount_yuan) {
                        return Err(invalid("国库增量必须在 -5000..=5000 元范围内"));
                    }
                    delta_yuan += i128::from(amount_yuan);
                    continue;
                }
                ProposalEffect::HappinessTempBonus { delta, months } => {
                    if !(-10..=10).contains(&delta) {
                        return Err(invalid("满意度增量必须在 -10..=10 范围内"));
                    }
                    (PolicyGroup::Happiness, delta, months)
                }
                ProposalEffect::TaxIncomeMultiplierPct { pct_delta, months } => {
                    if !(-15..=15).contains(&pct_delta) {
                        return Err(invalid("税收倍率增量必须在 -15..=15 范围内"));
                    }
                    (PolicyGroup::TaxIncome, pct_delta, months)
                }
                ProposalEffect::EmploymentTempBonus { jobs_delta, months } => {
                    if !(-200..=500).contains(&jobs_delta) {
                        return Err(invalid("岗位增量必须在 -200..=500 范围内"));
                    }
                    (PolicyGroup::Employment, jobs_delta, months)
                }
            };
            if !(1..=6).contains(&months) {
                return Err(invalid("政策期限必须为 1..=6 个月"));
            }
            if policies.iter().any(|policy| policy.group == group) {
                return Err(invalid("同一提案选项不能包含两条同组政策"));
            }
            let expires_at_tick = self
                .tick
                .checked_add(u64::from(months) * TICKS_PER_MONTH)
                .ok_or(CommandErrorCode::IntegerOverflow)?;
            check_safe_u64(expires_at_tick).map_err(|_| CommandErrorCode::UnsafeIntegerRange)?;
            policies.push(ActivePolicy {
                group,
                value,
                start_tick: self.tick,
                expires_at_tick,
                proposal_id,
            });
        }

        // 同组只保留本条指令的新值与新期限，同 Tick 由单写线程的 command_seq 决定先后。
        for &old in &self.active_policies {
            if !policies.iter().any(|policy| policy.group == old.group) {
                policies.push(old);
            }
        }
        // 未被替换的过期项留到 K2 清理，不占当前生效名额。
        if policies
            .iter()
            .filter(|p| p.is_active_at(self.tick))
            .count()
            > MAX_POLICIES
        {
            return Err(invalid("生效政策不能超过三组"));
        }

        Ok((finance::narrow_cents(delta_yuan * 100)?, policies))
    }
}

impl SimEngine {
    pub(super) fn resolve_proposal(
        &mut self,
        command_id: u64,
        entry: ProposalHistoryEntry,
        effects: &[ProposalEffect],
    ) -> CommandResult {
        if check_safe_u64(command_id).is_err() {
            return command::error_result(
                self.command_seq,
                self.city_epoch,
                self.state_seq,
                CommandErrorCode::UnsafeIntegerRange,
            );
        }
        match self.state.apply_proposal(entry, effects) {
            Ok(total_cost_cents) => {
                self.state_seq = self.state_seq.saturating_add(1);
                CommandResult {
                    total_cost_cents,
                    ..command_success(command_id, self.city_epoch, self.state_seq)
                }
            }
            Err(error) => command::error_result(command_id, self.city_epoch, self.state_seq, error),
        }
    }
}
