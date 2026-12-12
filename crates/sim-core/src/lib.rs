#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod game_data;

use std::collections::BTreeSet;

use rand_chacha::ChaCha8Rng;
use rand_core::SeedableRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use game_data::GameData;
use sim_protocol::save::ENGINE_RULES_VERSION;
use sim_protocol::types::{
    AiMode, CommandErrorCode, CommandResult, FullSnapshot, HudSnapshot, RejectedTile, ReplayEntry,
    SimCommand, SimSpeed, StateFrame, TerrainKind, TileCoord, TileOccupancy, TileRejectReason,
    TileSnapshot, MAP_HEIGHT, MAP_WIDTH, ROAD_MASK_E, ROAD_MASK_N, ROAD_MASK_S, ROAD_MASK_W,
    TILE_COUNT,
};

/// 开局初始国库余额：¥50,000（单位：分，sim-rules §1）
pub const INITIAL_TREASURY_CENTS: i64 = 5_000_000;
/// 0.0.0.1 道路基础定义 ID
pub const ROAD_BASIC_DEF_ID: &str = "road_basic";
/// 默认基础税率（9%，sim-rules §7）
pub const DEFAULT_TAX_RATE: u8 = 9;
/// 默认水电拨款比例（100%）
pub const DEFAULT_BUDGET_PERCENT: u8 = 100;

/// 可完整序列化的城市模拟核心状态（严禁包含展示版本号、本地路径或外部 IO 句柄）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimState {
    pub city_id: String,
    pub city_epoch: u32,
    pub state_seq: u64,
    pub command_seq: u64,
    pub overlay_rev: u32,
    pub tick: u64,
    pub year: u32,
    pub month: u8,
    pub day: u8,
    pub speed: SimSpeed,
    pub rng_seed: [u8; 32],
    pub rng_stream: u64,
    pub rng_word_pos: u128,
    pub treasury_cents: i64,
    pub last_month_net_cents: i64,
    pub tax_r: u8,
    pub tax_c: u8,
    pub tax_i: u8,
    pub budget_power: u8,
    pub budget_water: u8,
    pub built_seq: u64,
    pub next_entity_id: u64,
    pub proposal_seq: u64,
    pub last_proposal_tick: u64,
    pub milestone_mask: u8,
    pub pending_proposals: u8,
    pub ai_mode: AiMode,
    pub tiles: Vec<TileSnapshot>,
    pub replay_log: Vec<ReplayEntry>,
}

/// 零 IO 确定性模拟引擎实例（封装静态数据表与核心状态）
#[derive(Debug, Clone)]
pub struct SimEngine {
    game_data: GameData,
    state: SimState,
}

impl SimEngine {
    /// 以固定 32 字节种子和城市 ID 初始化 64×64 平原新城（D-T-27 测试钩子入口）
    pub fn new_with_seed(seed: [u8; 32], city_id: impl Into<String>) -> Result<Self, String> {
        let game_data = GameData::load_embedded()?;
        let rng = ChaCha8Rng::from_seed(seed);
        let rng_stream = rng.get_stream();
        let rng_word_pos = rng.get_word_pos();

        let mut tiles = Vec::with_capacity(TILE_COUNT);
        for index in 0..TILE_COUNT {
            tiles.push(TileSnapshot {
                index: index as u16,
                terrain: TerrainKind::Plain,
                occupancy: TileOccupancy::Empty,
                zone: None,
                def_id: None,
                level: 0,
                building_id: None,
                is_anchor: false,
                road_mask: 0,
                flags: 0,
                rotation: 0,
            });
        }

        // 0.0.0.1 阶段日期固定在第 1 年 1 月 1 日且速度默认暂停，不推进游戏时间
        let state = SimState {
            city_id: city_id.into(),
            city_epoch: 1,
            state_seq: 0,
            command_seq: 0,
            overlay_rev: 0,
            tick: 0,
            year: 1,
            month: 1,
            day: 1,
            speed: SimSpeed::Paused,
            rng_seed: seed,
            rng_stream,
            rng_word_pos,
            treasury_cents: INITIAL_TREASURY_CENTS,
            last_month_net_cents: 0,
            tax_r: DEFAULT_TAX_RATE,
            tax_c: DEFAULT_TAX_RATE,
            tax_i: DEFAULT_TAX_RATE,
            budget_power: DEFAULT_BUDGET_PERCENT,
            budget_water: DEFAULT_BUDGET_PERCENT,
            built_seq: 0,
            next_entity_id: 1,
            proposal_seq: 0,
            last_proposal_tick: 0,
            milestone_mask: 0,
            pending_proposals: 0,
            ai_mode: AiMode::LocalRule,
            tiles,
            replay_log: Vec::new(),
        };

        Ok(Self { game_data, state })
    }

