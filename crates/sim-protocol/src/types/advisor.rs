//! 市政顾问的只读诊断结果（sim-rules §10.3）和壳层草案协议（tech-architecture §5.3）。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{check_safe_u64, CommandErrorCode, CommandResult, IpcError};

/// 本地模式的三个快捷问题（D-G-21）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorQueryKind {
    /// 排查当前最大经营瓶颈
    DiagnoseBottleneck,
    /// 优化税率与收支
    OptimizeFinances,
    /// 推荐扩建位置
    RecommendExpansion,
}

/// 本次回答的实际来源，独立于城市配置的 AiMode。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorMode {
    LocalRules,
    RemoteLlm,
}

/// D-G-20 只传目标百分数，缺省项保持不变。预览时从最新 HUD 读取原值。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorTaxPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub residential: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub commercial: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub industrial: Option<u8>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorBudgetPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub power: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub water: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorHighlightKind {
    /// 青色选址框（tech-architecture §7.2）。
    #[serde(rename = "recommend")]
    Recommendation,
    /// 橙红色告警框。
    Alert,
}

/// 与 TileCoord 相同的有符号格坐标，左上角为锚点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorHighlight {
    pub x: i32,
    pub y: i32,
    pub width: u8,
    pub height: u8,
    pub kind: AdvisorHighlightKind,
    pub label: String,
}

/// 同一张财政卡可同时给出两种补丁（A01）。高亮只供定位，不进入模拟指令。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum AdvisorActionPatch {
    AdjustFinances {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        taxes: Option<AdvisorTaxPatch>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        budget: Option<AdvisorBudgetPatch>,
    },
    HighlightTile {
        highlight: AdvisorHighlight,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorActionCard {
    pub label: String,
    pub patch: AdvisorActionPatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorRuleHit {
    pub rule_id: String,
    pub summary: String,
    pub detail: String,
    /// 纯提示（A19）或无可执行改动时省略。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub action: Option<AdvisorActionCard>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorDiagnosis {
    pub mode: AdvisorMode,
    pub query: AdvisorQueryKind,
    pub summary: String,
    /// 按规则优先级排列，最多三条。
    pub items: Vec<AdvisorRuleHit>,
    #[ts(type = "number")]
    pub state_tick: u64,
}

impl AdvisorDiagnosis {
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.state_tick)?;
        Ok(())
    }
}

/// G-T4，按实际运行的 Tick 计算，达到上界即过期。
pub const ADVISOR_DRAFT_TICKS: u64 = 900;

/// 内部指令只携带这两种确定的目标补丁，不能嵌入高亮或任意 SimCommand。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorFinanceActions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub taxes: Option<AdvisorTaxPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub budget: Option<AdvisorBudgetPatch>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorDraftStatus {
    Pending,
    Applied,
    Ignored,
    Expired,
    /// 未登记或属于已切走的城市。
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorDraft {
    #[ts(type = "number")]
    pub draft_id: u64,
    pub city_epoch: u32,
    #[ts(type = "number")]
    pub created_tick: u64,
    #[ts(type = "number")]
    pub expires_at_tick: u64,
    pub rule_id: String,
    pub label: String,
    pub actions: AdvisorFinanceActions,
    pub status: AdvisorDraftStatus,
}

/// 通过 rule_id 关联原始诊断中的动作卡。纯定位和提示没有草案。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorResponse {
    pub city_epoch: u32,
    pub diagnosis: AdvisorDiagnosis,
    pub drafts: Vec<AdvisorDraft>,
}

/// 与 HUD 的字段名一致，数值单位为百分数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AdvisorDraftField {
    TaxR,
    TaxC,
    TaxI,
    BudgetPower,
    BudgetWater,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorDraftChange {
    pub field: AdvisorDraftField,
    pub before: u8,
    pub after: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdvisorDraftPreview {
    #[ts(type = "number")]
    pub draft_id: u64,
    pub status: AdvisorDraftStatus,
    pub changes: Vec<AdvisorDraftChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum AdvisorDraftResult {
    Applied { command: CommandResult },
    Ignored,
    Rejected { status: AdvisorDraftStatus },
    CommandRejected { error: CommandErrorCode },
}
