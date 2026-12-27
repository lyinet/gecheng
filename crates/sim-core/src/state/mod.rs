//! 城市核心状态与引擎（tech-architecture §6）。
//!
//! `SimState` 是可完整序列化的全部模拟状态：货币、地块、计数器、PRNG、回放指令流。
//! `city_epoch`/`state_seq`/`overlay_rev` 是前端渲染序号，不进状态哈希（§6.3），
//! 因此放在 `SimEngine` 的独立字段上，不做进 `SimState`。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clock;
use crate::command;
use crate::demand::{self, CityCounts};
use crate::game_data::GameData;
use crate::hash;
use crate::map;
use crate::rng::{DeterministicRng, RngState};
use sim_protocol::types::{
    AiMode, CommandResult, FullSnapshot, HudSnapshot, MonthRecord, ReplayEntry, SimCommand,
    SimSpeed, StateFrame, TileInspection, TileOccupancy, TileSnapshot, TILE_FLAG_CONSTRUCTING,
};

/// 开局初始国库余额：¥50,000（5,000,000 分，sim-rules §1）
pub const INITIAL_TREASURY_CENTS: i64 = 5_000_000;
/// 默认基础税率 9%（sim-rules §7）
pub const DEFAULT_TAX_RATE: u8 = 9;
/// 默认水电拨款 100%（P0 只有电力、供水两项，D-G-07）
pub const DEFAULT_BUDGET_PERCENT: u8 = 100;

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

/// 可完整序列化的城市模拟核心状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimState {
    pub city_id: String,
    pub tick: u64,
    pub year: u32,
    pub month: u8,
    pub day: u8,
    pub speed: SimSpeed,
    pub rng: RngState,
    pub treasury_cents: i64,
    pub last_month_net_cents: i64,
    /// 住宅税累加器分子（v0.0.0.4；每 Tick 累加，月结除 3,000,000，余数留存）
    pub acc_tax_r: i64,
    /// 商业税累加器分子（v0.0.1.0 新增，D-T-49；每 Tick 按运转商业岗位累加，月结除 3,000,000，余数留存；逻辑由后端实现）
    pub acc_tax_c: i64,
    /// 工业税累加器分子（v0.0.1.0 新增，D-T-49；每 Tick 按运转工业原始岗位累加，月结除 3,000,000，余数留存；逻辑由后端实现）
    pub acc_tax_i: i64,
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
    pub proposal_seq: u64,
    pub last_proposal_tick: u64,
    pub milestone_mask: u8,
    pub pending_proposals: u8,
    pub ai_mode: AiMode,
    pub tiles: Vec<TileSnapshot>,
    /// 三类区划成长计时器（按地块下标，全部入档并纳入状态哈希，sim-rules §5.2）
    pub zone_timers: BTreeMap<u16, crate::growth::ZoneTimer>,
    /// 当前人口（住宅入住合计，顶栏 `HudSnapshot.population`）
    pub population: i32,
    /// 每栋住宅的常住人口。停电时保留，只有运转人口参与需求、就业与计税。
    #[serde(default)]
    pub resident_by_building: BTreeMap<u64, u32>,
    /// 电网脏标记在下一个 Tick 开头消费，因此必须随存档保存。
    #[serde(default)]
    pub power_topology_dirty: bool,
    #[serde(default)]
    pub power_capacity_dirty: bool,
    /// 回放流：按 `command_seq` 顺序记录指令所在 Tick 与全文（§5.3）
    pub replay_log: Vec<ReplayEntry>,
}

