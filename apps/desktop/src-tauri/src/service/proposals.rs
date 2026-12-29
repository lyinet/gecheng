//! 议会和热搜只存在于当前城市会话。只有表决和自动搁置经过内核提交。

use super::{DispatchOutcome, SimService};
use crate::ai_rewrite::{Headline, Proposal, RewriteResult, RewriteSource};
use sim_core::SimEngine;
use sim_protocol::types::CommandErrorCode;
use sim_protocol::{
    check_safe_u64, BuzzHeadlines, BuzzIssue, IpcError, IpcErrorCode, PendingProposal,
    ProposalEffect, ProposalResult, ProposalStatus, SimCommand, SimSpeed, StateFrame,
};
use std::collections::{BTreeMap, VecDeque};

#[cfg(test)]
mod tests;

const MONTH_TICKS: u64 = 300;
const PROPOSAL_TICKS: u64 = 6 * MONTH_TICKS;
const PROPOSAL_MS: u64 = 240_000;
const SHELVE_RUNNING_MS: u64 = 120_000;
const BUZZ_TICKS: u64 = 2 * MONTH_TICKS;
const BUZZ_MS: u64 = 120_000;

pub(crate) struct BuzzTask {
    pub(crate) city_epoch: u32,
    pub(crate) batch: usize,
    pub(crate) tick: u64,
    pub(crate) city_id: String,
    pub(crate) candidates: Vec<Headline>,
}

pub(crate) struct ProposalRewriteTask {
    pub(crate) city_epoch: u32,
    pub(crate) proposal_id: u64,
    pub(crate) selected_template_id: String,
    pub(crate) city_id: String,
    pub(crate) candidates: Vec<Proposal>,
}

fn buzz_headlines(items: &[Headline]) -> Option<BuzzHeadlines> {
    match items {
        [a, b] => Some(BuzzHeadlines::Two([a.text.clone(), b.text.clone()])),
        [a, b, c] => Some(BuzzHeadlines::Three([
            a.text.clone(),
            b.text.clone(),
            c.text.clone(),
        ])),
        _ => None,
    }
}

struct Entry {
    city_epoch: u32,
    card: PendingProposal,
    undispatched_proposal: Option<Vec<Proposal>>,
    template_version: u8,
    effects_a: Vec<ProposalEffect>,
    effects_b: Vec<ProposalEffect>,
    arrived_running_ms: u64,
}

impl Entry {
    fn expired(&self, tick: u64, running_ms: u64) -> bool {
        tick.saturating_sub(self.card.arrived_tick) >= MONTH_TICKS
            && running_ms.saturating_sub(self.arrived_running_ms) >= SHELVE_RUNNING_MS
    }
}

pub(super) struct ProposalScheduler {
    pending: BTreeMap<u64, Entry>,
    profitable: bool,
    seen_ai: u8,
    milestones: u8,
    sampled_ms: u64,
    running_ms: u64,
    last_proposal_ms: u64,
    last_buzz_ms: u64,
    recent_templates: VecDeque<String>,
    // 每个纪元内只追加，长度即从 1 开始的期号。仅最新一期需要保留待派发候选。
    issues: Vec<BuzzIssue>,
    undispatched: Option<Vec<Headline>>,
}

impl ProposalScheduler {
    pub(super) fn new(engine: &SimEngine, now: u64) -> Self {
        let state = engine.state();
        Self {
            pending: BTreeMap::new(),
            profitable: state.last_proposal_tick > 0
                || !state.ai_proposal_history.is_empty()
                || state.last_month_net_cents > 0
                || state
                    .monthly_records
                    .iter()
                    .any(|month| month.net_cents > 0),
            seen_ai: engine.proposal_conditions().completed_ai,
            milestones: state.milestone_mask,
            sampled_ms: now,
            running_ms: 0,
            last_proposal_ms: now,
            last_buzz_ms: now,
            recent_templates: VecDeque::new(),
            issues: Vec::new(),
            undispatched: None,
        }
    }

