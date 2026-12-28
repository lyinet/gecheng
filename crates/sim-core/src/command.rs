//! 批量建造、单体建筑放置与推土机拆除（tech-architecture §5.3）。
//!
//! 批量规则（T6、D-T-05）：
//! 1. 展开后最多 4,096 格，超出整条拒绝（`TooManyTiles`），什么都不改；
//! 2. 去重、按行主序规范排序，结果与拖拽方向无关；
//! 3. 冲突格（越界、地形不可建、已占用）跳过，记入 `rejected_tiles` 并附原因；
//! 4. 剩余合法格先算总价；资金不足整条拒绝；国库 ≤ 0 时付费建造一律 `Bankrupt`；
//! 5. 一次校验、一次扣款、原子生效；
//! 6. 拆除按实付造价的 30% 返还（向下取整），`total_cost_cents` 为负数；国库 ¥0 照常可拆。

use std::collections::{BTreeMap, BTreeSet};

use sim_protocol::types::{
    check_safe_u64, BendDirection, CommandErrorCode, CommandResult, RejectedTile, TerrainKind,
    TileCoord, TileOccupancy, TileRejectReason, TileSnapshot, ZoneKind,
};

use crate::finance;
use crate::growth;
use crate::map::{self, cardinal, coord_to_index, CARDINAL_ROAD_BITS};
use crate::SimEngine;

/// 批量指令展开后的最大格数（tech-architecture §5.3 批量规则 1）。
pub const MAX_BATCH_TILES: u32 = 4_096;
/// 本版道路定义 ID（`packages/game-data/buildings.json`）。
pub const ROAD_BASIC_DEF_ID: &str = "road_basic";

pub(crate) const POWER_LINE_DEF_ID: &str = "power_line";
const COAL_PLANT_DEF_ID: &str = "power_coal_s";
const WATER_TOWER_DEF_ID: &str = "water_tower_s";
const SMALL_PARK_DEF_ID: &str = "park_small";
pub(crate) const COMPUTE_CENTER_DEF_ID: &str = "ai_compute_center";
pub(crate) const AUTO_FACTORY_DEF_ID: &str = "ai_auto_factory";
pub(crate) const MS2_MASK: u8 = 1 << 1;
const MS3_MASK: u8 = 1 << 2;

pub(crate) fn is_placeable_building(def_id: &str) -> bool {
    matches!(
        def_id,
        COAL_PLANT_DEF_ID
            | WATER_TOWER_DEF_ID
            | SMALL_PARK_DEF_ID
            | COMPUTE_CENTER_DEF_ID
            | AUTO_FACTORY_DEF_ID
    )
}

#[derive(Clone, Copy)]
enum BatchPlacement {
    Road,
    PowerLine,
    Zone(ZoneKind),
}

/// 一条批量指令的中间展开结果。
struct Expansion {
    /// 全部展开坐标（去重后按 (y, x) 行主序）。
    coords: Vec<TileCoord>,
    /// 展开格数（路径拐点只计一次，用于 `TooManyTiles.count`）。
    raw_count: u32,
}

impl SimEngine {
    pub(crate) fn place_road_path(
        &mut self,
        command_id: u64,
        start: TileCoord,
        end: TileCoord,
        bend: BendDirection,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        self.place_batch(
            command_id,
            expand_path(start, end, bend),
            BatchPlacement::Road,
        )
    }

    pub(crate) fn place_power_line_path(
        &mut self,
        command_id: u64,
        start: TileCoord,
        end: TileCoord,
        bend: BendDirection,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        self.place_batch(
            command_id,
            expand_path(start, end, bend),
            BatchPlacement::PowerLine,
        )
    }

    pub(crate) fn place_zone_rect(
        &mut self,
        command_id: u64,
        zone: ZoneKind,
        start: TileCoord,
        end: TileCoord,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        self.place_batch(
            command_id,
            expand_rect(start, end),
            BatchPlacement::Zone(zone),
        )
    }

