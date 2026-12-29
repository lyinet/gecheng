use serde::{Deserialize, Serialize};
use ts_rs::TS;

mod advisor;
mod ai;
mod proposal;
pub use advisor::*;
pub use ai::*;
pub use proposal::*;

/// 地图宽度（格）
pub const MAP_WIDTH: u16 = 64;
/// 地图高度（格）
pub const MAP_HEIGHT: u16 = 64;
/// 地图总格数（64 × 64）
pub const TILE_COUNT: usize = (MAP_WIDTH as usize) * (MAP_HEIGHT as usize);

/// 热力图头为 city_epoch (u32 LE) 和 state_seq (u64 LE)，其后每格一个字节。
pub const OVERLAY_HEADER_BYTES: usize = 12;
pub const POWER_OVERLAY_NONE: u8 = 0;
pub const POWER_OVERLAY_UNPOWERED: u8 = 64;
pub const POWER_OVERLAY_POWERED: u8 = 192;
pub const POWER_OVERLAY_SOURCE: u8 = 255;
pub const WATER_OVERLAY_NONE: u8 = 0;
pub const WATER_OVERLAY_UNWATERED: u8 = 64;
pub const WATER_OVERLAY_WATERED: u8 = 192;
pub const WATER_OVERLAY_SOURCE: u8 = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum OverlayLayer {
    Power,
    Water,
    Pollution,
    LandValue,
}

/// §8.2 环境热力图逐格编码。检查器保留 0..=100 的原值。
pub fn encode_environment_value(value: u8) -> u8 {
    (u16::from(value.min(100)) * 255 / 100) as u8
}

/// sim_get_overlay 的原始 IPC 载荷（tech-architecture §5.2、§8.2）。
pub fn encode_overlay(city_epoch: u32, state_seq: u64, tiles: &[u8; TILE_COUNT]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(OVERLAY_HEADER_BYTES + TILE_COUNT);
    bytes.extend_from_slice(&city_epoch.to_le_bytes());
    bytes.extend_from_slice(&state_seq.to_le_bytes());
    bytes.extend_from_slice(tiles);
    bytes
}

/// JS 安全整数上界：2^53 - 1（D-T-02）
pub const MAX_SAFE_INT: i64 = 9_007_199_254_740_991;
/// JS 安全整数下界：-(2^53 - 1)（D-T-02）
pub const MIN_SAFE_INT: i64 = -MAX_SAFE_INT;

/// 道路 4-bit 邻接掩码位定义（tech-architecture §8.3，D-T-15）
pub const ROAD_MASK_N: u8 = 1;
pub const ROAD_MASK_E: u8 = 2;
pub const ROAD_MASK_S: u8 = 4;
pub const ROAD_MASK_W: u8 = 8;

/// 地块状态位掩码（tech-architecture §5.2）
pub const TILE_FLAG_CONSTRUCTING: u8 = 1 << 0;
pub const TILE_FLAG_NO_POWER: u8 = 1 << 1;
pub const TILE_FLAG_NO_WATER: u8 = 1 << 2;
pub const TILE_FLAG_STALLED: u8 = 1 << 3;
pub const TILE_FLAG_ABANDONED: u8 = 1 << 4;

/// 校验有符号 64 位整数在 JS 安全整数范围内（±(2^53 - 1)）
pub fn check_safe_i64(value: i64) -> Result<i64, IpcError> {
    if !(MIN_SAFE_INT..=MAX_SAFE_INT).contains(&value) {
        return Err(IpcError {
            code: IpcErrorCode::UnsafeIntegerRange,
            message: format!("整数 {value} 超出跨 IPC 安全范围"),
        });
    }
    Ok(value)
}

/// 校验无符号 64 位整数在 JS 安全整数范围内（0..=2^53 - 1）
pub fn check_safe_u64(value: u64) -> Result<u64, IpcError> {
    if value > MAX_SAFE_INT as u64 {
        return Err(IpcError {
            code: IpcErrorCode::UnsafeIntegerRange,
            message: format!("无符号整数 {value} 超出跨 IPC 安全范围"),
        });
    }
    Ok(value)
}

