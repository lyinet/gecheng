//! 城市核心状态与引擎（tech-architecture §6）。
//!
//! `SimState` 持有货币、地块、计数器、PRNG、提案与回放指令流。
//! `city_epoch`/`state_seq`/`overlay_rev` 是前端渲染序号，不进状态哈希（§6.3），
//! 因此放在 `SimEngine` 的独立字段上，不做进 `SimState`。

mod day;
mod proposal;
mod publication;
pub(crate) use publication::PublishedNetwork;
pub mod satisfaction;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clock;
use crate::command;
use crate::demand::{self, CityCounts};
use crate::finance;
use crate::game_data::{BuildingDef, GameData, RuleOverrides};
use crate::hash;
use crate::land_value::LandValueField;
use crate::map;
use crate::pollution::{self, PollutionField};
use crate::preset_maps;
use crate::rng::{DeterministicRng, RngState};
use crate::water::{self, WaterGrid};
use sim_protocol::types::{
    encode_environment_value, ActivePolicy, AdvisorBudgetPatch, AdvisorFinanceActions,
    AdvisorTaxPatch, AiMode, BuildingInspection, CommandErrorCode, CommandResult, FullSnapshot,
    HudSnapshot, MonthRecord, PolicyGroup, ProposalHistoryEntry, ReplayEntry, SimCommand, SimSpeed,
    StateFrame, TileInspection, TileOccupancy, TileSnapshot, ZoneKind, TILE_FLAG_ABANDONED,
    TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_WATER, TILE_FLAG_STALLED, WATER_OVERLAY_NONE,
};

/// 开局初始国库余额：¥50,000（5,000,000 分，sim-rules §1）
pub const INITIAL_TREASURY_CENTS: i64 = 5_000_000;
/// §12（人口阈值，奖励分）。数组下标对应存档 milestone_mask 的位序，bit0 至 bit3 依次为 MS1 至 MS4。
const POPULATION_MILESTONES: [(i32, i64); 4] = [
    (100, 100_000),
    (300, 300_000),
    (800, 500_000),
    (1_500, 1_000_000),
];
/// 国库严格低于 ¥2,000 时立即预警（sim-rules §7.5）。
const DEFICIT_WARNING_CENTS: i64 = 200_000;
/// 紧急援助按连续三次月结判定，每城一次（§7.5、0.0.4.0 验收 5）。
const EMERGENCY_AID_THRESHOLD_CENTS: i64 = -1_000_000;
const EMERGENCY_AID_MONTHS: u8 = 3;
const EMERGENCY_AID_CENTS: i64 = 2_000_000;
/// 默认基础税率 9%（sim-rules §7）
pub const DEFAULT_TAX_RATE: u8 = 9;
/// 调税指令与顾问补丁共用的税率上限（§1.1）。
pub(crate) const MAX_TAX_RATE: u8 = 20;
/// 默认水电拨款 100%（P0 只有电力、供水两项，D-G-07）
pub const DEFAULT_BUDGET_PERCENT: u8 = 100;

pub const DEFAULT_CITY_NAME: &str = "格城";
pub const MAX_CITY_NAME_CHARS: usize = 16;

pub(crate) fn default_city_name() -> String {
    DEFAULT_CITY_NAME.into()
}

pub(crate) fn is_default_city_name(name: &str) -> bool {
    name == DEFAULT_CITY_NAME
}

pub(crate) fn default_map_id() -> String {
    preset_maps::PLAIN.into()
}

pub(crate) fn is_default_map_id(id: &str) -> bool {
    id == preset_maps::PLAIN
}

/// 去掉首尾空白后，空名回退到「格城」。按 Unicode 标量计数，超长直接拒绝，不截断。
pub(crate) fn normalize_city_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(DEFAULT_CITY_NAME);
    }
    if name.chars().count() > MAX_CITY_NAME_CHARS {
        return Err(format!("城市名不能超过 {MAX_CITY_NAME_CHARS} 个字符"));
    }
    // 城市名会原样写入存档，提前拒绝无法保存的名字。
    crate::save::check_text(name).map_err(|_| "城市名包含存档禁止的内容")?;
    Ok(name)
}

/// 实体建筑的落成顺序（sim-rules §1.3）。拆除只清理实体记录，序号不回收。
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingOrder {
    pub last_seq: u64,
    pub by_id: BTreeMap<u64, u64>,
}

impl BuildingOrder {
    pub(crate) fn record(&mut self, building_id: u64) {
        self.last_seq = self.last_seq.saturating_add(1);
        self.by_id.insert(building_id, self.last_seq);
    }
}

/// 城市模拟核心状态。手动存档的持久化字段见 save/envelope.rs。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimState {
    pub city_id: String,
    #[serde(
        default = "default_city_name",
        skip_serializing_if = "is_default_city_name"
    )]
    pub city_name: String,
    #[serde(default = "default_map_id", skip_serializing_if = "is_default_map_id")]
    pub map_id: String,
    pub tick: u64,
    pub year: u32,
    pub month: u8,
    pub day: u8,
    pub speed: SimSpeed,
    pub rng: RngState,
    pub treasury_cents: i64,
    pub last_month_net_cents: i64,
    /// 仅记录国库回升后仍须保留、且不能从最近两期月报推导的预警（§15）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deficit_warning_held: bool,
    /// 连续月结国库达标且未盈利的月数，封顶 3。月中退款不改变上次月结的资格。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub emergency_aid_months: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub emergency_aid_claimed: bool,
    /// 住宅税累加器分子（v0.0.0.4；每 Tick 累加，月结除 3,000,000，余数留存）
    pub acc_tax_r: i64,
    /// 商业税累加器分子（v0.0.1.0 新增，D-T-49；每 Tick 按运转商业岗位累加，月结除 3,000,000，余数留存；逻辑由后端实现）
    pub acc_tax_c: i64,
    /// 工业税累加器分子（v0.0.1.0 新增，D-T-49；每 Tick 按运转工业原始岗位累加，月结除 3,000,000，余数留存；逻辑由后端实现）
    pub acc_tax_i: i64,
    /// AI 附加税累加器分子，和三类区划税共用月结分母。
    #[serde(default)]
    pub acc_tax_ai: i64,
    /// 维护费累加器（v0.0.0.4；每 Tick 累加，月结除 30,000，余数留存）
    pub acc_upkeep: i64,
    /// 最近 12 个月月度收支记录（时间升序；v0.0.0.4，月结逻辑由后端实现）
    pub monthly_records: Vec<MonthRecord>,
    pub tax_r: u8,
    pub tax_c: u8,
    pub tax_i: u8,
    pub budget_power: u8,
    pub budget_water: u8,
    /// 已分配的最大 `command_seq`（指令流水镜像，供哈希与回放校验）
    pub command_seq: u64,
    /// 旧规则的建造计数（道路、高压线按格，单体建筑按座），保持原哈希口径。
    pub built_seq: u64,
    /// 区划建筑与单体建筑共用的落成序号。切片 2 之前的载荷没有此字段。
    #[serde(default)]
    pub building_order: BuildingOrder,
    /// 下一个实体 ID
    pub next_entity_id: u64,
    /// 已分配的最大提案 ID，壳层从下一号继续。回放依靠已消费的 ID 恢复上界。
    pub proposal_seq: u64,
    pub last_proposal_tick: u64,
    /// 过期条目等到 K2 清理，读取时按 Tick 过滤。旧档没有提案明细。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_policies: Vec<ActivePolicy>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_proposal_history: Vec<ProposalHistoryEntry>,
    /// 本月已即时入账的提案收支，K2 只记账。
    #[serde(default, skip_serializing_if = "is_zero_cents")]
    pub month_one_time_cents: i64,
    pub milestone_mask: u8,
    pub pending_proposals: u8,
    pub ai_mode: AiMode,
    pub tiles: Vec<TileSnapshot>,
    /// 三类区划成长计时器（按地块下标，全部入档并纳入状态哈希，sim-rules §5.2）
    pub zone_timers: BTreeMap<u16, crate::growth::ZoneTimer>,
    /// 当前人口（住宅入住合计，顶栏 `HudSnapshot.population`）
    pub population: i32,
    /// 每栋住宅的常住人口。断供时保留，只有运转人口参与需求、就业与计税。
    #[serde(default)]
    pub resident_by_building: BTreeMap<u64, u32>,
    /// 电网脏标记在下一个 Tick 开头消费，因此必须随存档保存。
    #[serde(default)]
    pub power_topology_dirty: bool,
    #[serde(default)]
    pub power_capacity_dirty: bool,
    /// 供水调度在默认值时省略。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub water_topology_dirty: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub water_capacity_dirty: bool,
    /// §5.2 以 building_id 为键，只保存已落成区划建筑的非零连续天数。
    pub good_days_by_building: BTreeMap<u64, u16>,
    pub bad_days_by_building: BTreeMap<u64, u16>,
    pub recover_days_by_building: BTreeMap<u64, u16>,
    /// 地块无法还原上次 K1 时才保存。只供查询，下次日结先重算再使用，不影响未来模拟和哈希。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pollution_sources: Option<Vec<pollution::Source>>,
    /// 回放流：按 `command_seq` 顺序记录指令所在 Tick 与全文（§5.3）
    pub replay_log: Vec<ReplayEntry>,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

