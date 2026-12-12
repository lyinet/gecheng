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
    AiMode, CommandResult, FullSnapshot, HudSnapshot, ReplayEntry, SimCommand, SimSpeed,
    StateFrame, TileSnapshot,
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
    /// 回放流：按 `command_seq` 顺序记录指令所在 Tick 与全文（§5.3）
    pub replay_log: Vec<ReplayEntry>,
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

    /// 无界面推进 N 个 Tick（测试钩子 / 跑批；0.0.0.1 游戏时间不自动走，日期保持开局值）。
    pub fn step_ticks(&mut self, ticks: u64) {
        if ticks == 0 {
            return;
        }
        self.state.tick = self.state.tick.saturating_add(ticks);
        let date = clock::tick_to_date(self.state.tick);
        self.state.year = date.year;
        self.state.month = date.month;
        self.state.day = date.day;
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
            population: 0,
            happiness_avg: None,
            demand_r: 0,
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
            SimCommand::PlaceRoadPath { start, end, .. } => {
                // 0.0.0.1：只收单格（start == end）；拖拽批量留到 0.0.0.2
                if start != end {
                    return (
                        command::unsupported_result(command_id, epoch, seq, "drag_road_path"),
                        Vec::new(),
                    );
                }
                self.place_road_single(command_id, start)
            }
            SimCommand::PlacePowerLinePath { .. } => (
                command::unsupported_result(command_id, epoch, seq, "place_power_line_path"),
                Vec::new(),
            ),
            SimCommand::PlaceZoneRect { .. } => (
                command::unsupported_result(command_id, epoch, seq, "place_zone_rect"),
                Vec::new(),
            ),
            SimCommand::BulldozeRect { .. } => (
                command::unsupported_result(command_id, epoch, seq, "bulldoze_rect"),
                Vec::new(),
            ),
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