/// 模拟倍速（tech-architecture §5.4，sim-rules §2）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SimSpeed {
    Paused,
    X1,
    X2,
    X4,
}

/// AI 运行模式（tech-architecture §5.2）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiMode {
    LocalRule,
    RemoteLlm,
}

/// 地形类型（sim-rules §4 补充规则 6）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum TerrainKind {
    Plain = 0,
    Water = 1,
    Mountain = 2,
}

/// 区划类型（tech-architecture §5.3）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ZoneKind {
    Residential = 0,
    Commercial = 1,
    Industrial = 2,
}

/// 地块占用类型（tech-architecture §5.2）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum TileOccupancy {
    Empty = 0,
    Road = 1,
    PowerLine = 2,
    Zone = 3,
    Building = 4,
}

/// 格网坐标（使用有符号整数以便指令层显式校验越界）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TileCoord {
    pub x: i32,
    pub y: i32,
}

/// L 型铺路折弯方向（tech-architecture §5.3，§8.4 Tab 翻转）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BendDirection {
    HorizontalFirst,
    VerticalFirst,
}

/// 地块快照（tech-architecture §5.2）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TileSnapshot {
    /// 行主序下标：y * 64 + x（0..4096）
    pub index: u16,
    pub terrain: TerrainKind,
    pub occupancy: TileOccupancy,
    pub zone: Option<ZoneKind>,
    pub def_id: Option<String>,
    pub level: u8,
    #[ts(type = "number | null")]
    pub building_id: Option<u64>,
    pub is_anchor: bool,
    /// 道路 4-bit 掩码（N=1, E=2, S=4, W=8）
    pub road_mask: u8,
    /// 状态位掩码（TILE_FLAG_*）
    pub flags: u8,
    /// 朝向（0..=3）
    pub rotation: u8,
}

/// 检查器与全量快照共用城市纪元、帧序号和行主序下标。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TileInspection {
    pub city_epoch: u32,
    #[ts(type = "number")]
    pub state_seq: u64,
    pub index: u16,
    /// 空地、非导体和尚未接入已发布电网的地块为 null。
    pub power: Option<PowerInspection>,
    /// 空地和未接入已发布供水分量的地块为 null。
    pub water: Option<WaterInspection>,
}

impl TileInspection {
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.state_seq)?;
        if let Some(building) = self.power.as_ref().and_then(|p| p.building.as_ref()) {
            check_safe_u64(building.building_id)?;
        }
        if let Some(building) = self.water.as_ref().and_then(|w| w.building.as_ref()) {
            check_safe_u64(building.building_id)?;
        }
        Ok(())
    }
}

/// sim_inspect_building 按占格查询，整栋共享锚点、容量和环境均值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BuildingInspection {
    pub city_epoch: u32,
    #[ts(type = "number")]
    pub state_seq: u64,
    /// 请求的地块下标，可能与左上角锚点不同。
    pub index: u16,
    #[ts(type = "number")]
    pub building_id: u64,
    pub anchor_index: u16,
    pub def_id: String,
    pub level: u8,
    pub abandoned: bool,
    /// 常住人口在断供时保留，荒废后清零。
    pub residents: u32,
    pub resident_capacity: u32,
    /// 当前运转岗位。断供或荒废时为零，容量仍取原等级定义。
    pub jobs: u32,
    pub job_capacity: u32,
    /// 最近发布的水电状态。尚未分配或不适用时为 null。
    pub powered: Option<bool>,
    pub watered: Option<bool>,
    /// 上次日结的占格均值，范围 0..=100。
    pub land_value: u8,
    pub pollution: u8,
    pub good_days: u16,
    pub bad_days: u16,
    pub recover_days: u16,
    /// 住宅为满意度，商业和工业为经营适宜度，市政设施为 null。
    pub satisfaction: Option<SatisfactionBreakdown>,
}

impl BuildingInspection {
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.state_seq)?;
        check_safe_u64(self.building_id)?;
        Ok(())
    }
}