pub(crate) fn is_zero_cents(value: &i64) -> bool {
    *value == 0
}

impl SimState {
    /// 月报能排除盈利月，但不含月末国库。读档只缩短不可信的计数，不从当前余额补算。
    fn restored_emergency_aid_months(&self) -> u8 {
        if self.emergency_aid_claimed || self.last_month_net_cents > 0 {
            return 0;
        }
        let months = self.emergency_aid_months.min(EMERGENCY_AID_MONTHS);
        self.monthly_records
            .iter()
            .rev()
            .take(usize::from(months))
            .take_while(|month| month.net_cents <= 0)
            .count() as u8
    }

    pub(crate) fn water_dirty(&self) -> bool {
        self.water_topology_dirty || self.water_capacity_dirty
    }

    pub fn good_days(&self, building_id: u64) -> u16 {
        self.good_days_by_building
            .get(&building_id)
            .copied()
            .unwrap_or(0)
    }

    pub fn bad_days(&self, building_id: u64) -> u16 {
        self.bad_days_by_building
            .get(&building_id)
            .copied()
            .unwrap_or(0)
    }

    pub fn recover_days(&self, building_id: u64) -> u16 {
        self.recover_days_by_building
            .get(&building_id)
            .copied()
            .unwrap_or(0)
    }

    fn resident_population(&self) -> i32 {
        self.resident_by_building
            .values()
            .try_fold(0i32, |sum, &count| {
                i32::try_from(count).map(|n| sum.saturating_add(n))
            })
            .unwrap_or(self.population.max(0))
    }
}

/// 旧档回填和运行时入住都只认已落成住宅，施工格即使带有建筑 ID 也不计入。
pub(crate) fn completed_residence(tile: &TileSnapshot, data: &GameData) -> Option<(u64, u32)> {
    let id = tile.building_id?;
    if tile.occupancy != TileOccupancy::Building
        || tile.level == 0
        || tile.flags & (TILE_FLAG_CONSTRUCTING | TILE_FLAG_ABANDONED) != 0
    {
        return None;
    }
    let def = data.find_building(tile.def_id.as_deref()?)?;
    (def.category == "residential").then_some((id, def.residents))
}

/// 把 `i128` 中间量饱和回 `i64`（本版上限下不溢出，溢出按不可达缺陷处理）。
fn saturating_i64(value: i128) -> i64 {
    if value > i128::from(i64::MAX) {
        i64::MAX
    } else if value < i128::from(i64::MIN) {
        i64::MIN
    } else {
        value as i64
    }
}

/// 由种子派生确定性城市 ID（后面版本换 UUID 字符串，不影响接口）。
pub(crate) fn default_city_id(seed: &[u8; 32]) -> String {
    let mut short = [0u8; 8];
    short.copy_from_slice(&seed[..8]);
    format!("city-{}", u64::from_le_bytes(short))
}

/// 零 IO 确定性模拟引擎实例。
#[derive(Debug, Clone)]
pub struct SimEngine {
    game_data: GameData,
    state: SimState,
    pub(crate) city_epoch: u32,
    pub(crate) state_seq: u64,
    pub(crate) overlay_rev: u32,
    pub(crate) command_seq: u64,
    power_topology: crate::power::PowerTopology,
    power_grid_cache: crate::power::PowerGrid,
    /// E3 开启时为 None，否则保留最近一次 K3 的分配结果。缓存不入档。
    water_grid_cache: Option<WaterGrid>,
    // 两次 K3 之间可能建拆或更改拨款。仅脏存档需要额外写入上次发布的输入。
    pub(crate) published_network: PublishedNetwork,
    pollution_cache: PollutionField,
    land_value_cache: LandValueField,
}

impl SimEngine {
    /// 以固定 32 字节种子和城市 ID 初始化 64×64 平原新城。
    pub fn new_with_seed(seed: [u8; 32], city_id: impl Into<String>) -> Result<Self, String> {
        Self::new_with_rules(seed, city_id, RuleOverrides::default())
    }

    /// 在指定预设上新建城市。空白名称使用默认名，超长、含存档禁止内容或未知地图返回错误。
    pub fn new_with_preset(
        seed: [u8; 32],
        city_id: impl Into<String>,
        city_name: impl AsRef<str>,
        map_id: impl AsRef<str>,
    ) -> Result<Self, String> {
        Self::new_city(
            seed,
            city_id,
            city_name.as_ref(),
            map_id.as_ref(),
            RuleOverrides::default(),
        )
    }

    pub fn new_with_rules(
        seed: [u8; 32],
        city_id: impl Into<String>,
        rules: RuleOverrides,
    ) -> Result<Self, String> {
        Self::new_city(seed, city_id, DEFAULT_CITY_NAME, preset_maps::PLAIN, rules)
    }

    fn new_city(
        seed: [u8; 32],
        city_id: impl Into<String>,
        city_name: &str,
        map_id: &str,
        rules: RuleOverrides,
    ) -> Result<Self, String> {
        let city_name = normalize_city_name(city_name)?;
        let tiles = preset_maps::generate(map_id)?;
        let game_data = GameData::load_with_rules(rules)?;
        let rng = DeterministicRng::from_seed(seed);

        let state = SimState {
            city_id: city_id.into(),
            city_name: city_name.into(),
            map_id: map_id.into(),
            tick: 0,
            year: 1,
            month: 1,
            day: 1,
            speed: SimSpeed::Paused,
            rng: rng.snapshot(),
            treasury_cents: INITIAL_TREASURY_CENTS,
            last_month_net_cents: 0,
            deficit_warning_held: false,
            emergency_aid_months: 0,
            emergency_aid_claimed: false,
            acc_tax_r: 0,
            acc_tax_c: 0,
            acc_tax_i: 0,
            acc_tax_ai: 0,
            acc_upkeep: 0,
            monthly_records: Vec::new(),
            tax_r: DEFAULT_TAX_RATE,
            tax_c: DEFAULT_TAX_RATE,
            tax_i: DEFAULT_TAX_RATE,
            budget_power: DEFAULT_BUDGET_PERCENT,
            budget_water: DEFAULT_BUDGET_PERCENT,
            command_seq: 0,
            built_seq: 0,
            building_order: BuildingOrder::default(),
            next_entity_id: 1,
            proposal_seq: 0,
            last_proposal_tick: 0,
            active_policies: Vec::new(),
            ai_proposal_history: Vec::new(),
            month_one_time_cents: 0,
            milestone_mask: 0,
            pending_proposals: 0,
            ai_mode: AiMode::LocalRule,
            tiles,
            zone_timers: BTreeMap::new(),
            population: 0,
            resident_by_building: BTreeMap::new(),
            power_topology_dirty: false,
            power_capacity_dirty: false,
            water_topology_dirty: false,
            water_capacity_dirty: false,
            good_days_by_building: BTreeMap::new(),
            bad_days_by_building: BTreeMap::new(),
            recover_days_by_building: BTreeMap::new(),
            pollution_sources: None,
            replay_log: Vec::new(),
        };

        let water_grid_cache =
            (!game_data.e3_enabled()).then(|| water::evaluate(&state, &game_data));
        let pollution_cache = PollutionField::default();
        Ok(Self {
            published_network: PublishedNetwork::capture(&state),
            land_value_cache: LandValueField::new(&state.tiles, &pollution_cache),
            pollution_cache,
            game_data,
            state,
            city_epoch: 1,
            state_seq: 0,
            overlay_rev: 0,
            command_seq: 0,
            power_topology: crate::power::PowerTopology::default(),
            power_grid_cache: crate::power::PowerGrid::default(),
            water_grid_cache,
        })
    }

