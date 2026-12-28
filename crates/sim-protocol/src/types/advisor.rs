//! 市政顾问的只读诊断结果（sim-rules §10.3）。不包含待确认草案的会话状态。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{check_safe_u64, IpcError};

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