    fn standalone_buzz_ready(&self, tick: u64) -> bool {
        // 首期没有冷却基线。此后无论上一期是否随提案发布，都要满足两个间隔。
        let Some(last) = self.issues.last() else {
            return true;
        };
        tick.saturating_sub(last.tick) >= BUZZ_TICKS
            && self.sampled_ms.saturating_sub(self.last_buzz_ms) >= BUZZ_MS
    }

    fn check(&mut self, engine: &SimEngine, month_close: bool) -> Result<(), IpcError> {
        let state = engine.state();
        if month_close {
            self.profitable |= state.last_month_net_cents > 0
                || state
                    .monthly_records
                    .last()
                    .is_some_and(|m| m.net_cents > 0);
        }
        let first = state.proposal_seq == 0 && state.ai_proposal_history.is_empty();
        let ready = self.profitable
            && self.pending.is_empty()
            && (first
                || (state.tick.saturating_sub(state.last_proposal_tick) >= PROPOSAL_TICKS
                    && self.sampled_ms.saturating_sub(self.last_proposal_ms) >= PROPOSAL_MS));

        let facts = engine.proposal_conditions();
        let mut triggers = Vec::new();
        if matches!(
            state.monthly_records.as_slice(),
            [.., prev, last] if prev.net_cents < 0 && last.net_cents < 0
        ) {
            triggers.push("deficit");
        }
        if facts.severe_pollution {
            triggers.push("pollution");
        }
        if facts.jobs_triggered() {
            triggers.push("jobs");
        }
        if facts.capacity_outage {
            triggers.push("power");
        }
        // 无论冷却是否满足，都消费本次新落成和里程碑事件。
        if facts.completed_ai & !self.seen_ai != 0 {
            triggers.push("ai");
        }
        self.seen_ai |= facts.completed_ai;
        if state.milestone_mask & !self.milestones != 0 || (month_close && ready) {
            triggers.push("city");
        }
        self.milestones |= state.milestone_mask;
        if triggers.is_empty() {
            return Ok(());
        }

        let data = engine.game_data();
        let population = state.population.to_string();
        let rate = format!(
            "{}.{:02}%",
            facts.unemployment_bp / 100,
            facts.unemployment_bp % 100
        );
        let fill = |text: &str| {
            text.replace("{population}", &population)
                .replace("{unemployment_rate}%", &rate)
                .replace("{unemployment_rate}", &rate)
                .replace("{city_name}", &state.city_name)
        };
        let mut issued = false;
        if ready {
            let selection = [5, 1].into_iter().find_map(|limit| {
                let candidates: Vec<_> = data
                    .proposal_templates
                    .iter()
                    .filter(|template| triggers.contains(&template.trigger.as_str()))
                    .filter(|template| {
                        !state
                            .ai_proposal_history
                            .iter()
                            .rev()
                            .take(limit)
                            .any(|past| past.template_id == template.template_id)
                    })
                    .collect();
                let selected = candidates
                    .iter()
                    .copied()
                    .min_by_key(|template| rank(state.proposal_seq, &template.template_id))?;
                Some((selected, candidates))
            });
            if let Some((template, candidates)) = selection {
                let proposal_id = check_safe_u64(state.proposal_seq.saturating_add(1))?;
                let card = PendingProposal {
                    proposal_id,
                    arrived_tick: check_safe_u64(state.tick)?,
                    template_id: template.template_id.clone(),
                    topic: fill(&template.topic),
                    option_a: fill(&template.option_a.text),
                    option_b: fill(&template.option_b.text),
                    effects_a: Vec::new(),
                    effects_b: Vec::new(),
                };
                // 保留本轮排重后的数据表顺序，所有文案都用登记时的城市数据填充。
                let candidates = candidates
                    .into_iter()
                    .map(|item| Proposal {
                        template_id: item.template_id.clone(),
                        title: fill(&item.topic),
                        background: String::new(),
                        option_a: fill(&item.option_a.text),
                        option_b: fill(&item.option_b.text),
                    })
                    .collect();
                self.pending.insert(
                    proposal_id,
                    Entry {
                        city_epoch: engine.city_epoch(),
                        card,
                        undispatched_proposal: Some(candidates),
                        template_version: 1,
                        effects_a: template.option_a.effects.clone(),
                        effects_b: template.option_b.effects.clone(),
                        arrived_running_ms: self.running_ms,
                    },
                );
                self.last_proposal_ms = self.sampled_ms;
                issued = true;
            }
        }

        // 随提案的当期不受独立热搜双冷却限制；两种发刊都刷新同一个基线。
        if !issued && !self.standalone_buzz_ready(state.tick) {
            return Ok(());
        }
        let mut pool: Vec<_> = data
            .buzz_templates
            .iter()
            .filter(|template| !self.recent_templates.contains(&template.template_id))
            .collect();
        pool.sort_by_key(|template| {
            let priority = if triggers.contains(&template.trigger.as_str()) {
                0
            } else if template.trigger == "daily" {
                1
            } else {
                2
            };
            (priority, rank(state.tick, &template.template_id))
        });
        // 有足够的相关话题时，不用其他事件的文案凑第三条。
        let relevant = pool
            .iter()
            .take_while(|t| t.trigger == "daily" || triggers.contains(&t.trigger.as_str()))
            .count();
        let selected = &pool[..pool.len().min(relevant.clamp(2, 3))];
        let candidates: Vec<_> = selected
            .iter()
            .map(|template| Headline {
                template_id: template.template_id.clone(),
                text: fill(&template.text),
            })
            .collect();
        let Some(headlines) = buzz_headlines(&candidates) else {
            return Ok(());
        };
        let tick = check_safe_u64(state.tick)?;
        for template in selected {
            self.recent_templates
                .push_back(template.template_id.clone());
            if self.recent_templates.len() > 10 {
                self.recent_templates.pop_front();
            }
        }
        self.issues.push(BuzzIssue { tick, headlines });
        self.undispatched = Some(candidates);
        self.last_buzz_ms = self.sampled_ms;
        Ok(())
    }
}