    /// 用种子初始化一个新城（`city_id` 由种子派生）。
    pub fn new_from_seed(seed: [u8; 32]) -> Result<Self, String> {
        Self::new_with_seed(seed, default_city_id(&seed))
    }

    /// 从状态独立恢复引擎。壳层读档后通过 replace_city 延续当前会话的纪元。
    pub fn from_state(state: SimState) -> Result<Self, String> {
        Self::from_state_with_rules(state, RuleOverrides::default())
    }

    /// 规则属于游戏数据，恢复时应传入与存档时相同的覆盖值。
    pub fn from_state_with_rules(state: SimState, rules: RuleOverrides) -> Result<Self, String> {
        let game_data = GameData::load_with_rules(rules)?;
        Self::from_state_with_data(state, game_data)
    }

    pub(crate) fn from_state_with_data(
        mut state: SimState,
        game_data: GameData,
    ) -> Result<Self, String> {
        state.validate_basics()?;
        // 缺少逐栋记录的旧档只有在已有聚合人口时才回填，避免让未供电的新住宅提前入住。
        if state.resident_by_building.is_empty() && state.population > 0 {
            state.resident_by_building.extend(
                state
                    .tiles
                    .iter()
                    .filter_map(|tile| completed_residence(tile, &game_data)),
            );
        }
        // 荒废住宅在复苏前不能由读档或 K3 重新填满。
        for tile in &state.tiles {
            if tile.flags & TILE_FLAG_ABANDONED != 0 {
                if let Some(count) = tile
                    .building_id
                    .and_then(|id| state.resident_by_building.get_mut(&id))
                {
                    *count = 0;
                }
            }
        }
        state.population = state.resident_population();
        state.emergency_aid_months = state.restored_emergency_aid_months();
        let command_seq = state.command_seq;
        let power_topology = crate::power::build_topology(&state, &game_data);
        let power_grid_cache =
            crate::power::evaluate_with_topology(&state, &game_data, &power_topology);
        // 脏电网的断电位要等下一 Tick 才更新。读档时保留原脏标记，避免改变状态哈希。
        if !state.power_topology_dirty
            && !state.power_capacity_dirty
            && state
                .tiles
                .iter()
                .any(|tile| tile.flags != power_grid_cache.tile_flags(tile))
        {
            state.power_capacity_dirty = true;
        }
        let water_grid_cache =
            (!game_data.e3_enabled()).then(|| water::evaluate(&state, &game_data));
        // 两网脏标记不影响连续天数。只剔除已经拆除、非区划或状态不匹配的记录。
        let zone = |id: &u64| {
            let anchor = power_grid_cache.buildings.get(id)?.anchor_index;
            let tile = &state.tiles[usize::from(anchor)];
            tile.zone.map(|_| tile)
        };
        state.good_days_by_building.retain(|id, days| {
            *days > 0 && zone(id).is_some_and(|t| t.level < 3 && t.flags & TILE_FLAG_ABANDONED == 0)
        });
        state.bad_days_by_building.retain(|id, days| {
            *days > 0 && zone(id).is_some_and(|t| t.flags & TILE_FLAG_ABANDONED == 0)
        });
        state.recover_days_by_building.retain(|id, days| {
            *days > 0 && zone(id).is_some_and(|t| t.flags & TILE_FLAG_ABANDONED != 0)
        });
        if let Some(grid) = &water_grid_cache {
            if !state.water_dirty()
                && state
                    .tiles
                    .iter()
                    .any(|tile| tile.flags != grid.tile_flags(tile))
            {
                state.water_capacity_dirty = true;
            }
        }
        let pollution_cache = PollutionField::restore(&state, &game_data)?;
        let mut engine = Self {
            published_network: PublishedNetwork::capture(&state),
            land_value_cache: LandValueField::new(&state.tiles, &pollution_cache),
            pollution_cache,
            game_data,
            state,
            city_epoch: 2,
            state_seq: 0,
            overlay_rev: 0,
            command_seq,
            power_topology,
            power_grid_cache,
            water_grid_cache,
        };
        // 读档时也按 §15 核对保留位，清除已满足解除条件或可由当前状态推导的冗余标记。
        engine.update_deficit_warning(engine.state.deficit_warning_held);
        Ok(engine)
    }

    pub fn game_data(&self) -> &GameData {
        &self.game_data
    }

    pub fn state(&self) -> &SimState {
        &self.state
    }

    /// §7.5 连续两月亏损时返回最后一笔月报。低余额和预警保留位不参与此判定。
    pub(crate) fn consecutive_deficit_month(&self) -> Option<&MonthRecord> {
        match self.state.monthly_records.as_slice() {
            [.., prev, last] if prev.net_cents < 0 && last.net_cents < 0 => Some(last),
            _ => None,
        }
    }

    fn deficit_triggered(&self) -> bool {
        self.state.treasury_cents < DEFICIT_WARNING_CENTS
            || self.consecutive_deficit_month().is_some()
    }

    /// 拆除退款可能让国库回到门槛以上，但上月仍亏损。只有两项触发条件
    /// 都消失、却还未满足 §15 解除条件时，才需要记住之前的预警。
    fn update_deficit_warning(&mut self, was_active: bool) {
        self.state.deficit_warning_held =
            was_active && self.state.last_month_net_cents < 0 && !self.deficit_triggered();
    }

    /// 财政赤字预警（§7.5、§15）。首次月结前上月净额按初值 0 处理。
    pub fn deficit_warning(&self) -> bool {
        self.deficit_triggered() || self.state.deficit_warning_held
    }

    /// 破产仅限制付费建造（§7.5）。
    pub fn is_bankrupt(&self) -> bool {
        self.state.treasury_cents <= 0
    }

    /// 最近三次月结均满足 §7.5 且本城尚未领取。
    pub fn emergency_aid_available(&self) -> bool {
        !self.state.emergency_aid_claimed && self.state.emergency_aid_months == EMERGENCY_AID_MONTHS
    }

    pub(crate) fn state_mut(&mut self) -> &mut SimState {
        &mut self.state
    }

    pub fn city_epoch(&self) -> u32 {
        self.city_epoch
    }

    /// 新建或读档成功后切换城市。运行时纪元由当前会话递增，不从存档恢复（D-T-03）。
    pub fn replace_city(&mut self, mut next: Self) {
        next.city_epoch = self.city_epoch.wrapping_add(1);
        next.state_seq = 0;
        next.overlay_rev = 0;
        *self = next;
    }

    pub fn state_seq(&self) -> u64 {
        self.state_seq
    }

    pub fn overlay_rev(&self) -> u32 {
        self.overlay_rev
    }

    /// 与 HUD 和检查器同一轮 K3 的供需，暂停编辑不提前重算。
    pub(crate) fn published_power_grid(&self) -> &crate::power::PowerGrid {
        &self.power_grid_cache
    }

