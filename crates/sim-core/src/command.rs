//! 批量铺路与推土机拆除（0.0.0.2，P0-04 / P0-05，tech-architecture §5.3）。
//!
//! 批量规则（T6、D-T-05）：
//! 1. 展开后最多 4,096 格，超出整条拒绝（`TooManyTiles`），什么都不改；
//! 2. 去重、按行主序规范排序，结果与拖拽方向无关；
//! 3. 冲突格（越界、地形不可建、已占用）跳过，记入 `rejected_tiles` 并附原因；
//! 4. 剩余合法格先算总价；资金不足整条拒绝；国库 ≤ 0 时付费建造一律 `Bankrupt`；
//! 5. 一次校验、一次扣款、原子生效；
//! 6. 拆除按实付造价的 30% 返还（向下取整），`total_cost_cents` 为负数；国库 ¥0 照常可拆。

use std::collections::BTreeSet;

use sim_protocol::types::{
    BendDirection, CommandErrorCode, CommandResult, RejectedTile, SimCommand, TileCoord,
    TileOccupancy, TileRejectReason, TileSnapshot, ZoneKind,
};

use crate::finance;
use crate::growth;
use crate::map::{cardinal, coord_to_index, CARDINAL_ROAD_BITS};
use crate::SimEngine;

/// 批量指令展开后的最大格数（tech-architecture §5.3 批量规则 1）。
pub const MAX_BATCH_TILES: u32 = 4_096;
/// 本版道路定义 ID（`packages/game-data/buildings.json`）。
pub const ROAD_BASIC_DEF_ID: &str = "road_basic";
/// 本版开放的区划类型：只放开住宅（0.0.0.3），商业/工业留到 0.0.1.0。
pub const OPEN_ZONE: ZoneKind = ZoneKind::Residential;

/// 一条批量指令的中间展开结果。
struct Expansion {
    /// 全部展开坐标（去重后按 (y, x) 行主序）。
    coords: Vec<TileCoord>,
    /// 展开格数（去重前，用于 `TooManyTiles.count`）。
    raw_count: u32,
}

impl SimEngine {
    /// 执行 `PlaceRoadPath`：按 `bend` 展开直线或 L 型路，一次校验、一次扣款、原子生效。
    pub(crate) fn place_road_path(
        &mut self,
        command_id: u64,
        start: TileCoord,
        end: TileCoord,
        bend: BendDirection,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let seq = self.state_seq();
        let epoch = self.city_epoch();

        let expansion = match expand_path(start, end, bend) {
            Ok(exp) if exp.raw_count > MAX_BATCH_TILES => {
                return (too_many(command_id, epoch, seq, exp.raw_count), Vec::new())
            }
            Ok(exp) => exp,
            Err(()) => {
                return (
                    too_many(command_id, epoch, seq, MAX_BATCH_TILES + 1),
                    Vec::new(),
                )
            }
        };

        let Some(road_def) = self.game_data().find_building(ROAD_BASIC_DEF_ID) else {
            return (
                error_result(
                    command_id,
                    epoch,
                    seq,
                    CommandErrorCode::InternalError {
                        message: format!("缺少建筑定义 {ROAD_BASIC_DEF_ID}"),
                    },
                ),
                Vec::new(),
            );
        };
        let unit_cents = road_def.cost_cents;

        let mut accepted: Vec<u16> = Vec::new();
        let mut rejected: Vec<RejectedTile> = Vec::new();
        for coord in &expansion.coords {
            let Some(index) = coord_to_index(*coord) else {
                rejected.push(rejected_tile(None, *coord, TileRejectReason::OutOfBounds));
                continue;
            };
            let tile = &self.state().tiles[index as usize];
            if tile.occupancy != TileOccupancy::Empty {
                rejected.push(rejected_tile(
                    Some(index),
                    *coord,
                    TileRejectReason::Occupied,
                ));
            } else if !matches!(tile.terrain, sim_protocol::types::TerrainKind::Plain) {
                rejected.push(rejected_tile(
                    Some(index),
                    *coord,
                    TileRejectReason::InvalidTerrain,
                ));
            } else {
                accepted.push(index);
            }
        }
        rejected.sort_by_key(|r| (r.coord.y, r.coord.x, r.index));
        accepted.sort_unstable();
        accepted.dedup();

        if accepted.is_empty() {
            return (
                CommandResult {
                    ok: true,
                    command_id,
                    city_epoch: epoch,
                    state_seq: seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: rejected,
                    total_cost_cents: 0,
                    error: None,
                },
                Vec::new(),
            );
        }

        let count = u32::try_from(accepted.len()).unwrap_or(u32::MAX);
        let total_cost = match finance::multiply_cents(unit_cents, count) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };

        // 国库 ≤ 0：付费建造一律破产拒绝（sim-rules §7.5）
        let treasury = self.state().treasury_cents;
        if treasury <= 0 {
            return (
                error_result(command_id, epoch, seq, CommandErrorCode::Bankrupt),
                Vec::new(),
            );
        }
        let next_treasury = match finance::debit(treasury, total_cost) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };

        // 原子生效：铺路、分配序号、更新本格与四邻掩码
        let state = self.state_mut();
        state.treasury_cents = next_treasury;
        state.built_seq = state.built_seq.saturating_add(accepted.len() as u64);
        for &idx in &accepted {
            let target = &mut state.tiles[idx as usize];
            target.occupancy = TileOccupancy::Road;
            target.def_id = Some(ROAD_BASIC_DEF_ID.to_string());
            target.level = 1;
            target.is_anchor = true;
        }

        let affected = affected_with_neighbors(&state.tiles, &accepted);
        for &idx in &affected {
            state.tiles[idx as usize].road_mask = compute_road_mask(&state.tiles, idx);
        }
        let dirty: Vec<TileSnapshot> = affected
            .iter()
            .map(|&idx| state.tiles[idx as usize].clone())
            .collect();
        let new_seq = self.state_seq.saturating_add(1);
        self.state_seq = new_seq;

        (
            CommandResult {
                ok: true,
                command_id,
                city_epoch: epoch,
                state_seq: new_seq,
                accepted_tiles: accepted,
                rejected_tiles: rejected,
                total_cost_cents: total_cost,
                error: None,
            },
            dirty,
        )
    }

    /// 执行 `PlaceZoneRect`：只放开住宅（`OPEN_ZONE`），批量规则同道路。
    ///
    /// 商业/工业 → `UnsupportedInVersion { feature: place_zone_commercial / place_zone_industrial }`。
    /// 合法格按 `zone_cost_cents`（5000 分/格）一次校验、一次扣款，冲突格进 `rejected_tiles`。
    pub(crate) fn place_zone_rect(
        &mut self,
        command_id: u64,
        zone: ZoneKind,
        start: TileCoord,
        end: TileCoord,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let seq = self.state_seq();
        let epoch = self.city_epoch();

        if zone != OPEN_ZONE {
            let feature = match zone {
                ZoneKind::Residential => "place_zone_residential",
                ZoneKind::Commercial => "place_zone_commercial",
                ZoneKind::Industrial => "place_zone_industrial",
            };
            return (
                unsupported_result(command_id, epoch, seq, feature),
                Vec::new(),
            );
        }

        let expansion = match expand_rect(start, end) {
            Ok(exp) if exp.raw_count > MAX_BATCH_TILES => {
                return (too_many(command_id, epoch, seq, exp.raw_count), Vec::new())
            }
            Ok(exp) => exp,
            Err(()) => {
                return (
                    too_many(command_id, epoch, seq, MAX_BATCH_TILES + 1),
                    Vec::new(),
                )
            }
        };

        let unit_cents = self.game_data().catalog.zone_cost_cents;

        let mut accepted: Vec<u16> = Vec::new();
        let mut rejected: Vec<RejectedTile> = Vec::new();
        for coord in &expansion.coords {
            let Some(index) = coord_to_index(*coord) else {
                rejected.push(rejected_tile(None, *coord, TileRejectReason::OutOfBounds));
                continue;
            };
            let tile = &self.state().tiles[index as usize];
            if tile.occupancy != TileOccupancy::Empty {
                // 已有道路 / 已有区划 / 建筑 → 已占用，跳过不收费
                rejected.push(rejected_tile(
                    Some(index),
                    *coord,
                    TileRejectReason::Occupied,
                ));
            } else if !matches!(tile.terrain, sim_protocol::types::TerrainKind::Plain) {
                rejected.push(rejected_tile(
                    Some(index),
                    *coord,
                    TileRejectReason::InvalidTerrain,
                ));
            } else {
                accepted.push(index);
            }
        }
        rejected.sort_by_key(|r| (r.coord.y, r.coord.x, r.index));
        accepted.sort_unstable();
        accepted.dedup();

        if accepted.is_empty() {
            return (
                CommandResult {
                    ok: true,
                    command_id,
                    city_epoch: epoch,
                    state_seq: seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: rejected,
                    total_cost_cents: 0,
                    error: None,
                },
                Vec::new(),
            );
        }

        let count = u32::try_from(accepted.len()).unwrap_or(u32::MAX);
        let total_cost = match finance::multiply_cents(unit_cents, count) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };

        let treasury = self.state().treasury_cents;
        if treasury <= 0 {
            return (
                error_result(command_id, epoch, seq, CommandErrorCode::Bankrupt),
                Vec::new(),
            );
        }
        let next_treasury = match finance::debit(treasury, total_cost) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };

        let state = self.state_mut();
        state.treasury_cents = next_treasury;
        for &idx in &accepted {
            let target = &mut state.tiles[idx as usize];
            target.occupancy = TileOccupancy::Zone;
            target.zone = Some(zone);
            target.def_id = None;
            target.level = 0;
            target.flags = 0;
            target.building_id = None;
            target.is_anchor = false;
        }

        let dirty: Vec<TileSnapshot> = accepted
            .iter()
            .map(|&idx| state.tiles[idx as usize].clone())
            .collect();
        let new_seq = self.state_seq.saturating_add(1);
        self.state_seq = new_seq;

        (
            CommandResult {
                ok: true,
                command_id,
                city_epoch: epoch,
                state_seq: new_seq,
                accepted_tiles: accepted,
                rejected_tiles: rejected,
                total_cost_cents: total_cost,
                error: None,
            },
            dirty,
        )
    }

    /// 执行 `BulldozeRect`：拆道路、区划、区划建筑。
    ///
    /// - 道路：按实付造价 30% 返还，计入负的 `total_cost_cents`；
    /// - 区划（空区划 / 施工中 / 已落成住宅）：一律清成空地，不退区划费；已落成住宅人口 −10。
    pub(crate) fn bulldoze_rect(
        &mut self,
        command_id: u64,
        start: TileCoord,
        end: TileCoord,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let seq = self.state_seq();
        let epoch = self.city_epoch();

        let expansion = match expand_rect(start, end) {
            Ok(exp) if exp.raw_count > MAX_BATCH_TILES => {
                return (too_many(command_id, epoch, seq, exp.raw_count), Vec::new())
            }
            Ok(exp) => exp,
            Err(()) => {
                return (
                    too_many(command_id, epoch, seq, MAX_BATCH_TILES + 1),
                    Vec::new(),
                )
            }
        };

        let unit_cents = self
            .game_data()
            .find_building(ROAD_BASIC_DEF_ID)
            .map(|d| d.cost_cents)
            .unwrap_or(0);

        let mut roads: Vec<u16> = Vec::new();
        let mut zones: Vec<u16> = Vec::new();
        let mut rejected: Vec<RejectedTile> = Vec::new();
        for coord in &expansion.coords {
            let Some(index) = coord_to_index(*coord) else {
                rejected.push(rejected_tile(None, *coord, TileRejectReason::OutOfBounds));
                continue;
            };
            let tile = &self.state().tiles[index as usize];
            if tile.occupancy == TileOccupancy::Road {
                roads.push(index);
            } else if growth::is_bulldozable(tile) {
                zones.push(index);
            } else {
                rejected.push(rejected_tile(
                    Some(index),
                    *coord,
                    TileRejectReason::NothingToBulldoze,
                ));
            }
        }
        rejected.sort_by_key(|r| (r.coord.y, r.coord.x, r.index));
        roads.sort_unstable();
        roads.dedup();
        zones.sort_unstable();
        zones.dedup();

        if roads.is_empty() && zones.is_empty() {
            return (
                CommandResult {
                    ok: true,
                    command_id,
                    city_epoch: epoch,
                    state_seq: seq,
                    accepted_tiles: Vec::new(),
                    rejected_tiles: rejected,
                    total_cost_cents: 0,
                    error: None,
                },
                Vec::new(),
            );
        }

        // 只有道路返还实付造价 30%；区划/建筑不返还
        let road_count = u32::try_from(roads.len()).unwrap_or(u32::MAX);
        let paid_total = match finance::multiply_cents(unit_cents, road_count) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };
        let refund = match finance::refund_cents(paid_total) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };
        let Some(total_cost) = refund.checked_neg() else {
            return (
                error_result(command_id, epoch, seq, CommandErrorCode::IntegerOverflow),
                Vec::new(),
            );
        };

        let state = self.state_mut();
        state.treasury_cents = match finance::credit(state.treasury_cents, refund) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };

        let mut population_delta: i64 = 0;
        for &idx in &roads {
            let target = &mut state.tiles[idx as usize];
            target.occupancy = TileOccupancy::Empty;
            target.def_id = None;
            target.level = 0;
            target.is_anchor = false;
            target.road_mask = 0;
            target.zone = None;
            target.flags = 0;
        }
        for &idx in &zones {
            let target = &mut state.tiles[idx as usize];
            let result = growth::clear_zone_tile(target);
            population_delta += result.population_delta;
            state.res_timers.remove(&idx);
            let delta = i32::try_from(result.population_delta).unwrap_or(0);
            state.population = state.population.saturating_add(delta);
        }
        let _ = population_delta;

        let mut changed: Vec<u16> = roads.iter().copied().chain(zones.iter().copied()).collect();
        changed.sort_unstable();
        let affected = affected_with_neighbors(&state.tiles, &changed);
        for &idx in &affected {
            state.tiles[idx as usize].road_mask = compute_road_mask(&state.tiles, idx);
        }
        let dirty: Vec<TileSnapshot> = affected
            .iter()
            .map(|&idx| state.tiles[idx as usize].clone())
            .collect();
        let new_seq = self.state_seq.saturating_add(1);
        self.state_seq = new_seq;

        (
            CommandResult {
                ok: true,
                command_id,
                city_epoch: epoch,
                state_seq: new_seq,
                accepted_tiles: changed,
                rejected_tiles: rejected,
                total_cost_cents: total_cost,
                error: None,
            },
            dirty,
        )
    }
}