    /// 从序列化后的核心状态恢复引擎（用于内存往返与后续读档流程）
    pub fn from_state(state: SimState) -> Result<Self, String> {
        if state.tiles.len() != TILE_COUNT {
            return Err(format!(
                "地块数组长度不合法：期望 {TILE_COUNT}，实际 {}",
                state.tiles.len()
            ));
        }
        let game_data = GameData::load_embedded()?;
        Ok(Self { game_data, state })
    }

    /// 获取只读游戏数据表
    pub fn game_data(&self) -> &GameData {
        &self.game_data
    }

    /// 获取只读核心状态
    pub fn state(&self) -> &SimState {
        &self.state
    }

    /// 导出指令回放流（D-T-27）
    pub fn export_replay(&self) -> &[ReplayEntry] {
        &self.state.replay_log
    }

    /// 根据固定种子与指令流重演，用于跨轮次确定性回归校验（D-T-27）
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

    /// 无界面推进 N 个 Tick（0.0.0.1 骨架仅留确定性推进挂点，日期保持 1 年 1 月 1 日）
    pub fn step_ticks(&mut self, ticks: u64) {
        if ticks == 0 {
            return;
        }
        self.state.tick = self.state.tick.saturating_add(ticks);
    }

    /// 切换模拟倍速（0.0.0.1 保留命令入口与状态更新，暂不驱动时间流逝）
    pub fn set_speed(&mut self, speed: SimSpeed) -> StateFrame {
        self.state.speed = speed;
        self.state.state_seq = self.state.state_seq.saturating_add(1);
        self.build_state_frame(Vec::new())
    }

    /// 构造顶栏与全局 HUD 快照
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

    /// 构造全量快照（display_version 由壳层从构建期环境变量注入，不入内核状态）
    pub fn full_snapshot(&self, display_version: impl Into<String>) -> FullSnapshot {
        FullSnapshot {
            city_id: self.state.city_id.clone(),
            city_epoch: self.state.city_epoch,
            state_seq: self.state.state_seq,
            overlay_rev: self.state.overlay_rev,
            display_version: display_version.into(),
            map_width: MAP_WIDTH,
            map_height: MAP_HEIGHT,
            hud: self.hud_snapshot(),
            tiles: self.state.tiles.clone(),
        }
    }

    /// 构造增量状态帧
    pub fn build_state_frame(&self, dirty_tiles: Vec<TileSnapshot>) -> StateFrame {
        StateFrame {
            city_epoch: self.state.city_epoch,
            state_seq: self.state.state_seq,
            hud: self.hud_snapshot(),
            dirty_tiles,
            overlay_rev: self.state.overlay_rev,
        }
    }