    /// 越界返回 None。有效格没有已发布的水电分量时，对应的检查字段为 None。
    pub fn inspect_tile(&self, index: u16) -> Option<TileInspection> {
        let tile = self.state.tiles.get(usize::from(index))?;
        Some(TileInspection {
            city_epoch: self.city_epoch,
            state_seq: self.state_seq,
            index,
            power: self.power_grid_cache.inspect(tile, &self.power_topology),
            water: self
                .water_grid_cache
                .as_ref()
                .and_then(|grid| grid.inspect(tile)),
        })
    }

    fn building_anchor(&self, id: u64) -> Option<&TileSnapshot> {
        self.state
            .tiles
            .iter()
            .find(|tile| tile.is_anchor && tile.building_id == Some(id))
    }

    /// 检查器岗位与 AI 附加税共用已发布的 K3 供给和运转判定。
    pub(crate) fn building_operation(
        &self,
        anchor: &TileSnapshot,
        id: u64,
        def: &BuildingDef,
    ) -> (Option<bool>, Option<bool>, bool) {
        let powered = self.power_grid_cache.buildings.get(&id).map(|b| b.powered);
        // 脱离道路的需水建筑没有水网分量，但仍有明确的断供结果。
        let watered = match &self.water_grid_cache {
            _ if def.water_delta == 0 => None,
            None => Some(true), // E3
            Some(grid) => grid.buildings.get(&id).map(|b| b.watered),
        };
        let operating = anchor.flags & (TILE_FLAG_ABANDONED | TILE_FLAG_STALLED) == 0
            && powered == Some(true)
            && watered == Some(true);
        (powered, watered, operating)
    }

    /// 按当前占格查实体，暂停建拆后也立即生效。供给取已发布的 K3，环境取上次 K1。
    pub fn inspect_building(&self, index: u16) -> Option<BuildingInspection> {
        let tile = self.state.tiles.get(usize::from(index))?;
        let id = tile.building_id?;
        let anchor = if tile.is_anchor {
            tile
        } else {
            self.building_anchor(id)?
        };
        let def = crate::network::tile_definition(anchor, &self.game_data)?;
        let abandoned = anchor.flags & TILE_FLAG_ABANDONED != 0;
        let (powered, watered, operating) = self.building_operation(anchor, id, def);
        let satisfaction = anchor.zone.and_then(|zone| {
            let employment = if zone == ZoneKind::Residential {
                self.residential_employment_score()
            } else {
                0
            };
            self.score_at(anchor, zone, employment)
        });
        Some(BuildingInspection {
            city_epoch: self.city_epoch,
            state_seq: self.state_seq,
            index,
            building_id: id,
            anchor_index: anchor.index,
            def_id: def.def_id.clone(),
            level: anchor.level,
            abandoned,
            residents: self
                .state
                .resident_by_building
                .get(&id)
                .copied()
                .unwrap_or(0),
            resident_capacity: def.residents,
            jobs: if operating { def.jobs } else { 0 },
            job_capacity: def.jobs,
            powered,
            watered,
            land_value: self.building_land_value(id)?,
            pollution: self.building_pollution(id)?,
            good_days: self.state.good_days(id),
            bad_days: self.state.bad_days(id),
            recover_days: self.state.recover_days(id),
            satisfaction,
        })
    }

    /// 按需读取上次 Tick 发布的电力图层。壳层在同一次读取中附加帧头。
    pub fn power_overlay(&self) -> [u8; map::COUNT] {
        self.power_grid_cache.overlay()
    }

    /// 与 HUD、检查器和地块标志共用最近发布的水网。E3 开启时无供水图层数据。
    pub fn water_overlay(&self) -> [u8; map::COUNT] {
        self.water_grid_cache
            .as_ref()
            .map_or([WATER_OVERLAY_NONE; map::COUNT], WaterGrid::overlay)
    }

    /// 环境图层按格编码，不对多格建筑取均值，也不因查询重算日结。
    pub fn pollution_overlay(&self) -> [u8; map::COUNT] {
        std::array::from_fn(|i| encode_environment_value(self.pollution_cache.values[i]))
    }

    pub fn land_value_overlay(&self) -> [u8; map::COUNT] {
        std::array::from_fn(|i| encode_environment_value(self.land_value_cache.values[i]))
    }

    /// 上次 K1 成长前的逐格污染值。新城首次日结前为 0，日内建拆和水电变化等下次 K1。
    pub fn pollution_at(&self, index: u16) -> Option<u8> {
        self.pollution_cache.values.get(usize::from(index)).copied()
    }

    /// 按当前建筑的占格读取上次 K1 污染，2×2 建筑取四格均值向下取整（§8.3）。
    pub fn building_pollution(&self, building_id: u64) -> Option<u8> {
        self.building_average(building_id, |index| self.pollution_at(index))
    }

    /// 上次 K1 成长前的逐格地价。首次日结前只有基价 40 和水体加成，日内建拆等下次 K1。
    pub fn land_value_at(&self, index: u16) -> Option<u8> {
        self.land_value_cache
            .values
            .get(usize::from(index))
            .copied()
    }

    /// 按当前建筑的占格读取上次 K1 地价，2×2 建筑取四格均值向下取整（§8.3）。
    pub fn building_land_value(&self, building_id: u64) -> Option<u8> {
        self.building_average(building_id, |index| self.land_value_at(index))
    }

    fn building_average(&self, building_id: u64, sample: impl Fn(u16) -> Option<u8>) -> Option<u8> {
        // K1 逐栋查询时复用 K3 的锚点索引，避免每座单格建筑都重扫全图。
        // 刚建拆的建筑可能还未入网，仍按当前占格查询。
        if let Some(building) = self.power_grid_cache.buildings.get(&building_id) {
            let anchor = &self.state.tiles[usize::from(building.anchor_index)];
            if anchor.building_id == Some(building_id)
                && crate::network::tile_definition(anchor, &self.game_data)
                    .is_some_and(|def| def.footprint == [1, 1])
            {
                return sample(anchor.index);
            }
        }
        let mut total = 0u32;
        let mut count = 0u32;
        for tile in &self.state.tiles {
            if tile.building_id == Some(building_id) {
                total += u32::from(sample(tile.index)?);
                count += 1;
            }
        }
        total.checked_div_euclid(count).map(|value| value as u8)
    }

    /// 当前会话记录的指令。P0 读档后从空日志和存档的下一指令序号开始。
    pub fn export_replay(&self) -> &[ReplayEntry] {
        &self.state.replay_log
    }

    /// 用同一批回放条目重演（跨轮次确定性校验，D-T-27）。
    pub fn replay_from_seed(
        seed: [u8; 32],
        city_id: impl Into<String>,
        entries: &[ReplayEntry],
    ) -> Result<Self, String> {
        Self::replay_with_rules(seed, city_id, entries, RuleOverrides::default())
    }

    pub fn replay_with_rules(
        seed: [u8; 32],
        city_id: impl Into<String>,
        entries: &[ReplayEntry],
        rules: RuleOverrides,
    ) -> Result<Self, String> {
        let mut engine = Self::new_with_rules(seed, city_id, rules)?;
        for entry in entries {
            if entry.tick > engine.state.tick {
                let delta = entry.tick.saturating_sub(engine.state.tick);
                engine.step_ticks(delta);
            }
            let (result, _) = engine.apply_command(entry.command.clone());
            // 玩家被拒也写回放，内部指令则只可能来自成功提交。
            if !result.ok && entry.command.is_internal() {
                return Err(format!(
                    "回放中的内部指令 {} 被拒绝，原因为 {:?}",
                    entry.command_seq, result.error
                ));
            }
        }
        Ok(engine)
    }