// FNV-1a，指定序号字节序，避免标准库哈希种子和平台差异。
fn rank(seq: u64, template_id: &str) -> u64 {
    seq.to_le_bytes()
        .into_iter()
        .chain(template_id.bytes())
        .fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
}

fn invalid(message: &str) -> IpcError {
    IpcError {
        code: IpcErrorCode::InvalidArgument,
        message: message.into(),
    }
}

/// 核对原始请求体，避免 Tauri 忽略未声明的参数。两条通道各自指定 ID 字段名。
pub fn parse_proposal_vote(
    body: &serde_json::Value,
    id_field: &str,
) -> Result<(u64, ProposalResult), IpcError> {
    let fields = body
        .as_object()
        .filter(|fields| fields.len() == 2)
        .ok_or_else(|| invalid("表决只能提交提案 ID 和选项"))?;
    let id = fields
        .get(id_field)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| invalid("提案 ID 无效"))?;
    let option = match fields.get("option").and_then(serde_json::Value::as_str) {
        Some("a") => ProposalResult::A,
        Some("b") => ProposalResult::B,
        _ => return Err(invalid("表决只能选择 a 或 b")),
    };
    Ok((check_safe_u64(id)?, option))
}

impl SimService {
    pub(crate) fn take_buzz_task(&mut self) -> Option<BuzzTask> {
        let candidates = self.proposals.undispatched.take()?;
        Some(BuzzTask {
            city_epoch: self.ai_city_epoch(),
            batch: self.proposals.issues.len(),
            tick: self.proposals.issues.last()?.tick,
            city_id: self.ai_city_id(),
            candidates,
        })
    }

    pub(crate) fn apply_buzz_rewrite(
        &mut self,
        task: &BuzzTask,
        result: RewriteResult<Vec<Headline>>,
    ) {
        if result.source != RewriteSource::Remote
            || self.ai_city_epoch() != task.city_epoch
            || self.proposals.issues.len() != task.batch
        {
            return;
        }
        let Some(issue) = self.proposals.issues.last_mut() else {
            return;
        };
        let expected = match &issue.headlines {
            BuzzHeadlines::Two(_) => 2,
            BuzzHeadlines::Three(_) => 3,
        };
        if issue.tick != task.tick || result.value.len() != expected {
            return;
        }
        if let Some(headlines) = buzz_headlines(&result.value) {
            issue.headlines = headlines;
        }
    }

