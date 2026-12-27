//! 电网全图连通分量、缓存和整栋供电（sim-rules §3）。

use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sim_protocol::types::{
    BuildingPowerInspection, PowerInspection, TileOccupancy, TileSnapshot, POWER_OVERLAY_NONE,
    POWER_OVERLAY_POWERED, POWER_OVERLAY_SOURCE, POWER_OVERLAY_UNPOWERED, TILE_FLAG_CONSTRUCTING,
    TILE_FLAG_NO_POWER,
};

use crate::{
    game_data::{BuildingDef, GameData},
    map, SimEngine, SimState,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerGrid {
    pub total_supply: u32,
    pub total_demand: u32,
    /// 任一耗电建筑未获供电即告警，包括全城产能充足时的孤岛。
    pub has_outage: bool,
    /// 键为分量内最小的格下标。
    pub components: BTreeMap<u16, PowerComponent>,
    /// 键为 building_id，多格建筑只计一次。
    pub buildings: BTreeMap<u64, BuildingPower>,
    /// 行主序，含非导体格。
    pub tiles: Vec<TilePower>,
}

impl Default for PowerGrid {
    fn default() -> Self {
        Self {
            total_supply: 0,
            total_demand: 0,
            has_outage: false,
            components: BTreeMap::new(),
            buildings: BTreeMap::new(),
            tiles: vec![TilePower::default(); map::COUNT],
        }
    }
}

impl PowerGrid {
    /// 读档校验和 Tick 写回共用同一判定，只更新断电位。
    pub(crate) fn tile_flags(&self, tile: &TileSnapshot) -> u8 {
        if tile
            .building_id
            .and_then(|id| self.buildings.get(&id))
            .is_some_and(BuildingPower::is_unpowered_load)
        {
            tile.flags | TILE_FLAG_NO_POWER
        } else {
            tile.flags & !TILE_FLAG_NO_POWER
        }
    }

    /// 检查器按地块查询分量。非导体或越界下标返回 None。
    pub fn component_for_tile(&self, index: u16) -> Option<(u16, PowerComponent)> {
        let id = self.tiles.get(usize::from(index))?.component_id?;
        Some((id, *self.components.get(&id)?))
    }

    /// 新落成区划若会合并多个分量，等下一 Tick 的拓扑结果再确认其岗位。
    pub(crate) fn single_adjacent_component(&self, index: u16) -> Option<u16> {
        let mut ids = map::cardinal(map::index_to_coord(index))
            .into_iter()
            .filter_map(map::coord_to_index)
            .filter_map(|i| self.tiles[usize::from(i)].component_id);
        let id = ids.next()?;
        ids.all(|other| other == id).then_some(id)
    }

    pub(crate) fn inspect(
        &self,
        tile: &TileSnapshot,
        topology: &PowerTopology,
    ) -> Option<PowerInspection> {
        let (component_id, component) = self.component_for_tile(tile.index)?;
        let cached = &self.tiles[usize::from(tile.index)];
        // 指令已清空或替换选中格时，不把旧建筑的明细挂到新地块上。
        if !matches!(
            tile.occupancy,
            TileOccupancy::Building | TileOccupancy::Road | TileOccupancy::PowerLine
        ) || tile.building_id != cached.building_id
        {
            return None;
        }
        let building = cached.building_id.map(|building_id| {
            let b = &self.buildings[&building_id];
            BuildingPowerInspection {
                building_id,
                anchor_index: b.anchor_index,
                is_source: b.is_source,
                powered: b.powered,
                is_unpowered_load: b.is_unpowered_load(),
            }
        });
        let has_outage = component.allocated < component.demand;
        Some(PowerInspection {
            component_id,
            supply: component.supply,
            demand: component.demand,
            allocated: component.allocated,
            has_outage,
            is_island_outage: has_outage && !topology.source_components.contains(&component_id),
            building,
        })
    }

    pub(crate) fn overlay(&self) -> [u8; map::COUNT] {
        std::array::from_fn(|index| {
            let Some(id) = self.tiles[index].building_id else {
                return POWER_OVERLAY_NONE;
            };
            let building = &self.buildings[&id];
            if building.is_source {
                POWER_OVERLAY_SOURCE
            } else if building.demand == 0 {
                POWER_OVERLAY_NONE
            } else if building.is_unpowered_load() {
                POWER_OVERLAY_UNPOWERED
            } else {
                POWER_OVERLAY_POWERED
            }
        })
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerComponent {
    pub supply: u32,
    /// 全部申请量，含因短缺而停产的建筑。
    pub demand: u32,
    /// 实际分配量，整栋跳过时可能小于供需两者。
    pub allocated: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingPower {
    pub component_id: u16,
    /// 矩形建筑的左上角，即最小占格下标。
    pub anchor_index: u16,
    /// 由设施定义决定，拨款降到 0 时仍是源设施。
    pub is_source: bool,
    pub supply: u32,
    pub demand: u32,
    /// 用户须获全额供给，零需求建筑按分量是否有有效产能标记。
    pub powered: bool,
}

impl BuildingPower {
    /// 仅缺电的耗电用户需要断电标记。零需求设施所在分量可能没有产能。
    pub fn is_unpowered_load(&self) -> bool {
        self.demand > 0 && !self.powered
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TilePower {
    pub component_id: Option<u16>,
    /// 记录本次发布时的建筑归属，避免拆建指令让图层提前变化。
    pub building_id: Option<u64>,
    /// 建筑全部占格沿用整栋结果，道路和高压线看分量产能，非导体为 false。
    pub powered: bool,
}

/// 可复用的全图拓扑结果。容量和需求改变时不重新 BFS。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerTopology {
    pub component_ids: Vec<Option<u16>>,
    pub components: BTreeMap<u16, Vec<u16>>,
    pub source_components: BTreeSet<u16>,
}

impl Default for PowerTopology {
    fn default() -> Self {
        Self {
            component_ids: vec![None; map::COUNT],
            components: BTreeMap::new(),
            source_components: BTreeSet::new(),
        }
    }
}

impl PowerTopology {
    /// 空区划四邻是否接触含电站的分量。
    pub fn is_power_reachable(&self, index: u16) -> bool {
        map::cardinal(map::index_to_coord(index))
            .into_iter()
            .any(|neighbor| {
                let Some(neighbor_index) = map::coord_to_index(neighbor) else {
                    return false;
                };
                self.component_ids[usize::from(neighbor_index)]
                    .is_some_and(|id| self.source_components.contains(&id))
            })
    }
}

impl SimEngine {
    /// 评估当前电网，不推进 Tick、不发布帧或修改缓存。运行时缓存由 Tick 开头更新。
    pub fn power_grid(&self) -> PowerGrid {
        evaluate(self.state(), self.game_data())
    }
}

/// 评估当前电网，不推进 Tick、不发布帧或修改缓存。运行时缓存由 Tick 开头更新。
pub fn evaluate(state: &SimState, data: &GameData) -> PowerGrid {
    let topology = build_topology(state, data);
    evaluate_with_topology(state, data, &topology)
}

/// 只执行电网拓扑 BFS。
pub fn build_topology(state: &SimState, data: &GameData) -> PowerTopology {
    let conductors: Vec<_> = state
        .tiles
        .iter()
        .map(|tile| conductor(tile, data))
        .collect();
    let mut topology = PowerTopology::default();
    for members in connected_components(&conductors) {
        let id = members[0];
        for &index in &members {
            topology.component_ids[usize::from(index)] = Some(id);
        }
        if members
            .iter()
            .any(|&index| conductors[usize::from(index)].is_some_and(|def| def.power_delta > 0))
        {
            topology.source_components.insert(id);
        }
        topology.components.insert(id, members);
    }
    topology
}

/// 复用已有拓扑，只重做产能、需求和确定性切负荷。
pub fn evaluate_with_topology(
    state: &SimState,
    data: &GameData,
    topology: &PowerTopology,
) -> PowerGrid {
    let mut grid = PowerGrid::default();
    for (&id, members) in &topology.components {
        let component = allocate_component(state, data, members, id, &mut grid.buildings);
        grid.total_supply = grid.total_supply.saturating_add(component.supply);
        grid.total_demand = grid.total_demand.saturating_add(component.demand);
        grid.components.insert(id, component);
        for &index in members {
            let pos = usize::from(index);
            let building = state.tiles[pos]
                .building_id
                .and_then(|building_id| grid.buildings.get(&building_id));
            grid.tiles[pos] = TilePower {
                component_id: Some(id),
                building_id: state.tiles[pos].building_id,
                powered: building.map_or(component.supply > 0, |b| b.powered),
            };
        }
    }
    // 供需累计值同时饱和时，仍以实际未获供电的用户为准。
    grid.has_outage = grid
        .buildings
        .values()
        .any(BuildingPower::is_unpowered_load);
    grid
}

fn conductor<'a>(tile: &TileSnapshot, data: &'a GameData) -> Option<&'a BuildingDef> {
    match tile.occupancy {
        TileOccupancy::Road | TileOccupancy::PowerLine => {}
        TileOccupancy::Building
            if tile.building_id.is_some()
                && tile.level > 0
                && tile.flags & TILE_FLAG_CONSTRUCTING == 0 => {}
        _ => return None,
    }
    data.find_building(tile.def_id.as_deref()?)
        .filter(|def| def.conducts_power)
}

/// 按行主序选起点，成员列表兼作 BFS 队列。入队时标记，首格即最小下标。
fn connected_components(conductors: &[Option<&BuildingDef>]) -> Vec<Vec<u16>> {
    let mut pending: Vec<bool> = conductors.iter().map(Option::is_some).collect();
    let mut components = Vec::new();
    for start in 0..map::COUNT {
        if !pending[start] {
            continue;
        }
        pending[start] = false;
        let mut members = vec![start as u16];
        let mut head = 0;
        while head < members.len() {
            let coord = map::index_to_coord(members[head]);
            head += 1;
            for neighbor in map::cardinal(coord) {
                let Some(index) = map::coord_to_index(neighbor) else {
                    continue;
                };
                if pending[usize::from(index)] {
                    pending[usize::from(index)] = false;
                    members.push(index);
                }
            }
        }
        components.push(members);
    }
    components
}

fn allocate_component(
    state: &SimState,
    data: &GameData,
    members: &[u16],
    component_id: u16,
    buildings: &mut BTreeMap<u64, BuildingPower>,
) -> PowerComponent {
    let mut component = PowerComponent::default();
    let mut loads = Vec::new();
    for &index in members {
        let tile = &state.tiles[usize::from(index)];
        let Some(id) = tile.building_id else {
            continue;
        };
        let Some(def) = conductor(tile, data) else {
            continue;
        };
        // 分量按 ID 升序处理，首次遇到的占格绑定整栋，跨分量也只结算一次。
        let entry = match buildings.entry(id) {
            Entry::Vacant(entry) => entry,
            Entry::Occupied(mut entry) => {
                // BFS 可能从右侧或下侧进入多格建筑。
                let building = entry.get_mut();
                building.anchor_index = building.anchor_index.min(index);
                continue;
            }
        };
        let capacity =
            (i64::from(def.power_delta.max(0)) * i64::from(state.budget_power)).div_euclid(100);
        let supply = u32::try_from(capacity).unwrap_or(u32::MAX);
        let demand = def.power_delta.min(0).unsigned_abs();
        component.supply = component.supply.saturating_add(supply);
        component.demand = component.demand.saturating_add(demand);
        entry.insert(BuildingPower {
            component_id,
            anchor_index: index,
            is_source: def.power_delta > 0,
            supply,
            demand,
            powered: false,
        });
        let priority = match def.category.as_str() {
            "residential" => 0,
            "commercial" => 1,
            "industrial" => 2,
            "ai" => 3,
            _ => u8::MAX,
        };
        // 旧载荷没有逐栋序号，已有建筑并列在新建筑之前，按 ID 破同分。
        let built_seq = state.building_order.by_id.get(&id).copied().unwrap_or(0);
        loads.push((priority, built_seq, id));
    }

    loads.sort_by_cached_key(|&(priority, built_seq, id)| {
        let anchor_index = buildings[&id].anchor_index;
        (priority, built_seq, id, anchor_index)
    });
    for (_, _, id) in loads {
        let building = buildings.get_mut(&id).expect("本分量的建筑已按 ID 登记");
        if building.demand == 0 {
            building.powered = component.supply > 0;
        } else if building.demand <= component.supply - component.allocated {
            component.allocated = component.allocated.saturating_add(building.demand);
            building.powered = true;
        }
    }
    component
}