    /// 无界面推进 N 个 Tick（测试钩子 / 跑批 / 壳层节拍循环）。
    ///
    /// 逐 Tick 按 `docs/ipc-v0.0.0.4.md` §2.1 执行序号推进：状态 `tick == t` 时执行 t 号 Tick，
    /// 顺序固定为 ① 指令（由外部在 `tick == t` 时调用 `apply_command`，不属于本函数）
    /// → K3 水电重算与入住 → ② 计税累加（运转人口、岗位和设施维护）→ ③ 日结 K1（`t % 10 == 9`）
    /// → ④ 月结 K2（`t % 300 == 299`，在日结之后）→ ⑤ `tick += 1`，日期取 `tick_to_date`。
    /// 返回全部 Tick 累计的脏地块（水电、日结），按行主序去重。
    pub fn step_ticks(&mut self, ticks: u64) -> Vec<TileSnapshot> {
        self.step_batch(ticks, false)
    }

    /// 节拍器每批只发布一帧。即使只有 HUD 时间前进，也需要新的序号。
    pub fn step_ticks_frame(&mut self, ticks: u64) -> Option<StateFrame> {
        if ticks == 0 {
            return None;
        }
        let dirty = self.step_batch(ticks, true);
        Some(self.build_state_frame(dirty))
    }

    fn step_batch(&mut self, ticks: u64, publish_frame: bool) -> Vec<TileSnapshot> {
        let mut dirty: Vec<TileSnapshot> = Vec::new();
        let mut changed = false;
        for _ in 0..ticks {
            changed |= self.step_one_tick(&mut dirty);
        }
        // 内核离线推进仍只对水电、入住或脏格变化计序。合批期间不可跳号。
        if publish_frame || changed || !dirty.is_empty() {
            self.state_seq = self.state_seq.saturating_add(1);
        }
        // 批内只在 K1 使用新场，批末再核对 K3 供给变化和成长落成是否需要入档。
        if !dirty.is_empty() {
            self.pollution_cache
                .sync_snapshot(&mut self.state, &self.game_data);
        }
        let mut indices = std::collections::BTreeSet::new();
        for tile in dirty {
            indices.insert(tile.index);
        }
        indices
            .into_iter()
            .map(|index| self.state.tiles[usize::from(index)].clone())
            .collect()
    }

    /// 推进 1 个 Tick（②–⑤），Tick 执行顺序写死见 `docs/ipc-v0.0.0.4.md` §2.1。
    fn step_one_tick(&mut self, dirty: &mut Vec<TileSnapshot>) -> bool {
        let t = self.state.tick;

        // K3：先消费两个网络的脏标记，入住、计税和日结共用本次分配结果。
        let refresh = self.state.network_dirty();
        let power_changed = self.refresh_power_if_dirty(dirty);
        let water_changed = self.refresh_water_if_dirty(dirty);
        if refresh {
            self.published_network = PublishedNetwork::capture(&self.state);
        }
        let occupancy_changed = self.sync_resident_occupancy();

        // ② 计税累加：用本 Tick 开始时（指令后、日结前）的运转人口、岗位与设施。
        self.accrue_taxes();

        // ③ 日结 K1：tick % 10 == 9 的 Tick 末尾。
        let day_boundary = clock::is_day_boundary(t);
        if day_boundary {
            self.run_day_step(dirty);
        }
        // 日结和有效水电变化在同一 Tick 最多使图层失效一次（tech-architecture §5.2）。
        if day_boundary || power_changed || water_changed {
            self.overlay_rev = self.overlay_rev.wrapping_add(1);
        }

        // ④ 月结 K2：tick % 300 == 299 的 Tick 末尾，在日结之后。
        if clock::is_month_boundary(t) {
            self.run_month_step();
        }

        // ⑤ tick += 1，日期取 tick_to_date(tick)。
        self.state.tick = t.saturating_add(1);
        let date = clock::tick_to_date(self.state.tick);
        self.state.year = date.year;
        self.state.month = date.month;
        self.state.day = date.day;
        power_changed || water_changed || occupancy_changed
    }

    /// ② 每 Tick 计税累加（sim-rules §7.2，`docs/ipc-v0.0.1.0.md` §2.3）：
    /// `acc_tax_r += population × 2000 × tax_r × m_tax`、`acc_tax_c += 运转商业岗位 × 3000 × tax_c × m_tax`、
    /// `acc_tax_i += 运转工业原始岗位 × 3000 × tax_i × m_tax`，四税逐 Tick 共用当时的倍率。
    /// AI 附加税中只有算力中心按现存排位递减，维护费按全部现存设施计。
    /// 人口与岗位都取本 Tick 开始时（指令后、日结前）的现场计数。
    fn accrue_taxes(&mut self) {
        let m_tax = 100 + i128::from(self.state.policy_value(PolicyGroup::TaxIncome));
        let counts = self.city_counts();
        let population = i128::from(counts.population.max(0));
        let tax_r = i128::from(self.state.tax_r);
        let tax_delta = population * 2_000 * tax_r * m_tax;
        self.state.acc_tax_r = saturating_i64(i128::from(self.state.acc_tax_r) + tax_delta);

        let tax_c = i128::from(self.state.tax_c);
        let commercial_delta = i128::from(counts.jobs_commercial.max(0)) * 3_000 * tax_c * m_tax;
        self.state.acc_tax_c = saturating_i64(i128::from(self.state.acc_tax_c) + commercial_delta);

        let tax_i = i128::from(self.state.tax_i);
        let industrial_delta =
            i128::from(counts.jobs_industrial_raw.max(0)) * 3_000 * tax_i * m_tax;
        self.state.acc_tax_i = saturating_i64(i128::from(self.state.acc_tax_i) + industrial_delta);

        let (upkeep_delta, ai_tax_base) = self.facility_deltas();
        let ai_delta = ai_tax_base * m_tax;
        self.state.acc_tax_ai = saturating_i64(i128::from(self.state.acc_tax_ai) + ai_delta);
        self.state.acc_upkeep = saturating_i64(i128::from(self.state.acc_upkeep) + upkeep_delta);
    }

    /// 按栋计维护费和工厂附加税。算力中心单独排序，停产时税基为零，仍占排位。
    fn facility_deltas(&self) -> (i128, i128) {
        let mut upkeep = 0i128;
        let mut ai_tax_base = 0i128;
        let mut centers = Vec::new();
        let mut seen_buildings = std::collections::BTreeSet::new();
        for tile in &self.state.tiles {
            if tile.occupancy == TileOccupancy::Road {
                let cents = self
                    .game_data
                    .find_building(command::ROAD_BASIC_DEF_ID)
                    .map(|def| def.monthly_upkeep_cents)
                    .unwrap_or(0);
                upkeep += i128::from(cents) * 100;
                continue;
            }
            if tile.occupancy == TileOccupancy::PowerLine {
                let cents = self
                    .game_data
                    .find_building("power_line")
                    .map(|def| def.monthly_upkeep_cents)
                    .unwrap_or(0);
                upkeep += i128::from(cents) * i128::from(self.state.budget_power);
                continue;
            }
            let Some(id) = tile.building_id else {
                continue;
            };
            if !seen_buildings.insert(id) {
                continue;
            }
            let Some(def) = self
                .game_data
                .find_building(tile.def_id.as_deref().unwrap_or_default())
            else {
                continue;
            };
            if !def.city_owned {
                continue;
            }
            let budget = if def.power_delta > 0 {
                self.state.budget_power
            } else if def.water_delta > 0 {
                self.state.budget_water
            } else {
                100
            };
            upkeep += i128::from(def.monthly_upkeep_cents) * i128::from(budget);
            if def.category != "ai" {
                continue;
            }
            let (_, _, operating) = self.building_operation(tile, id, def);
            let cents = if operating {
                def.extra_monthly_tax_cents
            } else {
                0
            };
            if def.def_id == command::AUTO_FACTORY_DEF_ID {
                ai_tax_base += i128::from(cents) * 100;
            } else if def.def_id == command::COMPUTE_CENTER_DEF_ID {
                let seq = self
                    .state
                    .building_order
                    .by_id
                    .get(&id)
                    .copied()
                    .unwrap_or(0);
                centers.push((seq, id, cents));
            }
        }
        centers.sort_unstable();
        for (rank, (_, _, cents)) in centers.into_iter().enumerate() {
            let percent = match rank {
                0 => 100,
                1 => 70,
                _ => 50,
            };
            ai_tax_base += i128::from(cents) * percent;
        }
        (upkeep, ai_tax_base)
    }