/// §8.4 六项有符号分值和加上基础分后截断到 0..=100 的总分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SatisfactionBreakdown {
    pub tax: i16,
    pub utilities: i16,
    pub pollution: i16,
    pub employment: i16,
    pub park: i16,
    pub policy: i16,
    pub total: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PowerInspection {
    /// 连通分量内的最小地块下标。供需、实际分配量和缺电状态均为分量口径。
    pub component_id: u16,
    pub supply: u32,
    pub demand: u32,
    pub allocated: u32,
    pub has_outage: bool,
    /// 分量内有未供电负荷且没有电源设施。含电站但拨款为零属于容量不足。
    pub is_island_outage: bool,
    /// 道路和高压线只有分量信息。
    pub building: Option<BuildingPowerInspection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BuildingPowerInspection {
    #[ts(type = "number")]
    pub building_id: u64,
    pub anchor_index: u16,
    pub is_source: bool,
    pub powered: bool,
    /// 只有耗电且未获供电的建筑才置位，与 TILE_FLAG_NO_POWER 同义。
    pub is_unpowered_load: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WaterInspection {
    /// 供水分量内最小的导体格下标。供需、实际分配量和缺水状态均为分量口径。
    pub component_id: u16,
    pub supply: u32,
    pub demand: u32,
    pub allocated: u32,
    pub has_outage: bool,
    /// 分量内有未供水负荷且没有水源。水塔拨款为零属于容量不足。
    pub is_island_outage: bool,
    /// 道路只有分量信息。
    pub building: Option<BuildingWaterInspection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BuildingWaterInspection {
    #[ts(type = "number")]
    pub building_id: u64,
    pub anchor_index: u16,
    pub is_source: bool,
    pub watered: bool,
    /// 只有需水且未获供水的建筑才置位，与 TILE_FLAG_NO_WATER 同义。
    pub is_unwatered_load: bool,
}

/// 单个月的月结收支记录（sim-rules §7.3；v0.0.0.4 起随 HudSnapshot 下发；v0.0.1.0 扩商业、工业税，D-T-49）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MonthRecord {
    pub year: u32,
    /// 月份 1..=12
    pub month: u8,
    /// 住宅税（单位：分）
    #[ts(type = "number")]
    pub residential_tax_cents: i64,
    /// 商业税（单位：分；v0.0.1.0 新增）
    #[ts(type = "number")]
    pub commercial_tax_cents: i64,
    /// 工业税（单位：分；v0.0.1.0 新增）
    #[ts(type = "number")]
    pub industrial_tax_cents: i64,
    /// AI 附加税（分，旧档默认为 0）
    #[serde(default)]
    #[ts(type = "number")]
    pub ai_tax_cents: i64,
    /// 设施维护合计（分，含道路、电力和供水，沿用原字段名）
    #[ts(type = "number")]
    pub road_upkeep_cents: i64,
    /// 提案的一次性收支（分，收入为正）。已即时入账，缺省为零，不再计入月结净额。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    #[ts(type = "number")]
    pub one_time_cents: Option<i64>,
    /// 净收支 = 住宅税 + 商业税 + 工业税 + AI 附加税 − 设施维护合计（分，可为负）
    #[ts(type = "number")]
    pub net_cents: i64,
}

/// 声明顺序即预警展示顺序（sim-rules §15）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ConditionAlertKind {
    PowerOutage,
    WaterShortage,
    FiscalDeficit,
    ResidentialPollution,
    HighUnemployment,
    Abandoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub struct ConditionAlert {
    pub kind: ConditionAlertKind,
    /// 按栋计数，全市指标为 0。
    pub affected_count: u32,
    /// 受影响建筑的最小锚点下标，全市指标为 None。
    pub target_index: Option<u16>,
}

/// 顶栏与全局 HUD 快照（tech-architecture §5.2）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct HudSnapshot {
    #[ts(type = "number")]
    pub tick: u64,
    pub year: u32,
    pub month: u8,
    pub day: u8,
    pub speed: SimSpeed,
    /// 国库余额（单位：分，¥1 = 100 分）
    #[ts(type = "number")]
    pub treasury_cents: i64,
    /// 上月净收支（单位：分）
    #[ts(type = "number")]
    pub last_month_net_cents: i64,
    /// 最近 12 个月的月度收支记录，内核维护为时间升序（最早在前）；前端展示倒序
    pub monthly_records: Vec<MonthRecord>,
    /// 住宅税率（0–20%）
    pub tax_r: u8,
    /// 商业税率（0–20%）
    pub tax_c: u8,
    /// 工业税率（0–20%）
    pub tax_i: u8,
    /// 电力拨款（0–100%）
    pub budget_power: u8,
    /// 供水拨款（0–100%）
    pub budget_water: u8,
    /// 赤字预警是否生效（含尚未满足解除条件的预警）
    pub deficit_warning: bool,
    /// 国库余额是否小于等于零
    pub is_bankrupt: bool,
    /// 当前是否可领取紧急援助
    pub emergency_aid_available: bool,
    /// 本城是否已领取过紧急援助
    pub emergency_aid_claimed: bool,
    pub population: u32,
    /// 运转中普通工业的原始岗位数（工业税基）。
    #[serde(default)]
    pub jobs_industrial_raw: u32,
    /// 被 AI 自动化工厂替代的岗位数，最多为原始工业岗位数。
    #[serde(default)]
    pub displaced_jobs: u32,
    /// 运转中的算力中心与 AI 自动化工厂提供的岗位数。
    #[serde(default)]
    pub jobs_ai: u32,
    /// 全城有效岗位数，用于就业和住宅需求。
    #[serde(default)]
    pub effective_jobs: u32,
    /// 失业率万分比（0..=10000，sim-rules §6.2；劳动力为 0 时为 0；v0.0.1.0 新增，由当前人口与岗位实时导出）
    pub unemployment_bp: u32,
    /// 综合满意度（0..=100；人口为 0 时为 None，前端显示“暂无居民”）
    pub happiness_avg: Option<u8>,
    pub demand_r: i8,
    pub demand_c: i8,
    pub demand_i: i8,
    pub power_supply: u32,
    pub power_demand: u32,
    /// 已发布电网中存在未获供电的耗电建筑，包括全城产能充足时的孤岛。
    pub power_outage: bool,
    pub water_supply: u32,
    pub water_demand: u32,
    /// 已发布供水网中存在未获供水的需水建筑，包括全城供水充足时的孤岛。
    pub water_outage: bool,
    /// 按活动告警类别计数。停电和缺水各计一次，与受影响的分量或建筑数量无关。
    pub alerts_count: u16,
    /// 当前生效的条件预警，按展示顺序排列，每类至多一条。
    #[serde(default)]
    pub alerts: Vec<ConditionAlert>,
    pub milestone_mask: u8,
    pub pending_proposals: u8,
    pub ai_mode: AiMode,
}

impl HudSnapshot {
    /// 校验跨 IPC 的 64 位整数字段都在 JS 安全整数范围内
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.tick)?;
        check_safe_i64(self.treasury_cents)?;
        check_safe_i64(self.last_month_net_cents)?;
        for record in &self.monthly_records {
            check_safe_i64(record.residential_tax_cents)?;
            check_safe_i64(record.commercial_tax_cents)?;
            check_safe_i64(record.industrial_tax_cents)?;
            check_safe_i64(record.ai_tax_cents)?;
            check_safe_i64(record.road_upkeep_cents)?;
            if let Some(cents) = record.one_time_cents {
                check_safe_i64(cents)?;
            }
            check_safe_i64(record.net_cents)?;
        }
        Ok(())
    }
}