    /// 执行玩家指令并返回执行结果与脏地块列表（0.0.0.1 仅开放单格铺路 PlaceRoadPath）
    pub fn apply_command(&mut self, cmd: SimCommand) -> (CommandResult, Vec<TileSnapshot>) {
        self.state.command_seq = self.state.command_seq.saturating_add(1);
        let command_id = self.state.command_seq;

        match cmd.clone() {
            SimCommand::PlaceRoadPath { start, end, .. } => {
                // 0.0.0.1 口径：复用 PlaceRoadPath 但只收单格（start == end），拖拽批量留到 0.0.0.2
                if start != end {
                    return (
                        CommandResult {
                            ok: false,
                            command_id,
                            city_epoch: self.state.city_epoch,
                            state_seq: self.state.state_seq,
                            accepted_tiles: Vec::new(),
                            rejected_tiles: Vec::new(),
                            total_cost_cents: 0,
                            error: Some(CommandErrorCode::UnsupportedInVersion {
                                feature: "drag_road_path".to_string(),
                            }),
                        },
                        Vec::new(),
                    );
                }
                self.apply_single_road(command_id, start, cmd)
            }
            SimCommand::PlacePowerLinePath { .. } => {
                self.unsupported_command(command_id, "place_power_line_path")
            }
            SimCommand::PlaceZoneRect { .. } => {
                self.unsupported_command(command_id, "place_zone_rect")
            }
            SimCommand::BulldozeRect { .. } => {
                self.unsupported_command(command_id, "bulldoze_rect")
            }
            SimCommand::PlaceBuilding { .. } => {
                self.unsupported_command(command_id, "place_building")
            }
            SimCommand::SetTaxRates { .. } => self.unsupported_command(command_id, "set_tax_rates"),
            SimCommand::SetBudget { .. } => self.unsupported_command(command_id, "set_budget"),
            SimCommand::AcceptEmergencyAid => {
                self.unsupported_command(command_id, "accept_emergency_aid")
            }
        }
    }

    /// 按定宽小端规范编码计算确定性状态哈希（tech-architecture §6.3，显式包含 ENGINE_RULES_VERSION）
    pub fn compute_state_hash(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"GECHENG_SIM_STATE_V1");
        hasher.update(ENGINE_RULES_VERSION.to_le_bytes());
        update_str(&mut hasher, &self.game_data.game_data_hash);

        update_str(&mut hasher, &self.state.city_id);
        hasher.update(self.state.city_epoch.to_le_bytes());
        hasher.update(self.state.state_seq.to_le_bytes());
        hasher.update(self.state.command_seq.to_le_bytes());
        hasher.update(self.state.overlay_rev.to_le_bytes());
        hasher.update(self.state.tick.to_le_bytes());
        hasher.update(self.state.year.to_le_bytes());
        hasher.update([
            self.state.month,
            self.state.day,
            speed_code(self.state.speed),
        ]);
        hasher.update(self.state.rng_seed);
        hasher.update(self.state.rng_stream.to_le_bytes());
        hasher.update(self.state.rng_word_pos.to_le_bytes());
        hasher.update(self.state.treasury_cents.to_le_bytes());
        hasher.update(self.state.last_month_net_cents.to_le_bytes());
        hasher.update([
            self.state.tax_r,
            self.state.tax_c,
            self.state.tax_i,
            self.state.budget_power,
            self.state.budget_water,
        ]);
        hasher.update(self.state.built_seq.to_le_bytes());
        hasher.update(self.state.next_entity_id.to_le_bytes());
        hasher.update(self.state.proposal_seq.to_le_bytes());
        hasher.update(self.state.last_proposal_tick.to_le_bytes());
        hasher.update([self.state.milestone_mask, self.state.pending_proposals]);

        hasher.update((self.state.tiles.len() as u32).to_le_bytes());
        for tile in &self.state.tiles {
            hasher.update(tile.index.to_le_bytes());
            hasher.update([
                tile.terrain as u8,
                tile.occupancy as u8,
                tile.zone.map_or(255, |z| z as u8),
                tile.level,
                u8::from(tile.is_anchor),
                tile.road_mask,
                tile.flags,
                tile.rotation,
            ]);
            match &tile.def_id {
                Some(def_id) => {
                    hasher.update([1u8]);
                    update_str(&mut hasher, def_id);
                }
                None => hasher.update([0u8]),
            }
            match tile.building_id {
                Some(id) => {
                    hasher.update([1u8]);
                    hasher.update(id.to_le_bytes());
                }
                None => hasher.update([0u8]),
            }
        }