    /// E3 视为已供水。入住与计税只用 K3 实际分配结果。
    fn has_water(&self, id: u64) -> bool {
        self.water_grid_cache.as_ref().is_none_or(|grid| {
            grid.buildings
                .get(&id)
                .is_some_and(|building| !building.is_unwatered_load())
        })
    }

    /// 只统计运转住宅的实际入住人口及运转商业、工业、AI 建筑的岗位和替代量。
    pub(crate) fn city_counts(&self) -> CityCounts {
        self.city_counts_with_supply(|_, id, building| {
            !building.is_unpowered_load() && self.has_water(id)
        })
    }

    /// 共享人口、岗位和刚落成区划的统计规则，调用方选择已入网建筑的供给采样。
    fn city_counts_with_supply(
        &self,
        supplied: impl Fn(&TileSnapshot, u64, &crate::power::BuildingPower) -> bool,
    ) -> CityCounts {
        let mut counts = CityCounts {
            jobs_policy: i64::from(self.state.policy_value(PolicyGroup::Employment)),
            ..CityCounts::default()
        };
        let mut new_power = BTreeMap::<u16, u32>::new();
        let mut new_water = BTreeMap::<u16, u32>::new();
        let mut completed = BTreeMap::<(u16, Option<u16>), CityCounts>::new();
        let mut seen_buildings = std::collections::BTreeSet::new();
        for tile in &self.state.tiles {
            let Some(id) = tile.building_id else {
                continue;
            };
            if tile.level < 1
                || tile.flags & (TILE_FLAG_CONSTRUCTING | TILE_FLAG_ABANDONED) != 0
                || !seen_buildings.insert(id)
            {
                continue;
            }
            let Some(def_id) = tile.def_id.as_deref() else {
                continue;
            };
            let Some(def) = self.game_data.find_building(def_id) else {
                continue;
            };
            let target = match self.power_grid_cache.buildings.get(&id) {
                Some(building) if supplied(tile, id, building) => &mut counts,
                // 仅日结后、下一 Tick 前的 HUD 会看到尚未入网的落成区划。
                // 两网分别累计整批需求，另一网断供也不释放配额。终端绑定最小邻路分量。
                None if self.state.power_topology_dirty && tile.zone.is_some() => {
                    let water = self
                        .water_grid_cache
                        .as_ref()
                        .and_then(|grid| grid.adjacent_road_components(tile.index).min());
                    if let Some(id) = water {
                        let load = new_water.entry(id).or_default();
                        *load = load.saturating_add(def.water_delta.min(0).unsigned_abs());
                    }
                    let Some(power) = self.power_grid_cache.single_adjacent_component(tile.index)
                    else {
                        continue;
                    };
                    let load = new_power.entry(power).or_default();
                    *load = load.saturating_add(def.power_delta.min(0).unsigned_abs());
                    completed.entry((power, water)).or_default()
                }
                _ => continue,
            };
            let jobs = i64::from(def.jobs);
            match def.category.as_str() {
                "residential" => {
                    target.population += i64::from(
                        self.state
                            .resident_by_building
                            .get(&id)
                            .copied()
                            .unwrap_or(0),
                    );
                }
                "commercial" => target.jobs_commercial += jobs,
                "industrial" => target.jobs_industrial_raw += jobs,
                "ai" if tile.flags & TILE_FLAG_STALLED == 0 => {
                    target.jobs_ai += jobs;
                    target.job_displacement += i64::from(def.displaced_jobs);
                }
                _ => {}
            }
        }
        // 岗位按水电分量组合统计。任一分量余量不足，等下一次 K3 确认。
        for ((power, water), jobs) in completed {
            let component = self.power_grid_cache.components[&power];
            let water_ok = self.water_grid_cache.as_ref().is_none_or(|grid| {
                water.is_some_and(|id| {
                    let component = grid.components[&id];
                    component.supply.saturating_sub(component.demand) >= new_water[&id]
                })
            });
            if water_ok && component.supply.saturating_sub(component.demand) >= new_power[&power] {
                counts.jobs_commercial += jobs.jobs_commercial;
                counts.jobs_industrial_raw += jobs.jobs_industrial_raw;
            }
        }
        counts
    }

    pub(crate) fn mark_network_topology_dirty(&mut self) {
        self.state.power_topology_dirty = true;
        if self.water_grid_cache.is_some() {
            self.state.water_topology_dirty = true;
        }
    }

    fn mark_network_capacity_dirty(&mut self) {
        self.state.power_capacity_dirty = true;
        if self.water_grid_cache.is_some() {
            self.state.water_capacity_dirty = true;
        }
    }

    fn refresh_power_if_dirty(&mut self, dirty: &mut Vec<TileSnapshot>) -> bool {
        if !self.state.power_topology_dirty && !self.state.power_capacity_dirty {
            return false;
        }
        if self.state.power_topology_dirty {
            self.power_topology = crate::power::build_topology(&self.state, &self.game_data);
        }
        let grid = crate::power::evaluate_with_topology(
            &self.state,
            &self.game_data,
            &self.power_topology,
        );
        self.state.power_topology_dirty = false;
        self.state.power_capacity_dirty = false;
        let grid_changed = self.power_grid_cache != grid;
        self.power_grid_cache = grid;
        let before = dirty.len();
        self.write_power_flags(dirty);
        grid_changed || dirty.len() != before
    }

    fn write_power_flags(&mut self, dirty: &mut Vec<TileSnapshot>) {
        for tile in &mut self.state.tiles {
            let flags = self.power_grid_cache.tile_flags(tile);
            if tile.flags != flags {
                tile.flags = flags;
                dirty.push(tile.clone());
            }
        }
    }

    fn refresh_water_if_dirty(&mut self, dirty: &mut Vec<TileSnapshot>) -> bool {
        let Some(cache) = &mut self.water_grid_cache else {
            return false;
        };
        if !self.state.water_dirty() {
            return false;
        }
        // P0 两种脏标记均全量重算。
        let grid = water::evaluate(&self.state, &self.game_data);
        self.state.water_topology_dirty = false;
        self.state.water_capacity_dirty = false;
        let mut changed = *cache != grid;
        *cache = grid;
        for tile in &mut self.state.tiles {
            let flags = cache.tile_flags(tile);
            if tile.flags != flags {
                tile.flags = flags;
                dirty.push(tile.clone());
                changed = true;
            }
        }
        changed
    }

    fn sync_resident_occupancy(&mut self) -> bool {
        let mut changed = false;
        for tile in &self.state.tiles {
            let Some((id, capacity)) = completed_residence(tile, &self.game_data) else {
                continue;
            };
            let should_fill = self
                .power_grid_cache
                .buildings
                .get(&id)
                .is_some_and(|building| !building.is_unpowered_load())
                && self.has_water(id);
            let entry = self.state.resident_by_building.entry(id).or_insert(0);
            if *entry == 0 && should_fill {
                *entry = capacity;
                changed = true;
            }
        }
        let before = self.state.population;
        self.state.population = self.state.resident_population();
        changed |= self.state.population != before;
        if changed {
            self.mark_network_capacity_dirty();
        }
        changed
    }

    /// `res_lv1` 的居民容量（从 `buildings.json` 读，不写死第二份）。
    fn res_lv1_residents(&self) -> i64 {
        self.game_data
            .find_building(crate::growth::RES_LV1_DEF_ID)
            .map(|d| i64::from(d.residents))
            .unwrap_or(0)
    }