/// 100 ms 合批推送的状态帧（tech-architecture §5.2，经 sim_state Channel 下发）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StateFrame {
    pub city_epoch: u32,
    #[ts(type = "number")]
    pub state_seq: u64,
    /// 壳层附加的未决提案 ID。0 表示已清空，省略时不通知议会变更。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    #[ts(type = "number")]
    pub council_pending_id: Option<u64>,
    pub hud: HudSnapshot,
    pub dirty_tiles: Vec<TileSnapshot>,
    pub overlay_rev: u32,
}

impl StateFrame {
    /// 校验状态帧中的 64 位整数边界
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.state_seq)?;
        if let Some(id) = self.council_pending_id {
            check_safe_u64(id)?;
        }
        self.hud.validate_safe_integers()?;
        for tile in &self.dirty_tiles {
            if let Some(id) = tile.building_id {
                check_safe_u64(id)?;
            }
        }
        Ok(())
    }
}

/// 全量快照（tech-architecture §5.2，由 sim_get_full_snapshot 返回）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FullSnapshot {
    pub city_id: String,
    pub city_name: String,
    pub map_id: String,
    pub city_epoch: u32,
    #[ts(type = "number")]
    pub state_seq: u64,
    pub overlay_rev: u32,
    /// 四段展示版本号（来自构建期注入的 VERSION，如 0.0.0.1）
    pub display_version: String,
    pub map_width: u16,
    pub map_height: u16,
    pub hud: HudSnapshot,
    /// 全部 4096 格地块快照（按行主序排列）
    pub tiles: Vec<TileSnapshot>,
}