        hex_encode(&hasher.finalize())
    }

    fn unsupported_command(
        &self,
        command_id: u64,
        feature: &str,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        (
            CommandResult {
                ok: false,
                command_id,
                city_epoch: self.state.city_epoch,
                state_seq: self.state.state_seq,
                accepted_tiles: Vec::new(),
                rejected_tiles: Vec::new(),
                total_cost_cents: 0,
                error: Some(CommandErrorCode::UnsupportedInVersion {
                    feature: feature.to_string(),
                }),
            },
            Vec::new(),
        )
    }

    fn apply_single_road(
        &mut self,
        command_id: u64,
        coord: TileCoord,
        original_cmd: SimCommand,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let Some(index) = coord_to_index(coord) else {
            return (
                CommandResult {
                    ok: true,
                    command_id,
                    city_epoch: self.state.city_epoch,
                    state_seq: self.state.state_seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: vec![RejectedTile {
                        index: None,
                        coord,
                        reason: TileRejectReason::OutOfBounds,
                    }],
                    total_cost_cents: 0,
                    error: None,
                },
                Vec::new(),
            );
        };

        let tile = &self.state.tiles[index as usize];
        if tile.terrain != TerrainKind::Plain {
            return (
                CommandResult {
                    ok: true,
                    command_id,
                    city_epoch: self.state.city_epoch,
                    state_seq: self.state.state_seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: vec![RejectedTile {
                        index: Some(index),
                        coord,
                        reason: TileRejectReason::InvalidTerrain,
                    }],
                    total_cost_cents: 0,
                    error: None,
                },
                Vec::new(),
            );
        }

        if tile.occupancy != TileOccupancy::Empty {
            return (
                CommandResult {
                    ok: true,
                    command_id,
                    city_epoch: self.state.city_epoch,
                    state_seq: self.state.state_seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: vec![RejectedTile {
                        index: Some(index),
                        coord,
                        reason: TileRejectReason::Occupied,
                    }],
                    total_cost_cents: 0,
                    error: None,
                },
                Vec::new(),
            );
        }

        let Some(road_def) = self.game_data.find_building(ROAD_BASIC_DEF_ID) else {
            return (
                CommandResult {
                    ok: false,
                    command_id,
                    city_epoch: self.state.city_epoch,
                    state_seq: self.state.state_seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: Vec::new(),
                    total_cost_cents: 0,
                    error: Some(CommandErrorCode::InternalError {
                        message: format!("缺少建筑定义 {ROAD_BASIC_DEF_ID}"),
                    }),
                },
                Vec::new(),
            );
        };

        let cost_cents = road_def.cost_cents;
        if self.state.treasury_cents < cost_cents {
            return (
                CommandResult {
                    ok: false,
                    command_id,
                    city_epoch: self.state.city_epoch,
                    state_seq: self.state.state_seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: Vec::new(),
                    total_cost_cents: 0,
                    error: Some(CommandErrorCode::InsufficientFunds {
                        needed_cents: cost_cents,
                        available_cents: self.state.treasury_cents,
                    }),
                },
                Vec::new(),
            );
        }

        let Some(next_treasury) = self.state.treasury_cents.checked_sub(cost_cents) else {
            return (
                CommandResult {
                    ok: false,
                    command_id,
                    city_epoch: self.state.city_epoch,
                    state_seq: self.state.state_seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: Vec::new(),
                    total_cost_cents: 0,
                    error: Some(CommandErrorCode::IntegerOverflow),
                },
                Vec::new(),
            );
        };

        self.state.treasury_cents = next_treasury;
        self.state.built_seq = self.state.built_seq.saturating_add(1);
        let target = &mut self.state.tiles[index as usize];
        target.occupancy = TileOccupancy::Road;
        target.def_id = Some(ROAD_BASIC_DEF_ID.to_string());
        target.level = 1;
        target.is_anchor = true;

        // 重算该格与四邻道路的 4-bit 邻接掩码，使用 BTreeSet 保持行主序确定性
        let mut affected_indices = BTreeSet::new();
        affected_indices.insert(index);
        for neighbor in cardinal_neighbors(coord) {
            if let Some(n_idx) = coord_to_index(neighbor) {
                if self.state.tiles[n_idx as usize].occupancy == TileOccupancy::Road {
                    affected_indices.insert(n_idx);
                }
            }
        }

        for &idx in &affected_indices {
            let mask = compute_road_mask(&self.state.tiles, idx);
            self.state.tiles[idx as usize].road_mask = mask;
        }

        self.state.state_seq = self.state.state_seq.saturating_add(1);
        self.state.replay_log.push(ReplayEntry {
            tick: self.state.tick,
            command_seq: command_id,
            command: original_cmd,
        });

        let dirty_tiles = affected_indices
            .into_iter()
            .map(|idx| self.state.tiles[idx as usize].clone())
            .collect();

        (
            CommandResult {
                ok: true,
                command_id,
                city_epoch: self.state.city_epoch,
                state_seq: self.state.state_seq,
                accepted_tiles: vec![index],
                rejected_tiles: Vec::new(),
                total_cost_cents: cost_cents,
                error: None,
            },
            dirty_tiles,
        )
    }
}

