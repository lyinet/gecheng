use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 编译期嵌入 16 组建筑数值表（tech-architecture §2.4，D-T-03）
pub const BUILDINGS_JSON_RAW: &str = include_str!("../../../packages/game-data/buildings.json");

/// 编译期嵌入临时规则开关配置（tech-architecture §2.4）
pub const RULES_PROFILE_JSON_RAW: &str =
    include_str!("../../../packages/game-data/rules_profile.json");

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
        // 规则版本 5 已移除 E4。共享配置同步前，新城、读档和回放均以实际开关计算数据哈希。
        rules_profile
            .iter_mut()
            .find(|rule| rule.id == "E4")
            .ok_or("rules_profile.json 缺少 E4")?
            .enabled = false;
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

        let game_data_hash = compute_game_data_hash(&catalog, &rules_profile);
        Ok(Self {
            catalog,
            rules_profile,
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