    /// ④ 月结 K2（sim-rules §7.3）：
    /// `tax_X = acc_tax_x div_euclid 3_000_000`（X = R / C / I / AI）、`upkeep = acc_upkeep div_euclid 30_000`，
    /// 余数各自留存；`net = tax_R + tax_C + tax_I + tax_AI − upkeep`，国库 += net（**不夹 0**）；
    /// 一次性收支单列，月度记录滚动保留 12 条。记账后清理到期政策。
    pub(crate) fn run_month_step(&mut self) {
        let tax_r = self.state.acc_tax_r.div_euclid(3_000_000);
        let tax_r_rem = self.state.acc_tax_r.rem_euclid(3_000_000);
        let tax_c = self.state.acc_tax_c.div_euclid(3_000_000);
        let tax_c_rem = self.state.acc_tax_c.rem_euclid(3_000_000);
        let tax_i = self.state.acc_tax_i.div_euclid(3_000_000);
        let tax_i_rem = self.state.acc_tax_i.rem_euclid(3_000_000);
        let tax_ai = self.state.acc_tax_ai.div_euclid(3_000_000);
        let tax_ai_rem = self.state.acc_tax_ai.rem_euclid(3_000_000);
        let upkeep = self.state.acc_upkeep.div_euclid(30_000);
        let upkeep_rem = self.state.acc_upkeep.rem_euclid(30_000);
        self.state.acc_tax_r = tax_r_rem;
        self.state.acc_tax_c = tax_c_rem;
        self.state.acc_tax_i = tax_i_rem;
        self.state.acc_tax_ai = tax_ai_rem;
        self.state.acc_upkeep = upkeep_rem;

        let net = tax_r
            .saturating_add(tax_c)
            .saturating_add(tax_i)
            .saturating_add(tax_ai)
            .saturating_sub(upkeep);
        let was_warning = self.deficit_warning();
        self.state.treasury_cents = self.state.treasury_cents.saturating_add(net);
        self.state.last_month_net_cents = net;

        // 第 n 个月执行序号 300n−1 的月结，记录月份为第 n 月（`docs/ipc-v0.0.0.4.md` §2.1：
        // 年月由 tick_to_date(300(n−1)) 取，即该月第 1 天，对应执行序号 300(n−1)）。
        let date = clock::tick_to_date(self.state.tick.saturating_sub(299));
        let one_time = std::mem::take(&mut self.state.month_one_time_cents);
        self.state.monthly_records.push(MonthRecord {
            year: date.year,
            month: date.month,
            residential_tax_cents: tax_r,
            commercial_tax_cents: tax_c,
            industrial_tax_cents: tax_i,
            ai_tax_cents: tax_ai,
            road_upkeep_cents: upkeep,
            one_time_cents: (one_time != 0).then_some(one_time),
            net_cents: net,
        });
        if self.state.monthly_records.len() > 12 {
            self.state.monthly_records.remove(0);
        }

        // 第 3 步：已按本 Tick 的倍率计税。到下一 Tick 开始时失效的政策也可移除。
        let next_tick = self.state.tick.saturating_add(1);
        self.state
            .active_policies
            .retain(|policy| policy.expires_at_tick > next_tick);

        // 第 4 步：按日结后的住宅入住总数逐档发奖，只增加国库，不回写本月净额。
        for (index, (threshold, reward_cents)) in POPULATION_MILESTONES.into_iter().enumerate() {
            let bit = 1u8 << index;
            if self.state.population >= threshold && self.state.milestone_mask & bit == 0 {
                self.state.treasury_cents = self.state.treasury_cents.saturating_add(reward_cents);
                self.state.milestone_mask |= bit;
            }
        }

        // 第 5 步：按发奖后的余额和本期月报更新预警与援助，破产直接由余额判定。
        self.update_deficit_warning(was_warning);
        self.state.emergency_aid_months = if !self.state.emergency_aid_claimed
            && self.state.treasury_cents <= EMERGENCY_AID_THRESHOLD_CENTS
            && net <= 0
        {
            (self.state.emergency_aid_months + 1).min(EMERGENCY_AID_MONTHS)
        } else {
            0
        };
    }

    fn utility_reachable_tiles(&self) -> Vec<bool> {
        self.state
            .tiles
            .iter()
            .enumerate()
            .map(|(index, tile)| {
                let index = index as u16;
                tile.zone.is_some()
                    && tile.building_id.is_none()
                    && self.power_topology.is_power_reachable(index)
                    && self
                        .water_grid_cache
                        .as_ref()
                        .is_none_or(|grid| grid.is_water_reachable(index))
            })
            .collect()
    }

    /// 切换模拟倍速（0.0.0.1 保留入口，递增 `state_seq`，暂不推进日期）。
    pub fn set_speed(&mut self, speed: SimSpeed) -> StateFrame {
        self.state.speed = speed;
        self.state_seq = self.state_seq.saturating_add(1);
        self.build_state_frame(Vec::new())
    }

    /// 顶栏与全局 HUD 快照。需求与失业率不存状态，由当前人口与现场计数的岗位实时导出
    /// （sim-rules §6.2–§6.3，`docs/ipc-v0.0.1.0.md` §2.1）。
    pub fn hud_snapshot(&self) -> HudSnapshot {
        let counts = self.city_counts();
        let power_outage = self.power_grid_cache.has_outage;
        let (water_supply, water_demand, water_outage) = self
            .water_grid_cache
            .as_ref()
            .map_or((0, 0, false), |grid| {
                (grid.water_supply, grid.water_demand, grid.water_outage)
            });
        let demands = demand::demands(
            &counts,
            i64::from(self.state.tax_r),
            i64::from(self.state.tax_c),
            i64::from(self.state.tax_i),
        );
        HudSnapshot {
            tick: self.state.tick,
            year: self.state.year,
            month: self.state.month,
            day: self.state.day,
            speed: self.state.speed,
            treasury_cents: self.state.treasury_cents,
            last_month_net_cents: self.state.last_month_net_cents,
            monthly_records: self.state.monthly_records.clone(),
            tax_r: self.state.tax_r,
            tax_c: self.state.tax_c,
            tax_i: self.state.tax_i,
            budget_power: self.state.budget_power,
            budget_water: self.state.budget_water,
            deficit_warning: self.deficit_warning(),
            is_bankrupt: self.is_bankrupt(),
            emergency_aid_available: self.emergency_aid_available(),
            emergency_aid_claimed: self.state.emergency_aid_claimed,
            population: u32::try_from(self.state.population.max(0)).unwrap_or(0),
            jobs_industrial_raw: u32::try_from(counts.jobs_industrial_raw).unwrap_or(0),
            displaced_jobs: u32::try_from(demand::displaced_jobs(&counts)).unwrap_or(0),
            jobs_ai: u32::try_from(counts.jobs_ai).unwrap_or(0),
            effective_jobs: u32::try_from(demand::effective_jobs(&counts)).unwrap_or(0),
            unemployment_bp: demand::unemployment_bp(&counts),
            happiness_avg: self.happiness_avg(),
            demand_r: demands.r as i8,
            demand_c: demands.c as i8,
            demand_i: demands.i as i8,
            power_supply: self.power_grid_cache.total_supply,
            power_demand: self.power_grid_cache.total_demand,
            power_outage,
            water_supply,
            water_demand,
            water_outage,
            alerts_count: u16::from(power_outage) + u16::from(water_outage),
            alerts: self.condition_alerts(),
            milestone_mask: self.state.milestone_mask,
            pending_proposals: self.state.pending_proposals,
            ai_mode: self.state.ai_mode,
        }
    }