impl SimState {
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
fn completed_residence(tile: &TileSnapshot, data: &GameData) -> Option<(u64, u32)> {
    let id = tile.building_id?;
    if tile.occupancy != TileOccupancy::Building
        || tile.level == 0
        || tile.flags & TILE_FLAG_CONSTRUCTING != 0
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
}

impl SimEngine {
    /// 以固定 32 字节种子和城市 ID 初始化 64×64 平原新城。
    pub fn new_with_seed(seed: [u8; 32], city_id: impl Into<String>) -> Result<Self, String> {
        let game_data = GameData::load_embedded()?;
        let rng = DeterministicRng::from_seed(seed);

        let state = SimState {
            city_id: city_id.into(),
            tick: 0,
            year: 1,
            month: 1,
            day: 1,
            speed: SimSpeed::Paused,
            rng: rng.snapshot(),
            treasury_cents: INITIAL_TREASURY_CENTS,
            last_month_net_cents: 0,
            acc_tax_r: 0,
            acc_tax_c: 0,
            acc_tax_i: 0,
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
            milestone_mask: 0,
            pending_proposals: 0,
            ai_mode: AiMode::LocalRule,
            tiles: map::empty_map(),
            zone_timers: BTreeMap::new(),
            population: 0,
            resident_by_building: BTreeMap::new(),
            power_topology_dirty: false,
            power_capacity_dirty: false,
            replay_log: Vec::new(),
        };

        Ok(Self {
            game_data,
            state,
            city_epoch: 1,
            state_seq: 0,
            overlay_rev: 0,
            command_seq: 0,
            power_topology: crate::power::PowerTopology::default(),
            power_grid_cache: crate::power::PowerGrid::default(),
        })
    }

    /// 用种子初始化一个新城（`city_id` 由种子派生）。
    pub fn new_from_seed(seed: [u8; 32]) -> Result<Self, String> {
        Self::new_with_seed(seed, default_city_id(&seed))
    }

    /// 从状态恢复引擎（内存往返 / 读档）：`city_epoch` 前进、渲染序号归零，前端据此拉全量（D-T-03）。
    pub fn from_state(mut state: SimState) -> Result<Self, String> {
        if state.tiles.len() != map::COUNT {
            return Err(format!(
                "地块数组长度不合法：期望 {}，实际 {}",
                map::COUNT,
                state.tiles.len()
            ));
        }
        let game_data = GameData::load_embedded()?;
        // 缺少逐栋记录的旧档只有在已有聚合人口时才回填，避免让未供电的新住宅提前入住。
        if state.resident_by_building.is_empty() && state.population > 0 {
            state.resident_by_building.extend(
                state
                    .tiles
                    .iter()
                    .filter_map(|tile| completed_residence(tile, &game_data)),
            );
        }
        state.population = state.resident_population();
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
        Ok(Self {
            game_data,
            state,
            city_epoch: 2,
            state_seq: 0,
            overlay_rev: 0,
            command_seq,
            power_topology,
            power_grid_cache,
        })
    }

    pub fn game_data(&self) -> &GameData {
        &self.game_data
    }

    pub fn state(&self) -> &SimState {
        &self.state
    }

    pub(crate) fn state_mut(&mut self) -> &mut SimState {
        &mut self.state
    }

    pub fn city_epoch(&self) -> u32 {
        self.city_epoch
    }

    pub fn state_seq(&self) -> u64 {
        self.state_seq
    }

    pub fn overlay_rev(&self) -> u32 {
        self.overlay_rev
    }

    /// 越界返回 None。有效格没有已发布的分量时，检查结果的 power 为 None。
    pub fn inspect_tile(&self, index: u16) -> Option<TileInspection> {
        let tile = self.state.tiles.get(usize::from(index))?;
        Some(TileInspection {
            city_epoch: self.city_epoch,
            state_seq: self.state_seq,
            index,
            power: self.power_grid_cache.inspect(tile, &self.power_topology),
        })
    }

    /// 按需读取上次 Tick 发布的电力图层。壳层在同一次读取中附加帧头。
    pub fn power_overlay(&self) -> [u8; map::COUNT] {
        self.power_grid_cache.overlay()
    }

    pub fn export_replay(&self) -> &[ReplayEntry] {
        &self.state.replay_log
    }

