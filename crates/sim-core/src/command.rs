//! 单格铺路（0.0.0.1，P0-03，tech-architecture §5.3，sandbox：0.0.0.1 仅单格 `start == end`）。
//!
//! 语义分工（对应 `docs/ipc-v0.0.0.1.md` §3.1）：
//! - 越界 / 地形不可建 / 已占用：`ok: true`，`accepted_tiles: []`，在 `rejected_tiles` 记原因，零扣款。
//! - 国库 ≤ 0（`ipc-v0.0.0.1.md` 未单列，沿用 `sim-rules.md` §7.5「国库归零后不能再付费建造」）：
//!   指令级 `Bankrupt`。
//! - 国库 > 0 但不足以付单格造价：指令级 `InsufficientFunds`。
//! - 合法：扣 `road_basic.cost_cents`（取自编译期嵌入的数值表，代码不另写），更新本格与四邻 4-bit
//!   `road_mask`，`state_seq + 1`，写回放流。

use sim_protocol::types::{
    CommandErrorCode, CommandResult, RejectedTile, ReplayEntry, SimCommand, TileCoord,
    TileOccupancy, TileRejectReason, TileSnapshot,
};

use crate::finance;
use crate::map::{cardinal, coord_to_index, CARDINAL_ROAD_BITS};
use crate::SimEngine;

/// 本版道路定义 ID（`packages/game-data/buildings.json`）。
pub const ROAD_BASIC_DEF_ID: &str = "road_basic";

impl SimEngine {
    /// 执行单格铺路。`start != end` 的拖拽请求在 `apply_command` 层就被 `UnsupportedInVersion` 拦下。
    pub(crate) fn place_road_single(
        &mut self,
        command_id: u64,
        coord: TileCoord,
        original_cmd: SimCommand,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let snapshot_seq = self.state_seq();
        let epoch = self.city_epoch();

        // 1) 越界
        let Some(index) = coord_to_index(coord) else {
            return (
                reject_tile(
                    command_id,
                    epoch,
                    snapshot_seq,
                    None,
                    coord,
                    TileRejectReason::OutOfBounds,
                ),
                Vec::new(),
            );
        };

        // 2) 地形 / 占用
        let tile = &self.state().tiles[index as usize];
        if tile.occupancy != TileOccupancy::Empty {
            return (
                reject_tile(
                    command_id,
                    epoch,
                    snapshot_seq,
                    Some(index),
                    coord,
                    TileRejectReason::Occupied,
                ),
                Vec::new(),
            );
        }
        if !matches!(tile.terrain, sim_protocol::types::TerrainKind::Plain) {
            return (
                reject_tile(
                    command_id,
                    epoch,
                    snapshot_seq,
                    Some(index),
                    coord,
                    TileRejectReason::InvalidTerrain,
                ),
                Vec::new(),
            );
        }

        // 3) 造价与资金（造价取自数值表）
        let Some(road_def) = self.game_data().find_building(ROAD_BASIC_DEF_ID) else {
            return (
                error_result(
                    command_id,
                    epoch,
                    snapshot_seq,
                    CommandErrorCode::InternalError {
                        message: format!("缺少建筑定义 {ROAD_BASIC_DEF_ID}"),
                    },
                ),
                Vec::new(),
            );
        };
        let cost_cents = road_def.cost_cents;
        let treasury = self.state().treasury_cents;

        // 国库 ≤ 0：整条按破产拒绝（sim-rules §7.5）
        if treasury <= 0 {
            return (
                error_result(command_id, epoch, snapshot_seq, CommandErrorCode::Bankrupt),
                Vec::new(),
            );
        }
        // 付费建造：国库 > 0 但付不起单格造价
        let next_treasury = match finance::debit(treasury, cost_cents) {
            Ok(v) => v,
            Err(err) => {
                return (
                    error_result(command_id, epoch, snapshot_seq, err),
                    Vec::new(),
                )
            }
        };

        // 4) 原子生效
        self.state_seq = self.state_seq.saturating_add(1);
        let new_seq = self.state_seq;
        let state = self.state_mut();
        state.treasury_cents = next_treasury;
        state.built_seq = state.built_seq.saturating_add(1);
        let target = &mut state.tiles[index as usize];
        target.occupancy = TileOccupancy::Road;
        target.def_id = Some(ROAD_BASIC_DEF_ID.to_string());
        target.level = 1;
        target.is_anchor = true;

        // 5) 重算本格与四邻 4-bit 邻接掩码（按行主序稳定顺序）
        let mut affected: Vec<u16> = Vec::with_capacity(5);
        affected.push(index);
        for (neighbor, bit) in cardinal(coord).into_iter().zip(CARDINAL_ROAD_BITS) {
            let _ = bit;
            if let Some(n_idx) = coord_to_index(neighbor) {
                if state.tiles[n_idx as usize].occupancy == TileOccupancy::Road && n_idx != index {
                    affected.push(n_idx);
                }
            }
        }
        affected.sort_unstable();
        affected.dedup();

        for &idx in &affected {
            state.tiles[idx as usize].road_mask = compute_road_mask(&state.tiles, idx);
        }

        // 6) 写回放流
        state.replay_log.push(ReplayEntry {
            tick: state.tick,
            command_seq: command_id,
            command: original_cmd,
        });

        let dirty: Vec<TileSnapshot> = affected
            .iter()
            .map(|&idx| state.tiles[idx as usize].clone())
            .collect();

        (
            CommandResult {
                ok: true,
                command_id,
                city_epoch: epoch,
                state_seq: new_seq,
                accepted_tiles: vec![index],
                rejected_tiles: Vec::new(),
                total_cost_cents: cost_cents,
                error: None,
            },
            dirty,
        )
    }
}