/// 可供新建城市选择的地图预设。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MapPresetInfo {
    pub id: String,
    pub name: String,
}

/// 按城市名和地图预设新建城市。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NewCityRequest {
    pub city_name: String,
    pub map_id: String,
}

/// 新建城市成功后的完整状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NewCityResponse {
    pub snapshot: FullSnapshot,
}

impl FullSnapshot {
    /// 校验全量快照中的 64 位整数边界
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.state_seq)?;
        self.hud.validate_safe_integers()?;
        for tile in &self.tiles {
            if let Some(id) = tile.building_id {
                check_safe_u64(id)?;
            }
        }
        Ok(())
    }
}

/// 单槽位手动存档的探测状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SaveSlotStatus {
    Empty,
    Ready,
    Incompatible,
    Corrupted,
    Error,
}

/// 单槽位手动存档的元数据探测结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveSlotInfo {
    pub slot: String,
    pub status: SaveSlotStatus,
    pub exists: bool,
    pub city_id: Option<String>,
    #[ts(type = "number | null")]
    pub revision: Option<u64>,
    #[ts(type = "number | null")]
    pub tick: Option<u64>,
    #[ts(type = "number | null")]
    pub saved_at_unix_ms: Option<u64>,
    pub schema_version: Option<u32>,
    pub engine_rules_version: Option<u32>,
    pub game_data_hash: Option<String>,
    pub error_code: Option<IpcErrorCode>,
    pub message: Option<String>,
}

impl SaveSlotInfo {
    /// 校验探测结果中通过 IPC 下发的 64 位整数。
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        if let Some(revision) = self.revision {
            check_safe_u64(revision)?;
        }
        if let Some(tick) = self.tick {
            check_safe_u64(tick)?;
        }
        if let Some(saved_at_unix_ms) = self.saved_at_unix_ms {
            check_safe_u64(saved_at_unix_ms)?;
        }
        Ok(())
    }
}

/// 读档失败时可供玩家选择的最近有效自动存档。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FallbackCandidate {
    pub slot: String,
    #[ts(type = "number")]
    pub saved_at_unix_ms: u64,
    #[ts(type = "number")]
    pub tick: u64,
    #[ts(type = "number | null")]
    pub month: Option<u8>,
}

impl FallbackCandidate {
    /// 校验回退候选中通过 IPC 下发的 64 位整数。
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.saved_at_unix_ms)?;
        check_safe_u64(self.tick)?;
        Ok(())
    }
}

/// 多槽位存档目录及当前未保存状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveSlotList {
    pub manual_slots: Vec<SaveSlotInfo>,
    pub autosaves: Vec<SaveSlotInfo>,
    pub has_unsaved_progress: bool,
    pub fallback: Option<FallbackCandidate>,
}

impl SaveSlotList {
    /// 校验列表中通过 IPC 下发的 64 位整数。
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        for slot in self.manual_slots.iter().chain(self.autosaves.iter()) {
            slot.validate_safe_integers()?;
        }
        if let Some(fallback) = &self.fallback {
            fallback.validate_safe_integers()?;
        }
        Ok(())
    }
}

