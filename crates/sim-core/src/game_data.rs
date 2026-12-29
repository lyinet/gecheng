use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sim_protocol::ProposalEffect;

/// 编译期嵌入 16 组建筑数值表（tech-architecture §2.4，D-T-03）
pub const BUILDINGS_JSON_RAW: &str = include_str!("../../../packages/game-data/buildings.json");

/// 编译期嵌入临时规则开关配置（tech-architecture §2.4）
pub const RULES_PROFILE_JSON_RAW: &str =
    include_str!("../../../packages/game-data/rules_profile.json");

pub const PROPOSAL_TEMPLATES_JSON_RAW: &str =
    include_str!("../../../packages/game-data/proposal_templates.json");
pub const BUZZ_TEMPLATES_JSON_RAW: &str =
    include_str!("../../../packages/game-data/buzz_templates.json");

#[derive(Debug, Clone, Deserialize)]
pub struct ProposalTemplate {
    pub template_id: String,
    pub trigger: String,
    pub topic: String,
    pub option_a: ProposalOption,
    pub option_b: ProposalOption,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProposalOption {
    pub text: String,
    #[serde(deserialize_with = "deserialize_template_effects")]
    pub effects: Vec<ProposalEffect>,
}

// 协议反序列化会忽略多余字段。模板须在丢弃字段前检查一次性收支没有期限。
fn deserialize_template_effects<'de, D>(de: D) -> Result<Vec<ProposalEffect>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;

    let mut effects = Vec::new();
    for raw in Vec::<serde_json::Value>::deserialize(de)? {
        let has_months = raw.get("months").is_some();
        let effect = serde_json::from_value(raw).map_err(D::Error::custom)?;
        if has_months && matches!(effect, ProposalEffect::TreasuryDelta { .. }) {
            return Err(D::Error::custom("TreasuryDelta 不能指定 months"));
        }
        effects.push(effect);
    }
    Ok(effects)
}

#[derive(Debug, Clone, Deserialize)]
pub struct BuzzTemplate {
    pub template_id: String,
    pub trigger: String,
    pub text: String,
}

/// 建筑静态数值表根结构（仅保留参与模拟计算与口径校验的字段，排除 visualSpec）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingsCatalog {
    pub schema_version: u32,
    pub zone_cost_cents: i64,
    pub buildings: Vec<BuildingDef>,
}

/// 单个建筑定义（精确对齐 packages/game-data/buildings.json，排除 visualSpec）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingDef {
    pub def_id: String,
    pub name: String,
    pub category: String,
    pub footprint: [u8; 2],
    pub cost_cents: i64,
    pub monthly_upkeep_cents: i64,
    pub power_delta: i32,
    pub water_delta: i32,
    pub conducts_power: bool,
    pub conducts_water: bool,
    pub residents: u32,
    pub jobs: u32,
    pub pollution_intensity: u8,
    pub pollution_radius: u8,
    pub park_intensity: u8,
    pub park_radius: u8,
    pub extra_monthly_tax_cents: i64,
    pub displaced_jobs: u32,
    pub city_owned: bool,
    pub unlock: String,
    pub since: String,
}

/// 单条临时规则开关（E1–E4，对应 packages/game-data/rules_profile.json 数组元素）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSwitch {
    pub id: String,
    pub description: String,
    pub effective_at: String,
    pub removed_at: String,
    pub enabled: bool,
}

/// 新城、读档与回放使用同一组覆盖值。未指定的开关沿用内嵌配置。
#[derive(Debug, Clone, Copy, Default)]
pub struct RuleOverrides {
    pub e3: Option<bool>,
}

/// 已校验的游戏数据表及稳定哈希
#[derive(Debug, Clone)]
pub struct GameData {
    pub catalog: BuildingsCatalog,
    pub rules_profile: Vec<RuleSwitch>,
    pub proposal_templates: Vec<ProposalTemplate>,
    pub buzz_templates: Vec<BuzzTemplate>,
    /// 排除 visualSpec 后的稳定 SHA-256 十六进制摘要（用于存档校验与状态验证）
    pub game_data_hash: String,
}

impl GameData {
    /// 从编译期嵌入的 JSON 加载并校验游戏数据表
    pub fn load_embedded() -> Result<Self, String> {
        Self::load_with_rules(RuleOverrides::default())
    }