/// 计算某格的道路 4-bit 邻接掩码（四邻均为道路时置位）。
pub fn compute_road_mask(tiles: &[TileSnapshot], index: u16) -> u8 {
    let Some(coord) = crate::map::index_to_coord(index) else {
        return 0;
    };
    let mut mask = 0u8;
    for (neighbor, bit) in cardinal(coord).into_iter().zip(CARDINAL_ROAD_BITS) {
        if let Some(n_idx) = coord_to_index(neighbor) {
            if tiles[n_idx as usize].occupancy == TileOccupancy::Road {
                mask |= bit;
            }
        }
    }
    mask
}

/// 构造单格拒绝结果：`ok: true`、零扣款、`state_seq` 不变。
pub(crate) fn reject_tile(
    command_id: u64,
    city_epoch: u32,
    state_seq: u64,
    index: Option<u16>,
    coord: TileCoord,
    reason: TileRejectReason,
) -> CommandResult {
    CommandResult {
        ok: true,
        command_id,
        city_epoch,
        state_seq,
        accepted_tiles: Vec::new(),
        rejected_tiles: vec![RejectedTile {
            index,
            coord,
            reason,
        }],
        total_cost_cents: 0,
        error: None,
    }
}

/// 构造指令级拒绝结果：`ok: false`、零扣款。
pub(crate) fn error_result(
    command_id: u64,
    city_epoch: u32,
    state_seq: u64,
    error: CommandErrorCode,
) -> CommandResult {
    CommandResult {
        ok: false,
        command_id,
        city_epoch,
        state_seq,
        accepted_tiles: Vec::new(),
        rejected_tiles: Vec::new(),
        total_cost_cents: 0,
        error: Some(error),
    }
}

/// 未在本版开放的命令统一返回 `UnsupportedInVersion { feature }`。
pub(crate) fn unsupported_result(
    command_id: u64,
    city_epoch: u32,
    state_seq: u64,
    feature: &str,
) -> CommandResult {
    error_result(
        command_id,
        city_epoch,
        state_seq,
        CommandErrorCode::UnsupportedInVersion {
            feature: feature.to_string(),
        },
    )
}