/// 指定槽位读档失败时返回的结构化错误。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SlotLoadError {
    pub code: IpcErrorCode,
    pub message: String,
    pub fallback: Option<FallbackCandidate>,
}

impl SlotLoadError {
    /// 校验错误体中通过 IPC 下发的回退候选。
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        if let Some(fallback) = &self.fallback {
            fallback.validate_safe_integers()?;
        }
        Ok(())
    }
}

/// 删除槽位的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeleteSlotResponse {
    pub slot: String,
    pub deleted: bool,
}

/// 存档成功回执。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveGameResponse {
    pub slot: String,
    pub city_id: String,
    #[ts(type = "number")]
    pub revision: u64,
    #[ts(type = "number")]
    pub tick: u64,
    #[ts(type = "number")]
    pub saved_at_unix_ms: u64,
    pub city_epoch: u32,
    #[ts(type = "number")]
    pub state_seq: u64,
    pub hud: HudSnapshot,
}

impl SaveGameResponse {
    /// 校验存档回执中通过 IPC 下发的 64 位整数。
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.revision)?;
        check_safe_u64(self.tick)?;
        check_safe_u64(self.saved_at_unix_ms)?;
        check_safe_u64(self.state_seq)?;
        self.hud.validate_safe_integers()
    }
}

/// 读档成功结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LoadGameResponse {
    pub slot: String,
    pub city_id: String,
    #[ts(type = "number")]
    pub revision: u64,
    #[ts(type = "number")]
    pub tick: u64,
    #[ts(type = "number")]
    pub saved_at_unix_ms: u64,
    pub snapshot: FullSnapshot,
}

impl LoadGameResponse {
    /// 校验读档结果中通过 IPC 下发的 64 位整数。
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.revision)?;
        check_safe_u64(self.tick)?;
        check_safe_u64(self.saved_at_unix_ms)?;
        self.snapshot.validate_safe_integers()
    }
}

/// 完整回放指令集（tech-architecture §5.3）。导出给玩家的 SimCommand 排除内部指令。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
#[serde(remote = "Self")]
#[ts(rename = "ReplayCommand")]
pub enum SimCommand {
    /// L 型铺路（0.0.0.1 单格铺路传 start == end）
    PlaceRoadPath {
        start: TileCoord,
        end: TileCoord,
        bend: BendDirection,
    },
    /// L 型高压线（0.0.2.0 起生效）
    PlacePowerLinePath {
        start: TileCoord,
        end: TileCoord,
        bend: BendDirection,
    },
    /// 矩形涂刷区划（0.0.0.3 起住宅生效；v0.0.1.0 起商业、工业同步生效，命令形状不变）
    PlaceZoneRect {
        zone: ZoneKind,
        start: TileCoord,
        end: TileCoord,
    },
    /// 框选拆除（0.0.0.2 起生效）
    BulldozeRect { start: TileCoord, end: TileCoord },
    /// 放置单体建筑（燃煤电站、水塔、街心公园、MS2 算力中心、MS3 AI 自动化工厂）
    PlaceBuilding {
        def_id: String,
        anchor: TileCoord,
        rotation: u8,
    },
    /// 调整分类税率（0.0.4.0 起生效）
    SetTaxRates {
        r: Option<u8>,
        c: Option<u8>,
        i: Option<u8>,
    },
    /// 调整水电拨款（0.0.4.0 起生效）
    SetBudget {
        power: Option<u8>,
        water: Option<u8>,
    },
    /// 接受紧急援助（0.0.4.0 起生效）
    AcceptEmergencyAid,
    /// 只能由壳层确认后生成，回放时直接使用记录的目标值。
    ApplyAdvisorDraft {
        #[ts(type = "number")]
        draft_id: u64,
        actions: AdvisorFinanceActions,
    },
    /// 壳层按登记的选项生成，回放不再访问模板或未决登记表。
    ResolveProposal {
        #[ts(type = "number")]
        proposal_id: u64,
        result: ProposalResult,
        #[ts(type = "number")]
        arrived_tick: u64,
        template_id: String,
        template_version: u32,
        effects: Vec<ProposalEffect>,
    },
}