    /// 批量建造只对合法格计价；全被跳过时成功返回，不推进帧序号。
    fn place_batch(
        &mut self,
        command_id: u64,
        expansion: Expansion,
        placement: BatchPlacement,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let seq = self.state_seq();
        let epoch = self.city_epoch();
        if expansion.raw_count > MAX_BATCH_TILES {
            return (
                too_many(command_id, epoch, seq, expansion.raw_count),
                Vec::new(),
            );
        }
        let unit_cost = match placement {
            BatchPlacement::Road => self.building_cost(ROAD_BASIC_DEF_ID),
            BatchPlacement::PowerLine => self.building_cost(POWER_LINE_DEF_ID),
            BatchPlacement::Zone(_) => Ok(self.game_data().catalog.zone_cost_cents),
        };
        let unit_cents = match unit_cost {
            Ok(cost) => cost,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };
        let (accepted, rejected) = self.validate_sites(expansion.coords);
        if accepted.is_empty() {
            return self.finish_tiles(command_id, accepted, rejected, 0, false, false);
        }

        let count = accepted.len() as u32;
        let total_cost = match finance::multiply_cents(unit_cents, count) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };
        let next_treasury = match self.construction_balance(total_cost) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };

        let state = self.state_mut();
        state.treasury_cents = next_treasury;
        if !matches!(placement, BatchPlacement::Zone(_)) {
            state.built_seq = state.built_seq.saturating_add(u64::from(count));
        }
        for &idx in &accepted {
            let target = &mut state.tiles[idx as usize];
            match placement {
                BatchPlacement::Road => {
                    target.occupancy = TileOccupancy::Road;
                    target.def_id = Some(ROAD_BASIC_DEF_ID.to_string());
                    target.level = 1;
                    target.is_anchor = true;
                }
                BatchPlacement::PowerLine => {
                    target.occupancy = TileOccupancy::PowerLine;
                    target.def_id = Some(POWER_LINE_DEF_ID.to_string());
                    target.level = 1;
                    target.is_anchor = true;
                }
                BatchPlacement::Zone(zone) => {
                    target.occupancy = TileOccupancy::Zone;
                    target.zone = Some(zone);
                    target.def_id = None;
                    target.level = 0;
                    target.flags = 0;
                    target.building_id = None;
                    target.is_anchor = false;
                }
            }
        }
        // D-T-31：高压线为单格外观，不参与道路掩码。
        self.finish_tiles(
            command_id,
            accepted,
            rejected,
            total_cost,
            matches!(placement, BatchPlacement::Road),
            matches!(placement, BatchPlacement::Road | BatchPlacement::PowerLine),
        )
    }

    /// 单体建筑先校验全部占格，任一冲突都不扣款、不分配实体 ID。
    pub(crate) fn place_building(
        &mut self,
        command_id: u64,
        def_id: &str,
        anchor: TileCoord,
        rotation: u8,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let epoch = self.city_epoch();
        let seq = self.state_seq();
        let invalid = |message: &str| {
            error_result(
                command_id,
                epoch,
                seq,
                CommandErrorCode::InvalidArgument {
                    message: message.to_string(),
                },
            )
        };
        let Some(def) = self.game_data().find_building(def_id) else {
            return (invalid("未知建筑定义"), Vec::new());
        };
        if !is_placeable_building(def_id) {
            return (
                unsupported_result(command_id, epoch, seq, "place_building"),
                Vec::new(),
            );
        }
        let mask = self.state().milestone_mask;
        let locked = match def_id {
            COMPUTE_CENTER_DEF_ID if mask & MS2_MASK == 0 => {
                Some("算力中心尚未解锁，需达成里程碑 MS2")
            }
            AUTO_FACTORY_DEF_ID if mask & MS3_MASK == 0 => {
                Some("AI 自动化工厂尚未解锁，需达成里程碑 MS3")
            }
            _ => None,
        };
        if let Some(message) = locked {
            let mut result = invalid(message);
            result.rejected_tiles.push(rejected_tile(
                coord_to_index(anchor),
                anchor,
                TileRejectReason::Locked,
            ));
            return (result, Vec::new());
        }
        if rotation > 3 {
            return (invalid("rotation 必须在 0..=3 范围内"), Vec::new());
        }

        // 当前单体建筑均为正方形，四种朝向都从左上角向右下展开。
        let [width, height] = def.footprint;
        let end = TileCoord {
            x: anchor.x.saturating_add(i32::from(width) - 1),
            y: anchor.y.saturating_add(i32::from(height) - 1),
        };
        let (accepted, rejected) = self.validate_sites(expand_rect(anchor, end).coords);
        if !rejected.is_empty() {
            let mut result = invalid("建筑占地必须全部为空平地");
            result.rejected_tiles = rejected;
            return (result, Vec::new());
        }

        let cost = def.cost_cents;
        let next_treasury = match self.construction_balance(cost) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };
        // growth::provide_lv1 固定使用 index + 1。首次分配时才跳过整个区划 ID 段，
        // 即使还有区划尚未落成，也不得占用预留 ID。
        let id = self.state().next_entity_id.max(map::COUNT as u64 + 1);
        if check_safe_u64(id).is_err() {
            return (
                error_result(command_id, epoch, seq, CommandErrorCode::UnsafeIntegerRange),
                Vec::new(),
            );
        }
        let state = self.state_mut();
        state.treasury_cents = next_treasury;
        state.next_entity_id = id + 1;
        state.built_seq = state.built_seq.saturating_add(1);
        state.building_order.record(id);
        for &idx in &accepted {
            let target = &mut state.tiles[idx as usize];
            target.occupancy = TileOccupancy::Building;
            target.def_id = Some(def_id.to_string());
            target.level = 1;
            target.building_id = Some(id);
            target.is_anchor = idx == accepted[0];
            target.rotation = rotation;
        }
        self.finish_tiles(command_id, accepted, rejected, cost, false, true)
    }

    fn building_cost(&self, def_id: &str) -> Result<i64, CommandErrorCode> {
        self.game_data()
            .find_building(def_id)
            .map(|def| def.cost_cents)
            .ok_or_else(|| CommandErrorCode::InternalError {
                message: format!("缺少建筑定义 {def_id}"),
            })
    }

    fn construction_balance(&self, cost: i64) -> Result<i64, CommandErrorCode> {
        if self.is_bankrupt() {
            return Err(CommandErrorCode::Bankrupt);
        }
        finance::debit(self.state().treasury_cents, cost)
    }

    /// expand_path 和 expand_rect 已去重并按 (y, x) 排序，两个结果保留该顺序。
    fn validate_sites(&self, coords: Vec<TileCoord>) -> (Vec<u16>, Vec<RejectedTile>) {
        let mut accepted = Vec::new();
        let mut rejected = Vec::new();
        for coord in coords {
            let Some(index) = coord_to_index(coord) else {
                rejected.push(rejected_tile(None, coord, TileRejectReason::OutOfBounds));
                continue;
            };
            let tile = &self.state().tiles[index as usize];
            if tile.occupancy != TileOccupancy::Empty {
                rejected.push(rejected_tile(
                    Some(index),
                    coord,
                    TileRejectReason::Occupied,
                ));
            } else if tile.terrain != TerrainKind::Plain {
                rejected.push(rejected_tile(
                    Some(index),
                    coord,
                    TileRejectReason::InvalidTerrain,
                ));
            } else {
                accepted.push(index);
            }
        }
        (accepted, rejected)
    }

    /// 框选命中单体建筑任一格就拆除整座。区划和区划建筑不退款，仍同步人口和成长计时器。
    pub(crate) fn bulldoze_rect(
        &mut self,
        command_id: u64,
        start: TileCoord,
        end: TileCoord,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let seq = self.state_seq();
        let epoch = self.city_epoch();
        let expansion = expand_rect(start, end);
        if expansion.raw_count > MAX_BATCH_TILES {
            return (
                too_many(command_id, epoch, seq, expansion.raw_count),
                Vec::new(),
            );
        }

        let mut refund_counts = BTreeMap::new();
        let mut building_ids = BTreeSet::new();
        let mut facilities = Vec::new();
        let mut zones = Vec::new();
        let mut rejected = Vec::new();
        for coord in expansion.coords {
            let Some(index) = coord_to_index(coord) else {
                rejected.push(rejected_tile(None, coord, TileRejectReason::OutOfBounds));
                continue;
            };
            let tile = &self.state().tiles[index as usize];
            match (tile.occupancy, tile.def_id.as_deref()) {
                (TileOccupancy::Road, _) => {
                    *refund_counts.entry(ROAD_BASIC_DEF_ID).or_default() += 1;
                    facilities.push(index);
                }
                (TileOccupancy::PowerLine, _) => {
                    *refund_counts.entry(POWER_LINE_DEF_ID).or_default() += 1;
                    facilities.push(index);
                }
                (TileOccupancy::Building, Some(def_id)) if is_placeable_building(def_id) => {
                    let Some(id) = tile.building_id else {
                        let err = CommandErrorCode::InternalError {
                            message: format!("单体建筑 {def_id} 缺少 building_id"),
                        };
                        return (error_result(command_id, epoch, seq, err), Vec::new());
                    };
                    if building_ids.insert(id) {
                        *refund_counts.entry(def_id).or_default() += 1;
                    }
                }
                _ if growth::is_bulldozable(tile) => {
                    let residents = tile
                        .building_id
                        .and_then(|id| self.state().resident_by_building.get(&id).copied())
                        .map(i64::from)
                        .unwrap_or(0);
                    zones.push((index, residents));
                }
                _ => rejected.push(rejected_tile(
                    Some(index),
                    coord,
                    TileRejectReason::NothingToBulldoze,
                )),
            }
        }
        if !building_ids.is_empty() {
            // 一次扫描补齐框外占格，重复命中同一座建筑也只处理一次。
            for (index, tile) in self.state().tiles.iter().enumerate() {
                if tile.occupancy == TileOccupancy::Building
                    && tile.def_id.as_deref().is_some_and(is_placeable_building)
                    && tile
                        .building_id
                        .is_some_and(|id| building_ids.contains(&id))
                {
                    facilities.push(index as u16);
                }
            }
        }
        let refund = match self.demolition_refund(refund_counts) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };
        let state = self.state_mut();
        state.treasury_cents = match finance::credit(state.treasury_cents, refund) {
            Ok(v) => v,
            Err(err) => return (error_result(command_id, epoch, seq, err), Vec::new()),
        };

        for id in building_ids {
            state.building_order.by_id.remove(&id);
        }
        for &idx in &facilities {
            let target = &mut state.tiles[idx as usize];
            *target = TileSnapshot {
                terrain: target.terrain,
                ..map::empty_tile(idx)
            };
        }
        let facilities_changed = !facilities.is_empty();
        let mut changed = facilities;
        let mut removed_settled_building = false;
        for (idx, residents) in zones {
            let tile = &mut state.tiles[idx as usize];
            if let Some(id) = tile.building_id {
                state.building_order.by_id.remove(&id);
                state.resident_by_building.remove(&id);
                state.good_days_by_building.remove(&id);
                state.bad_days_by_building.remove(&id);
                state.recover_days_by_building.remove(&id);
                removed_settled_building = true;
            }
            let result = growth::clear_zone_tile(tile, residents);
            state.zone_timers.remove(&idx);
            let delta = i32::try_from(result.population_delta).unwrap_or(0);
            state.population = state.population.saturating_add(delta);
            changed.push(idx);
        }
        changed.sort_unstable();
        self.finish_tiles(
            command_id,
            changed,
            rejected,
            -refund,
            true,
            facilities_changed || removed_settled_building,
        )
    }

    /// 本版无折扣，实付单价即内嵌表造价。每个设施按实付的 30% 向下取整。
    fn demolition_refund(&self, counts: BTreeMap<&str, u32>) -> Result<i64, CommandErrorCode> {
        let mut refund = 0;
        for (def_id, count) in counts {
            let unit = finance::refund_cents(self.building_cost(def_id)?)?;
            refund = finance::credit(refund, finance::multiply_cents(unit, count)?)?;
        }
        Ok(refund)
    }

    /// 铺路和拆除刷新全部改动格及四邻道路。空操作不产生脏格，也不推进 state_seq。
    fn finish_tiles(
        &mut self,
        command_id: u64,
        accepted: Vec<u16>,
        rejected: Vec<RejectedTile>,
        total_cost_cents: i64,
        refresh_road_masks: bool,
        topology_dirty: bool,
    ) -> (CommandResult, Vec<TileSnapshot>) {
        let affected;
        let dirty_indices = if refresh_road_masks && !accepted.is_empty() {
            let tiles = &mut self.state_mut().tiles;
            affected = affected_with_neighbors(tiles, &accepted);
            for &idx in &affected {
                // 掩码描述四邻道路，刚拆空的格子也要写入，保持旧回放哈希一致。
                tiles[idx as usize].road_mask = compute_road_mask(tiles, idx);
            }
            &affected
        } else {
            &accepted
        };
        let dirty = dirty_indices
            .iter()
            .map(|&idx| self.state().tiles[idx as usize].clone())
            .collect();
        if !accepted.is_empty() {
            self.state_seq = self.state_seq.saturating_add(1);
            if topology_dirty {
                self.mark_network_topology_dirty();
            }
        }
        (
            CommandResult {
                ok: true,
                command_id,
                city_epoch: self.city_epoch(),
                state_seq: self.state_seq,
                accepted_tiles: accepted,
                rejected_tiles: rejected,
                total_cost_cents,
                error: None,
            },
            dirty,
        )
    }
}