    pub(crate) fn load_with_rules(overrides: RuleOverrides) -> Result<Self, String> {
        let catalog: BuildingsCatalog = serde_json::from_str(BUILDINGS_JSON_RAW)
            .map_err(|e| format!("解析 buildings.json 失败: {e}"))?;
        let mut rules_profile: Vec<RuleSwitch> = serde_json::from_str(RULES_PROFILE_JSON_RAW)
            .map_err(|e| format!("解析 rules_profile.json 失败: {e}"))?;
        if let Some(enabled) = overrides.e3 {
            let rule = rules_profile
                .iter_mut()
                .find(|rule| rule.id == "E3")
                .ok_or("rules_profile.json 缺少 E3")?;
            rule.enabled = enabled;
        }

        if catalog.buildings.is_empty() {
            return Err("buildings.json 不得为空".to_string());
        }

        let proposal_templates: Vec<ProposalTemplate> =
            serde_json::from_str(PROPOSAL_TEMPLATES_JSON_RAW)
                .map_err(|e| format!("解析 proposal_templates.json 失败: {e}"))?;
        let buzz_templates: Vec<BuzzTemplate> = serde_json::from_str(BUZZ_TEMPLATES_JSON_RAW)
            .map_err(|e| format!("解析 buzz_templates.json 失败: {e}"))?;
        validate_templates(&proposal_templates, &buzz_templates)?;

        // 回放携带展开后的效果，模板不参与既有存档的游戏数据哈希。
        let game_data_hash = compute_game_data_hash(&catalog, &rules_profile);
        Ok(Self {
            catalog,
            rules_profile,
            proposal_templates,
            buzz_templates,
            game_data_hash,
        })
    }

    pub fn e3_enabled(&self) -> bool {
        self.rules_profile
            .iter()
            .any(|rule| rule.id == "E3" && rule.enabled)
    }

    /// 按建筑定义 ID 查询数值定义
    pub fn find_building(&self, def_id: &str) -> Option<&BuildingDef> {
        self.catalog.buildings.iter().find(|b| b.def_id == def_id)
    }
}

fn validate_proposal_text(id: &str, field: &str, text: &str) -> Result<(), String> {
    if text.trim().is_empty() || text.chars().any(char::is_numeric) || text.contains(['{', '}']) {
        return Err(format!("{id} {field} 文案须非空且不能包含数字或占位符"));
    }
    Ok(())
}

fn validate_option(id: &str, label: &str, option: &ProposalOption) -> Result<(), String> {
    validate_proposal_text(id, label, &option.text)?;
    let mut gain = false;
    let mut cost = false;
    for &effect in &option.effects {
        let (value, range, duration) = match effect {
            ProposalEffect::TreasuryDelta { amount_yuan } => (amount_yuan, -5000..=5000, None),
            ProposalEffect::HappinessTempBonus { delta, months } => {
                (i32::from(delta), -10..=10, Some(months))
            }
            ProposalEffect::TaxIncomeMultiplierPct { pct_delta, months } => {
                (i32::from(pct_delta), -15..=15, Some(months))
            }
            ProposalEffect::EmploymentTempBonus { jobs_delta, months } => {
                (i32::from(jobs_delta), -200..=500, Some(months))
            }
        };
        if !range.contains(&value) || duration.is_some_and(|m| !(1..=6).contains(&m)) {
            return Err(format!("{id} 选项 {label} 效果越界：{effect:?}"));
        }
        gain |= value > 0;
        cost |= value < 0;
    }
    if !gain || !cost {
        return Err(format!("{id} 选项 {label} 必须同时包含收益和代价"));
    }
    Ok(())
}

fn validate_buzz_text(id: &str, text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(format!("{id} 热搜文案为空"));
    }
    let mut rest = text;
    while let Some(index) = rest.find(['{', '}']) {
        rest = ["{city_name}", "{population}", "{unemployment_rate}"]
            .into_iter()
            .find_map(|key| rest[index..].strip_prefix(key))
            .ok_or_else(|| format!("{id} 含未知或不完整的占位符：{text}"))?;
    }
    Ok(())
}