    /// 用同一批回放条目重演（跨轮次确定性校验，D-T-27）。
    pub fn replay_from_seed(
        seed: [u8; 32],
        city_id: impl Into<String>,
        entries: &[ReplayEntry],
    ) -> Result<Self, String> {
        let mut engine = Self::new_with_seed(seed, city_id)?;
        for entry in entries {
            if entry.tick > engine.state.tick {
                let delta = entry.tick.saturating_sub(engine.state.tick);
                engine.step_ticks(delta);
            }
            let _ = engine.apply_command(entry.command.clone());
        }
        Ok(engine)
    }

    /// 无界面推进 N 个 Tick（测试钩子 / 跑批 / 壳层节拍循环）。
    ///
    /// 逐 Tick 按 `docs/ipc-v0.0.0.4.md` §2.1 执行序号推进：状态 `tick == t` 时执行 t 号 Tick，
    /// 顺序固定为 ① 指令（由外部在 `tick == t` 时调用 `apply_command`，不属于本函数）
    /// → K3 电网重算与入住 → ② 计税累加（运转人口、岗位和设施维护）→ ③ 日结 K1（`t % 10 == 9`）
    /// → ④ 月结 K2（`t % 300 == 299`，在日结之后）→ ⑤ `tick += 1`，日期取 `tick_to_date`。
    /// 返回全部 Tick 累计的脏地块（电网、日结），按行主序去重。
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
        // 内核离线推进仍只对电网、入住或脏格变化计序。合批期间不可跳号。
        if publish_frame || changed || !dirty.is_empty() {
            self.state_seq = self.state_seq.saturating_add(1);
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

        // K3：脏标记在 Tick 开头统一消费，之后的人口和计税都使用同一份电网结果。
        let power_changed = self.refresh_power_if_dirty(dirty);
        let occupancy_changed = self.sync_resident_occupancy();

        // ② 计税累加：用本 Tick 开始时（指令后、日结前）的运转人口、岗位与设施。
        self.accrue_taxes();

        // ③ 日结 K1：tick % 10 == 9 的 Tick 末尾。
        let day_boundary = clock::is_day_boundary(t);
        if day_boundary {
            self.run_day_step(dirty);
        }
        // 日结和有效电网变化在同一 Tick 最多使图层失效一次（tech-architecture §5.2）。
        if day_boundary || power_changed {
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
        power_changed || occupancy_changed
    }

    /// ② 每 Tick 计税累加（sim-rules §7.2，`docs/ipc-v0.0.1.0.md` §2.3）：
    /// `acc_tax_r += population × 2000 × tax_r × m_tax`、`acc_tax_c += 运转商业岗位 × 3000 × tax_c × m_tax`、
    /// `acc_tax_i += 运转工业原始岗位 × 3000 × tax_i × m_tax`（m_tax 本版恒 100），
    /// 道路按格计维护费，电站按栋、高压线按格乘电力拨款。
    /// 人口与岗位都取本 Tick 开始时（指令后、日结前）的现场计数。
    fn accrue_taxes(&mut self) {
        let counts = self.city_counts();
        let population = i128::from(counts.population.max(0));
        let tax_r = i128::from(self.state.tax_r);
        let tax_delta = population * 2_000 * tax_r * 100;
        self.state.acc_tax_r = saturating_i64(i128::from(self.state.acc_tax_r) + tax_delta);

        let tax_c = i128::from(self.state.tax_c);
        let commercial_delta = i128::from(counts.jobs_commercial.max(0)) * 3_000 * tax_c * 100;
        self.state.acc_tax_c = saturating_i64(i128::from(self.state.acc_tax_c) + commercial_delta);

        let tax_i = i128::from(self.state.tax_i);
        let industrial_delta = i128::from(counts.jobs_industrial_raw.max(0)) * 3_000 * tax_i * 100;
        self.state.acc_tax_i = saturating_i64(i128::from(self.state.acc_tax_i) + industrial_delta);

        let upkeep_delta = self.facility_upkeep_delta();
        self.state.acc_upkeep = saturating_i64(i128::from(self.state.acc_upkeep) + upkeep_delta);
    }

    fn facility_upkeep_delta(&self) -> i128 {
        let mut upkeep = 0i128;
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
        }
        upkeep
    }