    /// 读档开启新纪元时，水电已重建，脏存档中的旧标记仍须留到 Tick 写回。
    /// 快照和预警共用发布值，保持状态哈希、回放及下一 Tick 的脏格集合不变。
    pub(crate) fn published_flags(&self, tile: &TileSnapshot) -> u8 {
        let mut flags = tile.flags;
        if self.state.power_topology_dirty || self.state.power_capacity_dirty {
            flags = self.power_grid_cache.tile_flags(tile);
        }
        if let (true, Some(grid)) = (self.state.water_dirty(), &self.water_grid_cache) {
            // 两网都从原格读取，只合入缺水位，保留刚同步的断电位。
            flags = (flags & !TILE_FLAG_NO_WATER) | (grid.tile_flags(tile) & TILE_FLAG_NO_WATER);
        }
        flags
    }

    fn published_tiles(&self, mut tiles: Vec<TileSnapshot>) -> Vec<TileSnapshot> {
        for tile in &mut tiles {
            tile.flags = self.published_flags(tile);
        }
        tiles
    }

    /// 全量快照（`display_version` 由壳层从构建期注入，不入内核状态）。
    pub fn full_snapshot(&self, display_version: impl Into<String>) -> FullSnapshot {
        FullSnapshot {
            city_id: self.state.city_id.clone(),
            city_name: self.state.city_name.clone(),
            map_id: self.state.map_id.clone(),
            city_epoch: self.city_epoch,
            state_seq: self.state_seq,
            overlay_rev: self.overlay_rev,
            display_version: display_version.into(),
            map_width: map::WIDTH,
            map_height: map::HEIGHT,
            hud: self.hud_snapshot(),
            tiles: self.published_tiles(self.state.tiles.clone()),
        }
    }

    /// 增量状态帧。
    pub fn build_state_frame(&self, dirty_tiles: Vec<TileSnapshot>) -> StateFrame {
        StateFrame {
            city_epoch: self.city_epoch,
            state_seq: self.state_seq,
            council_pending_id: None,
            hud: self.hud_snapshot(),
            dirty_tiles: self.published_tiles(dirty_tiles),
            overlay_rev: self.overlay_rev,
        }
    }

    /// 执行玩家指令或壳层生成的内部指令，返回执行结果与脏地块列表。
    pub fn apply_command(&mut self, cmd: SimCommand) -> (CommandResult, Vec<TileSnapshot>) {
        let command_id = self.command_seq.saturating_add(1);
        let was_warning = self.deficit_warning();
        let (result, dirty) = match cmd {
            SimCommand::PlaceRoadPath { start, end, bend } => {
                self.place_road_path(command_id, start, end, bend)
            }
            SimCommand::PlacePowerLinePath { start, end, bend } => {
                self.place_power_line_path(command_id, start, end, bend)
            }
            SimCommand::PlaceZoneRect { zone, start, end } => {
                self.place_zone_rect(command_id, zone, start, end)
            }
            SimCommand::BulldozeRect { start, end } => self.bulldoze_rect(command_id, start, end),
            SimCommand::PlaceBuilding {
                ref def_id,
                anchor,
                rotation,
            } => self.place_building(command_id, def_id, anchor, rotation),
            SimCommand::SetTaxRates { r, c, i } => self.set_finances(
                command_id,
                AdvisorFinanceActions {
                    taxes: Some(AdvisorTaxPatch {
                        residential: r,
                        commercial: c,
                        industrial: i,
                    }),
                    budget: None,
                },
            ),
            SimCommand::SetBudget { power, water } => self.set_finances(
                command_id,
                AdvisorFinanceActions {
                    taxes: None,
                    budget: Some(AdvisorBudgetPatch { power, water }),
                },
            ),
            SimCommand::ApplyAdvisorDraft { actions, .. } => self.set_finances(command_id, actions),
            SimCommand::ResolveProposal {
                proposal_id,
                result,
                arrived_tick,
                ref template_id,
                ref effects,
                ..
            } => {
                let entry = ProposalHistoryEntry {
                    proposal_id,
                    template_id: template_id.clone(),
                    result,
                    arrived_tick,
                    resolved_tick: self.state.tick,
                };
                (
                    self.resolve_proposal(command_id, entry, effects),
                    Vec::new(),
                )
            }
            SimCommand::AcceptEmergencyAid => (self.accept_emergency_aid(command_id), Vec::new()),
        };
        // 玩家指令即使被拒也记入回放。内部指令只有整条校验成功才提交序号和回放条目，
        // 否则仅推进 command_seq 也会改变状态哈希（D-T-04）。
        if result.ok || !cmd.is_internal() {
            self.command_seq = command_id;
            self.state.command_seq = command_id;
            self.state.replay_log.push(ReplayEntry {
                tick: self.state.tick,
                command_seq: command_id,
                command: cmd,
            });
        }
        // 月中建拆、援助和提案收支立即生效，暂停时也不等下一 Tick。
        if result.ok {
            self.update_deficit_warning(was_warning);
        }
        if !dirty.is_empty() {
            self.pollution_cache
                .sync_snapshot(&mut self.state, &self.game_data);
        }
        (result, dirty)
    }

    fn accept_emergency_aid(&mut self, command_id: u64) -> CommandResult {
        let reject =
            |error| command::error_result(command_id, self.city_epoch, self.state_seq, error);
        if !self.emergency_aid_available() {
            return reject(CommandErrorCode::InvalidArgument {
                message: "当前无法领取紧急援助".to_string(),
            });
        }
        self.state.treasury_cents =
            match finance::credit(self.state.treasury_cents, EMERGENCY_AID_CENTS) {
                Ok(balance) => balance,
                Err(error) => return reject(error),
            };
        self.state.emergency_aid_claimed = true;
        self.state.emergency_aid_months = 0;
        self.state_seq = self.state_seq.saturating_add(1);
        CommandResult {
            total_cost_cents: -EMERGENCY_AID_CENTS,
            ..command_success(command_id, self.city_epoch, self.state_seq)
        }
    }

    /// 计算确定性状态哈希（tech-architecture §6.3）。
    pub fn compute_state_hash(&self) -> String {
        hash::compute_state_hash(&self.state, &self.game_data.game_data_hash)
    }

    /// 先校验整张卡，再同时提交税率和拨款。A01 也只推进一次帧序号。
    fn set_finances(
        &mut self,
        command_id: u64,
        actions: AdvisorFinanceActions,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        if let Err(error) = finance::validate_finance_actions(actions) {
            return (
                command::error_result(command_id, self.city_epoch, self.state_seq, error),
                Vec::new(),
            );
        }
        let taxes = actions.taxes.unwrap_or_default();
        let budget = actions.budget.unwrap_or_default();
        let state = &mut self.state;
        let before = (state.tax_r, state.tax_c, state.tax_i);
        state.tax_r = taxes.residential.unwrap_or(state.tax_r);
        state.tax_c = taxes.commercial.unwrap_or(state.tax_c);
        state.tax_i = taxes.industrial.unwrap_or(state.tax_i);

        let power = budget.power.unwrap_or(state.budget_power);
        let water = budget.water.unwrap_or(state.budget_water);
        let power_changed = power != state.budget_power;
        let water_changed = water != state.budget_water;
        state.budget_power = power;
        state.budget_water = water;
        state.power_capacity_dirty |= power_changed;
        state.water_capacity_dirty |= water_changed && self.water_grid_cache.is_some();
        if (state.tax_r, state.tax_c, state.tax_i) != before || power_changed || water_changed {
            self.state_seq = self.state_seq.saturating_add(1);
        }
        (
            command_success(command_id, self.city_epoch, self.state_seq),
            Vec::new(),
        )
    }
}

fn command_success(command_id: u64, city_epoch: u32, state_seq: u64) -> CommandResult {
    CommandResult {
        ok: true,
        command_id,
        city_epoch,
        state_seq,
        accepted_tiles: Vec::new(),
        rejected_tiles: Vec::new(),
        total_cost_cents: 0,
        error: None,
    }
}

#[cfg(test)]
mod hash_tests;
#[cfg(test)]
mod roundtrip;
