//! 议会提案、限时政策与市民热搜（sim-rules §9）。只有壳层可以把选项展开成效果。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{check_safe_u64, IpcError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProposalResult {
    A,
    B,
    /// 自动搁置也消费提案 ID。
    Shelved,
}

/// §9.1 模板和回放共用的效果白名单。国库增量按整元给出，入账时换算成分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum ProposalEffect {
    TreasuryDelta { amount_yuan: i32 },
    HappinessTempBonus { delta: i16, months: u8 },
    TaxIncomeMultiplierPct { pct_delta: i16, months: u8 },
    EmploymentTempBonus { jobs_delta: i16, months: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PolicyGroup {
    Happiness,
    TaxIncome,
    Employment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ActivePolicy {
    pub group: PolicyGroup,
    /// 按组分别表示满意度分值、税收倍率增减的百分点、岗位数。
    pub value: i16,
    #[ts(type = "number")]
    pub start_tick: u64,
    #[ts(type = "number")]
    pub expires_at_tick: u64,
    #[ts(type = "number")]
    pub proposal_id: u64,
}

impl ActivePolicy {
    pub fn is_active_at(&self, tick: u64) -> bool {
        (self.start_tick..self.expires_at_tick).contains(&tick)
    }

    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.start_tick)?;
        check_safe_u64(self.expires_at_tick)?;
        check_safe_u64(self.proposal_id)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProposalHistoryEntry {
    #[ts(type = "number")]
    pub proposal_id: u64,
    pub template_id: String,
    pub result: ProposalResult,
    #[ts(type = "number")]
    pub arrived_tick: u64,
    #[ts(type = "number")]
    pub resolved_tick: u64,
}

impl ProposalHistoryEntry {
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.proposal_id)?;
        check_safe_u64(self.arrived_tick)?;
        check_safe_u64(self.resolved_tick)?;
        Ok(())
    }
}

/// 每期只下发已填好本城数据的两条或三条文本（§10.2）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum BuzzHeadlines {
    Two([String; 2]),
    Three([String; 3]),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BuzzIssue {
    #[ts(type = "number")]
    pub tick: u64,
    pub headlines: BuzzHeadlines,
}

impl BuzzIssue {
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.tick)?;
        Ok(())
    }
}

/// 供议会卡片展示。表决时以壳层登记表中的效果为准。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PendingProposal {
    #[ts(type = "number")]
    pub proposal_id: u64,
    #[ts(type = "number")]
    pub arrived_tick: u64,
    pub template_id: String,
    pub topic: String,
    pub option_a: String,
    pub option_b: String,
    #[serde(default)]
    pub effects_a: Vec<ProposalEffect>,
    #[serde(default)]
    pub effects_b: Vec<ProposalEffect>,
}

/// 一次查询读取同一城市的提案、生效政策和热搜。往期按时间升序，不含当前期。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProposalStatus {
    pub city_epoch: u32,
    pub pending: Option<PendingProposal>,
    pub active_policies: Vec<ActivePolicy>,
    pub current_buzz: Option<BuzzIssue>,
    pub buzz_history: Vec<BuzzIssue>,
}