    /// 只统计运转住宅的实际入住人口和运转商业、工业的岗位。
    fn city_counts(&self) -> CityCounts {
        let mut counts = CityCounts::default();
        let mut completed = BTreeMap::<u16, (u32, CityCounts)>::new();
        let mut seen_buildings = std::collections::BTreeSet::new();
        for tile in &self.state.tiles {
            let Some(id) = tile.building_id else {
                continue;
            };
            if tile.level < 1
                || tile.flags & TILE_FLAG_CONSTRUCTING != 0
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
                Some(building) if !building.is_unpowered_load() => &mut counts,
                // 仅日结后、下一 Tick 前的 HUD 会看到尚未入网的落成区划。
                // 只确认已发布分量能覆盖的整批新增负荷，涉及并网或切负荷时等待 K3。
                None if self.state.power_topology_dirty && tile.zone.is_some() => {
                    let Some(component) =
                        self.power_grid_cache.single_adjacent_component(tile.index)
                    else {
                        continue;
                    };
                    let (load, jobs) = completed.entry(component).or_default();
                    *load = load.saturating_add(def.power_delta.min(0).unsigned_abs());
                    jobs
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
                _ => {}
            }
        }
        for (id, (load, jobs)) in completed {
            let component = self.power_grid_cache.components[&id];
            if component.supply.saturating_sub(component.demand) >= load {
                counts.jobs_commercial += jobs.jobs_commercial;
                counts.jobs_industrial_raw += jobs.jobs_industrial_raw;
            }
        }
        counts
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
                .is_some_and(|building| !building.is_unpowered_load());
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
            self.state.power_capacity_dirty = true;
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

    /// ④ 月结 K2（sim-rules §7.3 第 1、2 步，`docs/ipc-v0.0.1.0.md` §2.3）：
    /// `tax_X = acc_tax_x div_euclid 3_000_000`（X = R / C / I）、`upkeep = acc_upkeep div_euclid 30_000`，
    /// 余数各自留存；`net = tax_R + tax_C + tax_I − upkeep`，国库 += net（**不夹 0**）；
    /// 写月度记录（滚动 12 条），设 `last_month_net_cents = net`。第 3–5 步本版不做。
    pub(crate) fn run_month_step(&mut self) {
        let tax_r = self.state.acc_tax_r.div_euclid(3_000_000);
        let tax_r_rem = self.state.acc_tax_r.rem_euclid(3_000_000);
        let tax_c = self.state.acc_tax_c.div_euclid(3_000_000);
        let tax_c_rem = self.state.acc_tax_c.rem_euclid(3_000_000);
        let tax_i = self.state.acc_tax_i.div_euclid(3_000_000);
        let tax_i_rem = self.state.acc_tax_i.rem_euclid(3_000_000);
        let upkeep = self.state.acc_upkeep.div_euclid(30_000);
        let upkeep_rem = self.state.acc_upkeep.rem_euclid(30_000);
        self.state.acc_tax_r = tax_r_rem;
        self.state.acc_tax_c = tax_c_rem;
        self.state.acc_tax_i = tax_i_rem;
        self.state.acc_upkeep = upkeep_rem;

        let net = tax_r
            .saturating_add(tax_c)
            .saturating_add(tax_i)
            .saturating_sub(upkeep);
        self.state.treasury_cents = self.state.treasury_cents.saturating_add(net);
        self.state.last_month_net_cents = net;

        // 第 n 个月执行序号 300n−1 的月结，记录月份为第 n 月（`docs/ipc-v0.0.0.4.md` §2.1：
        // 年月由 tick_to_date(300(n−1)) 取，即该月第 1 天，对应执行序号 300(n−1)）。
        let date = clock::tick_to_date(self.state.tick.saturating_sub(299));
        self.state.monthly_records.push(MonthRecord {
            year: date.year,
            month: date.month,
            residential_tax_cents: tax_r,
            commercial_tax_cents: tax_c,
            industrial_tax_cents: tax_i,
            road_upkeep_cents: upkeep,
            net_cents: net,
        });
        if self.state.monthly_records.len() > 12 {
            self.state.monthly_records.remove(0);
        }
    }

    /// K1 日结：三类区划成长与落成（sim-rules §5、§6.3，`docs/ipc-v0.0.1.0.md` §2.1–§2.2）。
    ///
    /// 读日初快照（当日开工、落成之前的人口与岗位，与当日计税累加同一份）算 RCI 需求与各类名额
    /// → 按行主序为每个空区划格（任一类、尚无建筑）抽 1 个 `u32`（rng 唯一抽取点，跨类按 index 升序）
    /// → 统一提交。
    pub(crate) fn run_day_step(&mut self, dirty: &mut Vec<TileSnapshot>) {
        let counts = self.city_counts();
        let demands = demand::demands(
            &counts,
            i64::from(self.state.tax_r),
            i64::from(self.state.tax_c),
            i64::from(self.state.tax_i),
        );

        // 日初快照：只对本 Tick 开始时仍无建筑的区划格抽 rng（跨类统一按 index 升序）
        let mut rng_u32: Vec<u32> = vec![0u32; self.state.tiles.len()];
        let mut rng = DeterministicRng::from_state(self.state.rng);
        for (index, tile) in self.state.tiles.iter().enumerate() {
            if tile.zone.is_some() && tile.building_id.is_none() {
                rng_u32[index] = rng.next_u32();
            }
        }
        self.state.rng = rng.snapshot();

        let residents_lv1 = self.res_lv1_residents();
        let power_reachable = self.power_reachable_tiles();
        let outcome = crate::growth::zone_day_step_with_power(
            &mut self.state.tiles,
            &mut self.state.zone_timers,
            &rng_u32,
            demands.as_array(),
            residents_lv1,
            &power_reachable,
            self.state.tick < clock::TICKS_PER_DAY * 90,
        );
        let completed_building_ids = outcome.completed_building_ids;
        for &id in &completed_building_ids {
            self.state.building_order.record(id);
            self.state.resident_by_building.entry(id).or_insert(0);
        }
        if !completed_building_ids.is_empty() {
            self.state.power_topology_dirty = true;
            self.state.power_capacity_dirty = true;
        }
        dirty.extend(outcome.dirty_tiles);
    }

    fn power_reachable_tiles(&self) -> Vec<bool> {
        (0..self.state.tiles.len())
            .map(|index| self.power_topology.is_power_reachable(index as u16))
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
            population: u32::try_from(self.state.population.max(0)).unwrap_or(0),
            unemployment_bp: demand::unemployment_bp(&counts),
            happiness_avg: None,
            demand_r: demands.r as i8,
            demand_c: demands.c as i8,
            demand_i: demands.i as i8,
            power_supply: self.power_grid_cache.total_supply,
            power_demand: self.power_grid_cache.total_demand,
            power_outage,
            water_supply: 0,
            water_demand: 0,
            alerts_count: u16::from(power_outage),
            milestone_mask: self.state.milestone_mask,
            pending_proposals: self.state.pending_proposals,
            ai_mode: self.state.ai_mode,
        }
    }