/// 将格网坐标转为行主序下标（y * 64 + x），越界返回 None
pub fn coord_to_index(coord: TileCoord) -> Option<u16> {
    if coord.x < 0
        || coord.y < 0
        || coord.x >= i32::from(MAP_WIDTH)
        || coord.y >= i32::from(MAP_HEIGHT)
    {
        return None;
    }
    Some((coord.y as u16) * MAP_WIDTH + (coord.x as u16))
}

/// 将行主序下标转为格网坐标
pub fn index_to_coord(index: u16) -> TileCoord {
    TileCoord {
        x: i32::from(index % MAP_WIDTH),
        y: i32::from(index / MAP_WIDTH),
    }
}

fn cardinal_neighbors(coord: TileCoord) -> [TileCoord; 4] {
    [
        TileCoord {
            x: coord.x,
            y: coord.y - 1,
        },
        TileCoord {
            x: coord.x + 1,
            y: coord.y,
        },
        TileCoord {
            x: coord.x,
            y: coord.y + 1,
        },
        TileCoord {
            x: coord.x - 1,
            y: coord.y,
        },
    ]
}

fn compute_road_mask(tiles: &[TileSnapshot], index: u16) -> u8 {
    let coord = index_to_coord(index);
    let mut mask = 0u8;
    let checks = [
        (
            TileCoord {
                x: coord.x,
                y: coord.y - 1,
            },
            ROAD_MASK_N,
        ),
        (
            TileCoord {
                x: coord.x + 1,
                y: coord.y,
            },
            ROAD_MASK_E,
        ),
        (
            TileCoord {
                x: coord.x,
                y: coord.y + 1,
            },
            ROAD_MASK_S,
        ),
        (
            TileCoord {
                x: coord.x - 1,
                y: coord.y,
            },
            ROAD_MASK_W,
        ),
    ];

    for (neighbor, bit) in checks {
        if let Some(n_idx) = coord_to_index(neighbor) {
            if tiles[n_idx as usize].occupancy == TileOccupancy::Road {
                mask |= bit;
            }
        }
    }
    mask
}