/// §10.1 每类触发对应固定的两个提案。§10.2 另有日常热搜。
fn validate_templates(proposals: &[ProposalTemplate], buzz: &[BuzzTemplate]) -> Result<(), String> {
    if proposals.len() != 12 {
        return Err(format!("提案模板应为 12 个，实际为 {}", proposals.len()));
    }
    if buzz.len() < 40 {
        return Err(format!("热搜模板至少 40 条，实际为 {}", buzz.len()));
    }

    let mut ids = BTreeSet::new();
    let mut triggers = BTreeSet::from(["daily"]);
    for proposal in proposals {
        let id = proposal.template_id.as_str();
        if !ids.insert(id) {
            return Err(format!("template_id 重复：{id}"));
        }
        let trigger = match id {
            "deficit_bond" | "deficit_land" => "deficit",
            "pollution_cap" | "pollution_green" => "pollution",
            "power_subsidy" | "power_limit" => "power",
            "jobs_training" | "jobs_quota" => "jobs",
            "ai_open_day" | "ai_hearing" => "ai",
            "city_festival" | "city_invest" => "city",
            _ => return Err(format!("未知提案 template_id：{id}")),
        };
        if proposal.trigger != trigger {
            return Err(format!("{id} 触发类别应为 {trigger}"));
        }
        triggers.insert(trigger);
        validate_proposal_text(id, "议题", &proposal.topic)?;
        validate_option(id, "A", &proposal.option_a)?;
        validate_option(id, "B", &proposal.option_b)?;
    }

    let mut covered = BTreeSet::new();
    for item in buzz {
        let id = item.template_id.as_str();
        if id.trim().is_empty() || !ids.insert(id) {
            return Err(format!("热搜 template_id 为空或重复：{id}"));
        }
        if !triggers.contains(item.trigger.as_str()) {
            return Err(format!("{id} 未知热搜类别：{}", item.trigger));
        }
        covered.insert(item.trigger.as_str());
        validate_buzz_text(id, &item.text)?;
    }
    if let Some(missing) = triggers.difference(&covered).next() {
        return Err(format!("热搜缺少类别：{missing}"));
    }
    Ok(())
}

/// 对参与模拟计算的数据表做定宽小端规范编码后计算 SHA-256（排除 visualSpec）
fn compute_game_data_hash(catalog: &BuildingsCatalog, rules_profile: &[RuleSwitch]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"GECHENG_GAME_DATA_V1");
    hasher.update(catalog.schema_version.to_le_bytes());
    hasher.update(catalog.zone_cost_cents.to_le_bytes());

    // 按 def_id 排序后哈希，确保与 JSON 数组顺序无关的确定性
    let mut sorted_buildings: Vec<&BuildingDef> = catalog.buildings.iter().collect();
    sorted_buildings.sort_by(|a, b| a.def_id.cmp(&b.def_id));
    hasher.update((sorted_buildings.len() as u32).to_le_bytes());
    for b in sorted_buildings {
        update_str(&mut hasher, &b.def_id);
        update_str(&mut hasher, &b.category);
        hasher.update(b.footprint);
        hasher.update(b.cost_cents.to_le_bytes());
        hasher.update(b.monthly_upkeep_cents.to_le_bytes());
        hasher.update(b.power_delta.to_le_bytes());
        hasher.update(b.water_delta.to_le_bytes());
        hasher.update([
            u8::from(b.conducts_power),
            u8::from(b.conducts_water),
            u8::from(b.city_owned),
            b.pollution_intensity,
            b.pollution_radius,
            b.park_intensity,
            b.park_radius,
        ]);
        hasher.update(b.residents.to_le_bytes());
        hasher.update(b.jobs.to_le_bytes());
        hasher.update(b.extra_monthly_tax_cents.to_le_bytes());
        hasher.update(b.displaced_jobs.to_le_bytes());
        update_str(&mut hasher, &b.unlock);
        update_str(&mut hasher, &b.since);
    }

    let mut sorted_rules: Vec<&RuleSwitch> = rules_profile.iter().collect();
    sorted_rules.sort_by(|a, b| a.id.cmp(&b.id));
    hasher.update((sorted_rules.len() as u32).to_le_bytes());
    for r in sorted_rules {
        update_str(&mut hasher, &r.id);
        hasher.update([u8::from(r.enabled)]);
        update_str(&mut hasher, &r.effective_at);
        update_str(&mut hasher, &r.removed_at);
    }

    hex_encode(&hasher.finalize())
}

fn update_str(hasher: &mut Sha256, s: &str) {
    hasher.update((s.len() as u32).to_le_bytes());
    hasher.update(s.as_bytes());
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::validate_buzz_text;

    #[test]
    fn unknown_buzz_placeholder_fails_alongside_a_known_one() {
        let text = "{city_name}今日天气：{weather}";
        let error = validate_buzz_text("buzz_example", text).unwrap_err();
        assert!(error.contains("{weather}"));
    }
}