/// 展开 L 型铺路：`HorizontalFirst` 先横后竖，`VerticalFirst` 先竖后横。
///
/// 返回去重后的坐标（按 (y, x) 行主序）与去重前格数；`i64` 距离计算避免 i32 溢出，
/// 超过 4,096 时只把格数返回给调用方做整条拒绝，不真正展开。
fn expand_path(start: TileCoord, end: TileCoord, bend: BendDirection) -> Result<Expansion, ()> {
    let dx = i64::from(end.x) - i64::from(start.x);
    let dy = i64::from(end.y) - i64::from(start.y);
    let raw_count_i64 = dx.abs() + 1 + dy.abs();
    let raw_count = u32::try_from(raw_count_i64).unwrap_or(u32::MAX);
    if raw_count_i64 > i64::from(MAX_BATCH_TILES) {
        // 格数已超限，调用方直接整条拒绝；用空集合避免无意义展开
        return Ok(Expansion {
            coords: Vec::new(),
            raw_count,
        });
    }

    let mut set: BTreeSet<(i32, i32)> = BTreeSet::new();
    match bend {
        BendDirection::HorizontalFirst => {
            // 横段 (start.x..=end.x, start.y)，竖段 (end.x, start.y+dir ..= end.y)
            let step_x = sign(dx);
            let mut x = start.x;
            loop {
                set.insert((start.y, x));
                if x == end.x {
                    break;
                }
                x += step_x;
            }
            let step_y = sign(dy);
            let mut y = start.y + step_y;
            while (step_y > 0 && y <= end.y) || (step_y < 0 && y >= end.y) {
                set.insert((y, end.x));
                y += step_y;
            }
        }
        BendDirection::VerticalFirst => {
            let step_y = sign(dy);
            let mut y = start.y;
            loop {
                set.insert((y, start.x));
                if y == end.y {
                    break;
                }
                y += step_y;
            }
            let step_x = sign(dx);
            let mut x = start.x + step_x;
            while (step_x > 0 && x <= end.x) || (step_x < 0 && x >= end.x) {
                set.insert((end.y, x));
                x += step_x;
            }
        }
    }

    let coords: Vec<TileCoord> = set.into_iter().map(|(y, x)| TileCoord { x, y }).collect();
    Ok(Expansion { coords, raw_count })
}