    pub(crate) fn take_proposal_task(&mut self) -> Option<ProposalRewriteTask> {
        // 同时最多一张待处理卡。表决或搁置会连同未领取的任务一起移除。
        let entry = self.proposals.pending.values_mut().next()?;
        let candidates = entry.undispatched_proposal.take()?;
        Some(ProposalRewriteTask {
            city_epoch: entry.city_epoch,
            proposal_id: entry.card.proposal_id,
            selected_template_id: entry.card.template_id.clone(),
            candidates,
            // 切城和读档都会重建调度器，领取时与热搜使用同一城市标识。
            city_id: self.ai_city_id(),
        })
    }

    pub(crate) fn apply_proposal_rewrite(
        &mut self,
        task: &ProposalRewriteTask,
        result: RewriteResult<Option<Proposal>>,
    ) {
        if result.source != RewriteSource::Remote || self.ai_city_epoch() != task.city_epoch {
            return;
        }
        let Some(proposal) = result.value else {
            return;
        };
        let Some(entry) = self.proposals.pending.get_mut(&task.proposal_id) else {
            return;
        };
        // 文案必须与本地效果所属的模板一致，不能跟随模型切换模板。
        if entry.city_epoch != task.city_epoch || entry.card.template_id != proposal.template_id {
            return;
        }
        entry.card.topic = proposal.title;
        entry.card.option_a = proposal.option_a;
        entry.card.option_b = proposal.option_b;
    }

    pub fn proposal_status(&self) -> ProposalStatus {
        let scheduler = &self.proposals;
        let (current_buzz, history) = match scheduler.issues.split_last() {
            Some((current, past)) => (Some(current.clone()), past),
            None => (None, &[][..]),
        };
        ProposalStatus {
            city_epoch: self.engine.city_epoch(),
            pending: scheduler
                .pending
                .values()
                .next()
                .map(|item| PendingProposal {
                    effects_a: item.effects_a.clone(),
                    effects_b: item.effects_b.clone(),
                    ..item.card.clone()
                }),
            active_policies: self.engine.state().active_policies().copied().collect(),
            current_buzz,
            buzz_history: history.to_vec(),
        }
    }

    pub(super) fn pending_proposal_id(&self) -> Option<u64> {
        self.proposals.pending.keys().next().copied()
    }

    // 倍速变化前也采样，哪怕暂停和恢复之间没有一次 pump，暂停时间也不会混入 R8。
    pub(super) fn sample_proposal_clock(&mut self) {
        let now = self.scheduler.clock.now_ms();
        let scheduler = &mut self.proposals;
        if self.scheduler.speed() != SimSpeed::Paused {
            scheduler.running_ms = scheduler
                .running_ms
                .saturating_add(now.saturating_sub(scheduler.sampled_ms));
        }
        scheduler.sampled_ms = now;
    }

    pub fn proposal_resolve(
        &mut self,
        proposal_id: u64,
        option: ProposalResult,
    ) -> Result<DispatchOutcome, IpcError> {
        if option == ProposalResult::Shelved {
            return Err(invalid("玩家只能表决 A 或 B"));
        }
        self.sample_proposal_clock();
        self.commit_proposal(proposal_id, option)
    }

