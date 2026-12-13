//! 城市核心状态与引擎（tech-architecture §6）。
//!
//! `SimState` 是可完整序列化的全部模拟状态：货币、地块、计数器、PRNG、回放指令流。
//! `city_epoch`/`state_seq`/`overlay_rev` 是前端渲染序号，不进状态哈希（§6.3），
//! 因此放在 `SimEngine` 的独立字段上，不做进 `SimState`。

use serde::{Deserialize, Serialize};

use crate::clock;
use crate::command;
use crate::game_data::GameData;
use crate::hash;
use crate::map;
use crate::rng::{DeterministicRng, RngState};
use sim_protocol::types::{
    AiMode, CommandResult, FullSnapshot, HudSnapshot, MonthRecord, ReplayEntry, SimCommand,
    SimSpeed, StateFrame, TileSnapshot,
};

/// 开局初始国库余额：¥50,000（5,000,000 分，sim-rules §1）
pub const INITIAL_TREASURY_CENTS: i64 = 5_000_000;
/// 默认基础税率 9%（sim-rules §7）
pub const DEFAULT_TAX_RATE: u8 = 9;
/// 默认水电拨款 100%（P0 只有电力、供水两项，D-G-07）
pub const DEFAULT_BUDGET_PERCENT: u8 = 100;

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
    /// 商业税累加器分子（v0.0.1.0 新增，D-T-48；每 Tick 按运转商业岗位累加，月结除 3,000,000，余数留存；逻辑由后端实现）
    pub acc_tax_c: i64,
    /// 工业税累加器分子（v0.0.1.0 新增，D-T-48；每 Tick 按运转工业原始岗位累加，月结除 3,000,000，余数留存；逻辑由后端实现）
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
    /// 落成建筑时分配的单调序号（sim-rules §1.3 排序键）
    pub built_seq: u64,
    /// 下一个实体 ID
    pub next_entity_id: u64,
    pub proposal_seq: u64,
    pub last_proposal_tick: u64,
    pub milestone_mask: u8,
    pub pending_proposals: u8,
    pub ai_mode: AiMode,
    pub tiles: Vec<TileSnapshot>,
    /// 住宅成长计时器（按地块下标，全部入档并纳入状态哈希，sim-rules §5.2）
    pub res_timers: std::collections::BTreeMap<u16, crate::growth::ResTimer>,
    /// 当前人口（住宅入住合计，顶栏 `HudSnapshot.population`）
    pub population: i32,
    /// 回放流：按 `command_seq` 顺序记录指令所在 Tick 与全文（§5.3）
    pub replay_log: Vec<ReplayEntry>,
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
            next_entity_id: 1,
            proposal_seq: 0,
            last_proposal_tick: 0,
            milestone_mask: 0,
            pending_proposals: 0,
            ai_mode: AiMode::LocalRule,
            tiles: map::empty_map(),
            res_timers: std::collections::BTreeMap::new(),
            population: 0,
            replay_log: Vec::new(),
        };

        Ok(Self {
            game_data,
            state,
            city_epoch: 1,
            state_seq: 0,
            overlay_rev: 0,
            command_seq: 0,
        })
    }

    /// 用种子初始化一个新城（`city_id` 由种子派生）。
    pub fn new_from_seed(seed: [u8; 32]) -> Result<Self, String> {
        Self::new_with_seed(seed, default_city_id(&seed))
    }

    /// 从状态恢复引擎（内存往返 / 读档）：`city_epoch` 前进、渲染序号归零，前端据此拉全量（D-T-03）。
    pub fn from_state(state: SimState) -> Result<Self, String> {
        if state.tiles.len() != map::COUNT {
            return Err(format!(
                "地块数组长度不合法：期望 {}，实际 {}",
                map::COUNT,
                state.tiles.len()
            ));
        }
        let game_data = GameData::load_embedded()?;
        let command_seq = state.command_seq;
        Ok(Self {
            game_data,
            state,
            city_epoch: 2,
            state_seq: 0,
            overlay_rev: 0,
            command_seq,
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
    /// → ② 计税累加（用当下人口与道路数）→ ③ 日结 K1（`t % 10 == 9`）
    /// → ④ 月结 K2（`t % 300 == 299`，在日结之后）→ ⑤ `tick += 1`，日期取 `tick_to_date`。
    /// 返回全部 Tick 累计的脏地块（日结改变的地块）。
    pub fn step_ticks(&mut self, ticks: u64) -> Vec<TileSnapshot> {
        let mut dirty: Vec<TileSnapshot> = Vec::new();
        for _ in 0..ticks {
            self.step_one_tick(&mut dirty);
        }
        dirty
    }

    /// 推进 1 个 Tick（②–⑤），Tick 执行顺序写死见 `docs/ipc-v0.0.0.4.md` §2.1。
    fn step_one_tick(&mut self, dirty: &mut Vec<TileSnapshot>) {
        let t = self.state.tick;

        // ② 计税累加：用本 Tick 开始时（指令后、日结前）的人口与道路数。
        self.accrue_taxes();

        // ③ 日结 K1：tick % 10 == 9 的 Tick 末尾。
        if clock::is_day_boundary(t) {
            self.run_day_step(dirty);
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
    }

    /// ② 每 Tick 计税累加（sim-rules §7.2，`docs/ipc-v0.0.0.4.md` §4）：
    /// `acc_tax_r += population × 2000 × tax_r × m_tax`（m_tax 本版恒 100），
    /// `acc_upkeep += road_count × monthly_upkeep_cents × b`（b 本版恒 100，
    /// `monthly_upkeep_cents` 从 game-data 读；road_count 以地块表现场计数）。
    fn accrue_taxes(&mut self) {
        let population = i128::from(self.state.population.max(0));
        let tax_r = i128::from(self.state.tax_r);
        let tax_delta = population * 2_000 * tax_r * 100;
        self.state.acc_tax_r = saturating_i64(i128::from(self.state.acc_tax_r) + tax_delta);

        let road_upkeep_cents = self
            .game_data
            .find_building(command::ROAD_BASIC_DEF_ID)
            .map(|d| d.monthly_upkeep_cents)
            .unwrap_or(0);
        let road_count = self
            .state
            .tiles
            .iter()
            .filter(|t| t.occupancy == sim_protocol::types::TileOccupancy::Road)
            .count();
        let upkeep_delta = i128::from(road_count as i64) * i128::from(road_upkeep_cents) * 100;
        self.state.acc_upkeep = saturating_i64(i128::from(self.state.acc_upkeep) + upkeep_delta);
    }

    /// ④ 月结 K2（sim-rules §7.3 第 1、2 步，`docs/ipc-v0.0.0.4.md` §2.1）：
    /// `tax_R = acc_tax_r div_euclid 3_000_000`、`upkeep = acc_upkeep div_euclid 30_000`，
    /// 余数留存；`net = tax_R − upkeep`，国库 += net（**不夹 0**）；写月度记录（滚动 12 条），
    /// 设 `last_month_net_cents = net`。第 3–5 步本版不做。
    pub(crate) fn run_month_step(&mut self) {
        let tax_r = self.state.acc_tax_r.div_euclid(3_000_000);
        let tax_r_rem = self.state.acc_tax_r.rem_euclid(3_000_000);
        let upkeep = self.state.acc_upkeep.div_euclid(30_000);
        let upkeep_rem = self.state.acc_upkeep.rem_euclid(30_000);
        self.state.acc_tax_r = tax_r_rem;
        self.state.acc_upkeep = upkeep_rem;

        let net = tax_r.saturating_sub(upkeep);
        self.state.treasury_cents = self.state.treasury_cents.saturating_add(net);
        self.state.last_month_net_cents = net;

        // 第 n 个月执行序号 300n−1 的月结，记录月份为第 n 月（`docs/ipc-v0.0.0.4.md` §2.1：
        // 年月由 tick_to_date(300(n−1)) 取，即该月第 1 天，对应执行序号 300(n−1)。
        let date = clock::tick_to_date(self.state.tick.saturating_sub(299));
        self.state.monthly_records.push(MonthRecord {
            year: date.year,
            month: date.month,
            residential_tax_cents: tax_r,
            // 商业、工业税脚手架填 0（v0.0.1.0，D-T-48）：后端实现三类计税与月结后填实，net 语义同步扩展
            commercial_tax_cents: 0,
            industrial_tax_cents: 0,
            road_upkeep_cents: upkeep,
            net_cents: net,
        });
        if self.state.monthly_records.len() > 12 {
            self.state.monthly_records.remove(0);
        }
    }

    /// K1 日结：E1–E4 下住宅成长与入住（sim-rules §5、§13）。
    ///
    /// 读日初快照 → 按行主序为每个空住宅区划抽 1 个 `u32`（rng 唯一抽取点）→ 统一提交。
    pub(crate) fn run_day_step(&mut self, dirty: &mut Vec<TileSnapshot>) {
        let quota = crate::growth::daily_quota(if self.e1_enabled() {
            crate::growth::E1_DEMAND_R
        } else {
            0
        });

        // 日初快照：只对本 Tick 开始时仍是空地住宅区划的格抽 rng
        let mut rng_u32: Vec<u32> = vec![0u32; self.state.tiles.len()];
        let mut rng = DeterministicRng::from_state(self.state.rng);
        for (index, tile) in self.state.tiles.iter().enumerate() {
            if tile.zone == Some(sim_protocol::types::ZoneKind::Residential)
                && tile.building_id.is_none()
            {
                rng_u32[index] = rng.next_u32();
            }
        }
        self.state.rng = rng.snapshot();

        let outcome = crate::growth::residential_day_step(
            &mut self.state.tiles,
            &mut self.state.res_timers,
            &rng_u32,
            quota,
        );
        self.state.population = self
            .state
            .population
            .saturating_add(i32::try_from(outcome.population_delta).unwrap_or(0));
        if !outcome.dirty_tiles.is_empty() {
            self.state_seq = self.state_seq.saturating_add(1);
        }
        dirty.extend(outcome.dirty_tiles);
    }

    /// E1 临时规则是否开启（按 `rules_profile.json` 开关，不写死）。
    fn e1_enabled(&self) -> bool {
        self.game_data
            .rules_profile
            .iter()
            .any(|r| r.id == "E1" && r.enabled)
    }

    /// 切换模拟倍速（0.0.0.1 保留入口，递增 `state_seq`，暂不推进日期）。
    pub fn set_speed(&mut self, speed: SimSpeed) -> StateFrame {
        self.state.speed = speed;
        self.state_seq = self.state_seq.saturating_add(1);
        self.build_state_frame(Vec::new())
    }

    /// 顶栏与全局 HUD 快照。
    pub fn hud_snapshot(&self) -> HudSnapshot {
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
            // 失业率脚手架填 0（v0.0.1.0，D-T-48）：后端按 sim-rules §6.2 由当前人口与岗位实时导出
            unemployment_bp: 0,
            happiness_avg: None,
            demand_r: if self.e1_enabled() {
                crate::growth::E1_DEMAND_R as i8
            } else {
                0
            },
            demand_c: 0,
            demand_i: 0,
            power_supply: 0,
            power_demand: 0,
            water_supply: 0,
            water_demand: 0,
            alerts_count: 0,
            milestone_mask: self.state.milestone_mask,
            pending_proposals: self.state.pending_proposals,
            ai_mode: self.state.ai_mode,
        }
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
            tiles: self.state.tiles.clone(),
        }
    }

    /// 增量状态帧。
    pub fn build_state_frame(&self, dirty_tiles: Vec<TileSnapshot>) -> StateFrame {
        StateFrame {
            city_epoch: self.city_epoch,
            state_seq: self.state_seq,
            hud: self.hud_snapshot(),
            dirty_tiles,
            overlay_rev: self.overlay_rev,
        }
    }

    /// 执行玩家指令，返回执行结果与脏地块列表（0.0.0.1 仅开放单格铺路）。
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

        match cmd.clone() {
            SimCommand::PlaceRoadPath { start, end, bend } => {
                // 0.0.0.2 起放开拖拽：按 bend 展开直线或 L 型路，一次校验、一次扣款
                self.place_road_path(command_id, start, end, bend)
            }
            SimCommand::PlacePowerLinePath { .. } => (
                command::unsupported_result(command_id, epoch, seq, "place_power_line_path"),
                Vec::new(),
            ),
            SimCommand::PlaceZoneRect { zone, start, end } => {
                self.place_zone_rect(command_id, zone, start, end)
            }
            SimCommand::BulldozeRect { start, end } => self.bulldoze_rect(command_id, start, end),
            SimCommand::PlaceBuilding { .. } => (
                command::unsupported_result(command_id, epoch, seq, "place_building"),
                Vec::new(),
            ),
            SimCommand::SetTaxRates { .. } => (
                command::unsupported_result(command_id, epoch, seq, "set_tax_rates"),
                Vec::new(),
            ),
            SimCommand::SetBudget { .. } => (
                command::unsupported_result(command_id, epoch, seq, "set_budget"),
                Vec::new(),
            ),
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
}

#[cfg(test)]
mod hash_tests;
#[cfg(test)]
mod roundtrip;