impl SimCommand {
    pub fn is_internal(&self) -> bool {
        matches!(
            self,
            Self::ApplyAdvisorDraft { .. } | Self::ResolveProposal { .. }
        )
    }
}

// remote = "Self" 生成完整的编解码方法，ReplayEntry 直接使用。壳层的通用
// sim_dispatch 反序列化裸指令，不能靠 TypeScript 的 Exclude 阻止伪造提案。
impl Serialize for SimCommand {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for SimCommand {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let command = Self::deserialize(deserializer)?;
        // 顾问草案沿用已有的壳层拒绝路径和错误码。
        if matches!(command, Self::ResolveProposal { .. }) {
            return Err(serde::de::Error::custom("提案只能通过提案 ID 和选项确认"));
        }
        Ok(command)
    }
}

/// 单格跳过/拒绝原因（tech-architecture §5.3）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TileRejectReason {
    OutOfBounds,
    InvalidTerrain,
    Occupied,
    Locked,
    UnknownDef,
    NothingToBulldoze,
    NotSupportedInVersion,
}

/// 批量指令中被跳过的单格记录
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RejectedTile {
    pub index: Option<u16>,
    pub coord: TileCoord,
    pub reason: TileRejectReason,
}

/// 指令级拒绝错误码（整条指令未生效时附带）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum CommandErrorCode {
    InsufficientFunds {
        #[ts(type = "number")]
        needed_cents: i64,
        #[ts(type = "number")]
        available_cents: i64,
    },
    Bankrupt,
    TooManyTiles {
        count: u32,
        max: u32,
    },
    InvalidArgument {
        message: String,
    },
    IntegerOverflow,
    UnsafeIntegerRange,
    UnsupportedInVersion {
        feature: String,
    },
    InternalError {
        message: String,
    },
}

/// sim_dispatch 执行结果（tech-architecture §5.3）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CommandResult {
    pub ok: bool,
    #[ts(type = "number")]
    pub command_id: u64,
    pub city_epoch: u32,
    #[ts(type = "number")]
    pub state_seq: u64,
    pub accepted_tiles: Vec<u16>,
    pub rejected_tiles: Vec<RejectedTile>,
    /// 本次指令净费用（单位：分；拆除返还为负数）
    #[ts(type = "number")]
    pub total_cost_cents: i64,
    pub error: Option<CommandErrorCode>,
}

impl CommandResult {
    /// 校验结果中的 64 位整数边界
    pub fn validate_safe_integers(&self) -> Result<(), IpcError> {
        check_safe_u64(self.command_id)?;
        check_safe_u64(self.state_seq)?;
        check_safe_i64(self.total_cost_cents)?;
        if let Some(CommandErrorCode::InsufficientFunds {
            needed_cents,
            available_cents,
        }) = self.error
        {
            check_safe_i64(needed_cents)?;
            check_safe_i64(available_cents)?;
        }
        Ok(())
    }
}

/// IPC 传输与壳层统一错误码
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum IpcErrorCode {
    InvalidArgument,
    UnsafeIntegerRange,
    SimThreadUnavailable,
    ChannelDisconnected,
    UnsupportedInVersion,
    SaveNotFound,
    SaveCorrupted,
    SaveIncompatible,
    SaveIoError,
    SaveRevisionOverflow,
    InternalError,
}

/// IPC 结构化错误响应
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct IpcError {
    pub code: IpcErrorCode,
    pub message: String,
}

impl std::fmt::Display for IpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for IpcError {}

/// 回放流记录条目（tech-architecture §5.3，§6.2，D-T-27）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ReplayEntry {
    #[ts(type = "number")]
    pub tick: u64,
    #[ts(type = "number")]
    pub command_seq: u64,
    #[serde(with = "SimCommand")]
    #[ts(type = "ReplayCommand")]
    pub command: SimCommand,
}