fn speed_code(speed: SimSpeed) -> u8 {
    match speed {
        SimSpeed::Paused => 0,
        SimSpeed::X1 => 1,
        SimSpeed::X2 => 2,
        SimSpeed::X4 => 3,
    }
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
    use super::*;
    use sim_protocol::types::BendDirection;

    fn test_seed() -> [u8; 32] {
        [7u8; 32]
    }

    #[test]
    fn embedded_buildings_catalog_has_16_entries_and_road_basic_cost() {
        let data = GameData::load_embedded().expect("应能解析嵌入的建筑数据");
        assert_eq!(data.catalog.buildings.len(), 16);
        let road = data
            .find_building(ROAD_BASIC_DEF_ID)
            .expect("必须存在 road_basic 定义");
        assert_eq!(road.cost_cents, 10_000);
        assert_eq!(data.game_data_hash.len(), 64);
    }

    #[test]
    fn single_road_placement_deducts_treasury_and_updates_neighbors() {
        let mut engine = SimEngine::new_with_seed(test_seed(), "city-test").unwrap();
        assert_eq!(engine.state().treasury_cents, 5_000_000);

        let cmd1 = SimCommand::PlaceRoadPath {
            start: TileCoord { x: 10, y: 10 },
            end: TileCoord { x: 10, y: 10 },
            bend: BendDirection::HorizontalFirst,
        };
        let (res1, dirty1) = engine.apply_command(cmd1.clone());
        assert!(res1.ok);
        assert_eq!(res1.accepted_tiles, vec![10 * 64 + 10]);
        assert_eq!(res1.total_cost_cents, 10_000);
        assert_eq!(engine.state().treasury_cents, 4_990_000);
        assert_eq!(dirty1.len(), 1);
        assert_eq!(dirty1[0].road_mask, 0);

        // 重复点击同一格应跳过且不再扣款
        let (res_dup, dirty_dup) = engine.apply_command(cmd1);
        assert!(res_dup.ok);
        assert!(res_dup.accepted_tiles.is_empty());
        assert_eq!(res_dup.rejected_tiles.len(), 1);
        assert_eq!(res_dup.rejected_tiles[0].reason, TileRejectReason::Occupied);
        assert_eq!(res_dup.total_cost_cents, 0);
        assert!(dirty_dup.is_empty());
        assert_eq!(engine.state().treasury_cents, 4_990_000);

        // 相邻东侧再铺一格，两格掩码应同时更新
        let cmd2 = SimCommand::PlaceRoadPath {
            start: TileCoord { x: 11, y: 10 },
            end: TileCoord { x: 11, y: 10 },
            bend: BendDirection::HorizontalFirst,
        };
        let (res2, dirty2) = engine.apply_command(cmd2);
        assert!(res2.ok);
        assert_eq!(engine.state().treasury_cents, 4_980_000);
        assert_eq!(dirty2.len(), 2);
        assert_eq!(
            engine.state().tiles[(10 * 64 + 10) as usize].road_mask,
            ROAD_MASK_E
        );
        assert_eq!(
            engine.state().tiles[(10 * 64 + 11) as usize].road_mask,
            ROAD_MASK_W
        );
    }

    #[test]
    fn drag_road_path_is_rejected_in_v0_0_0_1() {
        let mut engine = SimEngine::new_with_seed(test_seed(), "city-test").unwrap();
        let (res, dirty) = engine.apply_command(SimCommand::PlaceRoadPath {
            start: TileCoord { x: 1, y: 1 },
            end: TileCoord { x: 3, y: 1 },
            bend: BendDirection::HorizontalFirst,
        });
        assert!(!res.ok);
        assert!(dirty.is_empty());
        assert_eq!(
            res.error,
            Some(CommandErrorCode::UnsupportedInVersion {
                feature: "drag_road_path".to_string()
            })
        );
    }

    #[test]
    fn memory_serialization_roundtrip_and_deterministic_replay_match_hash() {
        let mut engine = SimEngine::new_with_seed(test_seed(), "city-roundtrip").unwrap();
        for (x, y) in [(5, 5), (6, 5), (6, 6)] {
            let _ = engine.apply_command(SimCommand::PlaceRoadPath {
                start: TileCoord { x, y },
                end: TileCoord { x, y },
                bend: BendDirection::HorizontalFirst,
            });
        }
        let original_hash = engine.compute_state_hash();

        // 内存序列化往返（D-T-29）
        let encoded = serde_json::to_vec(engine.state()).expect("序列化状态失败");
        let decoded: SimState = serde_json::from_slice(&encoded).expect("反序列化状态失败");
        let restored = SimEngine::from_state(decoded).expect("从状态恢复引擎失败");
        assert_eq!(restored.compute_state_hash(), original_hash);

        // 同种子同指令回放两次哈希严格一致（D-T-27）
        let replay = engine.export_replay().to_vec();
        let replayed =
            SimEngine::replay_from_seed(test_seed(), "city-roundtrip", &replay).expect("回放失败");
        assert_eq!(replayed.compute_state_hash(), original_hash);
    }
}