    /// 读档开启新纪元时，电网已重建，脏存档中的旧断电位仍须留到 Tick 写回。
    /// 仅同步下发副本，保持状态哈希、回放及下一 Tick 的脏格集合不变。
    fn published_tiles(&self, mut tiles: Vec<TileSnapshot>) -> Vec<TileSnapshot> {
        if self.state.power_topology_dirty || self.state.power_capacity_dirty {
            for tile in &mut tiles {
                tile.flags = self.power_grid_cache.tile_flags(tile);
            }
        }
        tiles
    }

    /// 全量快照（`display_version` 由壳层从构建期注入，不入内核状态）。
    pub fn full_snapshot(&self, display_version: impl Into<String>) -> FullSnapshot {
        FullSnapshot {
            city_id: self.state.city_id.clone(),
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
            hud: self.hud_snapshot(),
            dirty_tiles: self.published_tiles(dirty_tiles),
            overlay_rev: self.overlay_rev,
        }
    }

    /// 执行玩家指令，返回执行结果与脏地块列表。
    pub fn apply_command(&mut self, cmd: SimCommand) -> (CommandResult, Vec<TileSnapshot>) {
        self.command_seq = self.command_seq.saturating_add(1);
        self.state.command_seq = self.command_seq;
        let command_id = self.command_seq;
        let epoch = self.city_epoch;
        let seq = self.state_seq;

        // 每条指令一分配 command_seq 就写入回放流，不论接受、跳过还是拒绝
        // （tech-architecture §5.3、§6.2）。回放时被拒绝的指令会重新执行并得到同样的结果。
        self.state.replay_log.push(ReplayEntry {
            tick: self.state.tick,
            command_seq: command_id,
            command: cmd.clone(),
        });

        match cmd {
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
                def_id,
                anchor,
                rotation,
            } => self.place_building(command_id, &def_id, anchor, rotation),
            SimCommand::SetTaxRates { r, c, i } => self.set_tax_rates(command_id, r, c, i),
            SimCommand::SetBudget { power, water } => self.set_budget(command_id, power, water),
            SimCommand::AcceptEmergencyAid => (
                command::unsupported_result(command_id, epoch, seq, "accept_emergency_aid"),
                Vec::new(),
            ),
        }
    }