    fn commit_proposal(
        &mut self,
        proposal_id: u64,
        result: ProposalResult,
    ) -> Result<DispatchOutcome, IpcError> {
        check_safe_u64(proposal_id)?;
        let state = self.engine.state();
        let entry = self
            .proposals
            .pending
            .get(&proposal_id)
            .filter(|entry| entry.city_epoch == self.engine.city_epoch())
            .ok_or_else(|| invalid("提案不存在或已经处理"))?;
        if proposal_id <= state.proposal_seq
            || state
                .ai_proposal_history
                .iter()
                .any(|past| past.proposal_id == proposal_id)
        {
            return Err(invalid("提案已经处理"));
        }
        // 表决可能先于下一次 pump 到达。锁内先搁置，仍通过原通道广播搁置帧。
        let expired = entry.expired(state.tick, self.proposals.running_ms);
        let late_vote = expired && result != ProposalResult::Shelved;
        let result = if expired {
            ProposalResult::Shelved
        } else if result == ProposalResult::Shelved {
            return Err(invalid("提案尚未到期"));
        } else {
            result
        };
        check_safe_u64(state.command_seq.saturating_add(1))?;
        check_safe_u64(self.engine.state_seq().saturating_add(1))?;
        self.engine.hud_snapshot().validate_safe_integers()?;
        let effects = match result {
            ProposalResult::A => entry.effects_a.clone(),
            ProposalResult::B => entry.effects_b.clone(),
            ProposalResult::Shelved => Vec::new(),
        };
        let mut outcome = self.execute_command(SimCommand::ResolveProposal {
            proposal_id,
            result,
            arrived_tick: entry.card.arrived_tick,
            template_id: entry.card.template_id.clone(),
            template_version: entry.template_version.into(),
            effects,
        })?;
        if outcome.result.ok {
            self.proposals.pending.remove(&proposal_id);
            // execute_command 出帧时登记表尚未移除本次提案。
            if let Some(frame) = &mut outcome.frame {
                frame.council_pending_id = Some(self.pending_proposal_id().unwrap_or(0));
            }
            if late_vote {
                // 回放中的搁置已成功。给调用方的结果只回答本次玩家表决。
                outcome.result.ok = false;
                outcome.result.error = Some(CommandErrorCode::InvalidArgument {
                    message: "提案已自动搁置，表决未生效".into(),
                });
            }
        }
        Ok(outcome)
    }

    pub(super) fn advance_with_proposals(
        &mut self,
        mut ticks: u64,
    ) -> Result<Option<StateFrame>, IpcError> {
        let mut frame = None;
        loop {
            // 大批次也要逐月观察月报，不能等最近 12 个月的窗口滚过盈利月才检查。
            let tick = self.engine.state().tick;
            let until_close = MONTH_TICKS - tick % MONTH_TICKS;
            let mut step = ticks.min(until_close);
            if let Some(entry) = self.proposals.pending.values().next() {
                let age = tick.saturating_sub(entry.card.arrived_tick);
                if age < MONTH_TICKS {
                    step = step.min(MONTH_TICKS - age);
                }
            }
            if step > 0 {
                merge_frame(&mut frame, self.engine.step_ticks_frame(step));
                ticks -= step;
            }
            self.sample_proposal_clock();
            let tick = self.engine.state().tick;
            let expired = self
                .proposals
                .pending
                .values()
                .next()
                .filter(|item| item.expired(tick, self.proposals.running_ms))
                .map(|item| item.card.proposal_id);
            if let Some(id) = expired {
                let outcome = self.commit_proposal(id, ProposalResult::Shelved)?;
                if !outcome.result.ok {
                    return Err(invalid("自动搁置提案失败"));
                }
                merge_frame(&mut frame, outcome.frame);
            }
            if step > 0 {
                self.proposals.check(&self.engine, step == until_close)?;
            }
            if ticks == 0 {
                return Ok(frame);
            }
            // 只读取中间段的结果，保持每段出帧一次。最后一段由 advance_ticks 观察。
            self.observe_playtest();
        }
    }
}

// pump 一次只广播一帧。保留之前各段改变的格子，同一格以最后一帧为准。
fn merge_frame(batch: &mut Option<StateFrame>, next: Option<StateFrame>) {
    let Some(mut next) = next else { return };
    if let Some(previous) = batch.take() {
        if !previous.dirty_tiles.is_empty() {
            next.dirty_tiles.extend(previous.dirty_tiles);
            next.dirty_tiles.sort_by_key(|tile| tile.index);
            next.dirty_tiles.dedup_by_key(|tile| tile.index);
        }
    }
    *batch = Some(next);
}