/// 展开 L 型路径：`HorizontalFirst` 先横后竖，`VerticalFirst` 先竖后横。
///
/// 返回去重后的坐标（按 (y, x) 行主序）与路径格数；`i64` 距离计算避免 i32 溢出，
/// 超过 4,096 时只把格数返回给调用方做整条拒绝，不真正展开。
fn expand_path(start: TileCoord, end: TileCoord, bend: BendDirection) -> Expansion {
    let dx = i64::from(end.x) - i64::from(start.x);
    let dy = i64::from(end.y) - i64::from(start.y);
    let raw_count_i64 = dx.abs() + 1 + dy.abs();
    let raw_count = u32::try_from(raw_count_i64).unwrap_or(u32::MAX);
    if raw_count_i64 > i64::from(MAX_BATCH_TILES) {
        // 格数已超限，调用方直接整条拒绝；用空集合避免无意义展开
        return Expansion {
            coords: Vec::new(),
            raw_count,
        };
    }

    // 两段含端点，交点由集合去重。闭区间避免在 i32 边界跨过终点时溢出。
    let (row, column) = match bend {
        BendDirection::HorizontalFirst => (start.y, end.x),
        BendDirection::VerticalFirst => (end.y, start.x),
    };
    let mut set = BTreeSet::new();
    set.extend((start.x.min(end.x)..=start.x.max(end.x)).map(|x| (row, x)));
    set.extend((start.y.min(end.y)..=start.y.max(end.y)).map(|y| (y, column)));

    let coords: Vec<TileCoord> = set.into_iter().map(|(y, x)| TileCoord { x, y }).collect();
    Expansion { coords, raw_count }
}

/// 展开矩形：两角顺序任意，含两端，按 (y, x) 行主序。
fn expand_rect(start: TileCoord, end: TileCoord) -> Expansion {
    let min_x = i64::from(start.x.min(end.x));
    let max_x = i64::from(start.x.max(end.x));
    let min_y = i64::from(start.y.min(end.y));
    let max_y = i64::from(start.y.max(end.y));
    let width = max_x - min_x + 1;
    let height = max_y - min_y + 1;
    let area = width.saturating_mul(height);
    let raw_count = u32::try_from(area).unwrap_or(u32::MAX);
    if area > i64::from(MAX_BATCH_TILES) {
        return Expansion {
            coords: Vec::new(),
            raw_count,
        };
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
    Expansion { coords, raw_count }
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