/// 展开矩形：两角顺序任意，含两端，按 (y, x) 行主序。
fn expand_rect(start: TileCoord, end: TileCoord) -> Result<Expansion, ()> {
    let min_x = i64::from(start.x.min(end.x));
    let max_x = i64::from(start.x.max(end.x));
    let min_y = i64::from(start.y.min(end.y));
    let max_y = i64::from(start.y.max(end.y));
    let width = max_x - min_x + 1;
    let height = max_y - min_y + 1;
    let area = width.saturating_mul(height);
    let raw_count = u32::try_from(area).unwrap_or(u32::MAX);
    if area > i64::from(MAX_BATCH_TILES) {
        return Ok(Expansion {
            coords: Vec::new(),
            raw_count,
        });
    }

    let mut coords = Vec::with_capacity((width * height) as usize);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            coords.push(TileCoord {
                x: x as i32,
                y: y as i32,
            });
        }
    }
    Ok(Expansion { coords, raw_count })
}

/// 计算某格的道路 4-bit 邻接掩码（四邻均为道路时置位）。
pub fn compute_road_mask(tiles: &[TileSnapshot], index: u16) -> u8 {
    let coord = crate::map::index_to_coord(index);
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

/// 受影响格集合：本次改变的格 + 其四邻中仍是道路的格（掩码要一起更新），按行主序。
fn affected_with_neighbors(tiles: &[TileSnapshot], changed: &[u16]) -> Vec<u16> {
    let mut affected: BTreeSet<u16> = BTreeSet::new();
    for &idx in changed {
        affected.insert(idx);
        for neighbor in cardinal(crate::map::index_to_coord(idx)) {
            if let Some(n_idx) = coord_to_index(neighbor) {
                if tiles[n_idx as usize].occupancy == TileOccupancy::Road {
                    affected.insert(n_idx);
                }
            }
        }
    }
    affected.into_iter().collect()
}

fn sign(value: i64) -> i32 {
    if value > 0 {
        1
    } else if value < 0 {
        -1
    } else {
        0
    }
}

fn rejected_tile(index: Option<u16>, coord: TileCoord, reason: TileRejectReason) -> RejectedTile {
    RejectedTile {
        index,
        coord,
        reason,
    }
}

/// 构造 `TooManyTiles` 整条拒绝结果：不改状态、不产脏地块。
pub(crate) fn too_many(
    command_id: u64,
    city_epoch: u32,
    state_seq: u64,
    count: u32,
) -> CommandResult {
    error_result(
        command_id,
        city_epoch,
        state_seq,
        CommandErrorCode::TooManyTiles {
            count,
            max: MAX_BATCH_TILES,
        },
    )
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

/// 静默使用的导入：`SimCommand` 仅用于签名对照，避免未使用告警。
pub(crate) type _SimCommandAlias = SimCommand;