    /// 计算确定性状态哈希（tech-architecture §6.3）。
    pub fn compute_state_hash(&self) -> String {
        hash::compute_state_hash(&self.state, &self.game_data.game_data_hash)
    }

    fn set_tax_rates(
        &mut self,
        command_id: u64,
        r: Option<u8>,
        c: Option<u8>,
        i: Option<u8>,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let epoch = self.city_epoch;
        let old_seq = self.state_seq;
        if [r, c, i].into_iter().flatten().any(|rate| rate > 20) {
            return (
                command::error_result(
                    command_id,
                    epoch,
                    old_seq,
                    sim_protocol::types::CommandErrorCode::InvalidArgument {
                        message: "税率必须在 0..=20 范围内".to_string(),
                    },
                ),
                Vec::new(),
            );
        }
        let state = self.state_mut();
        let before = (state.tax_r, state.tax_c, state.tax_i);
        if let Some(rate) = r {
            state.tax_r = rate;
        }
        if let Some(rate) = c {
            state.tax_c = rate;
        }
        if let Some(rate) = i {
            state.tax_i = rate;
        }
        if (state.tax_r, state.tax_c, state.tax_i) != before {
            self.state_seq = self.state_seq.saturating_add(1);
        }
        (
            command_success(command_id, epoch, self.state_seq),
            Vec::new(),
        )
    }

    fn set_budget(
        &mut self,
        command_id: u64,
        power: Option<u8>,
        water: Option<u8>,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let epoch = self.city_epoch;
        let old_seq = self.state_seq;
        if [power, water]
            .into_iter()
            .flatten()
            .any(|budget| budget > 100)
        {
            return (
                command::error_result(
                    command_id,
                    epoch,
                    old_seq,
                    sim_protocol::types::CommandErrorCode::InvalidArgument {
                        message: "拨款必须在 0..=100 范围内".to_string(),
                    },
                ),
                Vec::new(),
            );
        }
        let state = self.state_mut();
        let before = (state.budget_power, state.budget_water);
        if let Some(value) = power {
            state.budget_power = value;
        }
        if let Some(value) = water {
            state.budget_water = value;
        }
        let changed = (state.budget_power, state.budget_water) != before;
        let power_changed = state.budget_power != before.0;
        if changed {
            self.state_seq = self.state_seq.saturating_add(1);
        }
        if power_changed {
            self.state_mut().power_capacity_dirty = true;
        }
        (
            command_success(command_id, epoch, self.state_seq),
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
