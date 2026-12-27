//! 道路伴随供水（sim-rules §3）。纯计算供 K3 和只读查询共用。

use std::collections::BTreeMap;

use sim_protocol::types::{
    BuildingWaterInspection, TileOccupancy, TileSnapshot, WaterInspection, TILE_FLAG_NO_WATER,
    WATER_OVERLAY_NONE, WATER_OVERLAY_SOURCE, WATER_OVERLAY_UNWATERED, WATER_OVERLAY_WATERED,
};

use crate::{
    game_data::{BuildingDef, GameData},
    map, network, SimEngine, SimState,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaterGrid {
    pub water_supply: u32,
    /// 包含未接入任何路网的耗水建筑。
    pub water_demand: u32,
    pub water_outage: bool,
    /// 键为分量内最小的导体格下标。
    pub components: BTreeMap<u16, WaterComponent>,
    /// 键为 building_id，多格建筑只计一次。
    pub buildings: BTreeMap<u64, BuildingWater>,
    pub tiles: Vec<TileWater>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WaterComponent {
    /// 至少一座水塔直接邻路，拨款为零时仍有源。
    pub has_source: bool,
    pub supply: u32,
    pub demand: u32,
    pub allocated: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildingWater {
    /// 水塔属于导体分量，耗水终端绑定邻接道路的最小分量，其余建筑为 None。
    pub component_id: Option<u16>,
    pub anchor_index: u16,
    /// 水塔须直接邻路才能作为源。
    pub is_source: bool,
    pub supply: u32,
    pub demand: u32,
    pub watered: bool,
}

impl BuildingWater {
    pub fn is_unwatered_load(&self) -> bool {
        self.demand > 0 && !self.watered
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TileWater {
    pub component_id: Option<u16>,
    pub building_id: Option<u64>,
    pub watered: bool,
}

impl WaterGrid {
    /// 读档校验与 K3 写回只修改缺水位。施工格和零需求建筑都不属于缺水负荷。
    pub(crate) fn tile_flags(&self, tile: &TileSnapshot) -> u8 {
        if tile
            .building_id
            .and_then(|id| self.buildings.get(&id))
            .is_some_and(BuildingWater::is_unwatered_load)
        {
            tile.flags | TILE_FLAG_NO_WATER
        } else {
            tile.flags & !TILE_FLAG_NO_WATER
        }
    }

    /// 已发布水网中，只有道路具备分量且没有建筑 ID。不能用暂停时刚改过的地图推算旧分量。
    pub(crate) fn adjacent_road_components(&self, index: u16) -> impl Iterator<Item = u16> + '_ {
        map::cardinal(map::index_to_coord(index))
            .into_iter()
            .filter_map(map::coord_to_index)
            .map(|i| &self.tiles[usize::from(i)])
            .filter(|tile| tile.building_id.is_none())
            .filter_map(|tile| tile.component_id)
    }

    /// §5.2 只看四邻道路所在分量有无水源，拨款为零或分量满载也可开工。
    pub(crate) fn is_water_reachable(&self, index: u16) -> bool {
        self.adjacent_road_components(index)
            .any(|id| self.components[&id].has_source)
    }

    /// 道路和水塔查导体分量，终端的全部占格查整栋绑定的分量。
    pub fn component_for_tile(&self, index: u16) -> Option<(u16, WaterComponent)> {
        let id = self.tiles.get(usize::from(index))?.component_id?;
        Some((id, *self.components.get(&id)?))
    }

    pub(crate) fn inspect(&self, tile: &TileSnapshot) -> Option<WaterInspection> {
        let (component_id, component) = self.component_for_tile(tile.index)?;
        let cached = &self.tiles[usize::from(tile.index)];
        // 暂停编辑期间，已拆除或替换的格子不能继承原建筑的供水明细。
        if !matches!(
            tile.occupancy,
            TileOccupancy::Building | TileOccupancy::Road
        ) || tile.building_id != cached.building_id
        {
            return None;
        }
        let building = cached.building_id.map(|building_id| {
            let b = &self.buildings[&building_id];
            BuildingWaterInspection {
                building_id,
                anchor_index: b.anchor_index,
                is_source: b.is_source,
                watered: b.watered,
                is_unwatered_load: b.is_unwatered_load(),
            }
        });
        let has_outage = component.allocated < component.demand;
        Some(WaterInspection {
            component_id,
            supply: component.supply,
            demand: component.demand,
            allocated: component.allocated,
            has_outage,
            is_island_outage: has_outage && !component.has_source,
            building,
        })
    }

    /// 同一 overlay_rev 的格值只取自已发布网格，暂停编辑不提前改变图层。
    pub(crate) fn overlay(&self) -> [u8; map::COUNT] {
        std::array::from_fn(|index| {
            let tile = &self.tiles[index];
            // 脱离道路的需水建筑仍计入全城告警，但不属于图层中的任何分量。
            let (Some(_), Some(id)) = (tile.component_id, tile.building_id) else {
                return WATER_OVERLAY_NONE;
            };
            let building = &self.buildings[&id];
            if building.is_source {
                WATER_OVERLAY_SOURCE
            } else if building.demand == 0 {
                WATER_OVERLAY_NONE
            } else if building.is_unwatered_load() {
                WATER_OVERLAY_UNWATERED
            } else {
                WATER_OVERLAY_WATERED
            }
        })
    }
}

impl SimEngine {
    /// 评估当前水网，不推进 Tick、不发布帧或修改缓存。
    pub fn water_grid(&self) -> WaterGrid {
        evaluate(self.state(), self.game_data())
    }
}

pub fn evaluate(state: &SimState, data: &GameData) -> WaterGrid {
    let defs: Vec<_> = state
        .tiles
        .iter()
        .map(|tile| network::tile_definition(tile, data))
        .collect();
    let mut grid = WaterGrid {
        water_supply: 0,
        water_demand: 0,
        water_outage: false,
        components: BTreeMap::new(),
        buildings: BTreeMap::new(),
        tiles: vec![TileWater::default(); map::COUNT],
    };

    // 只有道路和水塔导水。相邻水塔也能传导，是否产水另按每座塔的邻路情况判定。
    let conductors = defs
        .iter()
        .map(|def| def.is_some_and(|d| d.conducts_water))
        .collect();
    for members in network::connected_components(conductors) {
        let id = members[0];
        grid.components.insert(id, WaterComponent::default());
        for index in members {
            grid.tiles[usize::from(index)].component_id = Some(id);
        }
    }

    register_buildings(state, &defs, &mut grid);
    allocate(state, &defs, &mut grid);
    for tile in &mut grid.tiles {
        if let Some(id) = tile.building_id {
            let building = &grid.buildings[&id];
            tile.component_id = building.component_id;
            tile.watered = building.watered;
        } else if let Some(id) = tile.component_id {
            tile.watered = grid.components[&id].supply > 0;
        }
    }
    grid
}

/// 先合并全部占格接触的道路，绑定完成后再统计供需，终端不会参与 BFS。
fn register_buildings(state: &SimState, defs: &[Option<&BuildingDef>], grid: &mut WaterGrid) {
    for (index, (tile, def)) in state.tiles.iter().zip(defs).enumerate() {
        let (Some(id), Some(def)) = (tile.building_id, def) else {
            continue;
        };
        grid.tiles[index].building_id = Some(id);
        let building = grid.buildings.entry(id).or_insert(BuildingWater {
            component_id: grid.tiles[index].component_id,
            anchor_index: index as u16,
            is_source: false,
            supply: 0,
            demand: def.water_delta.min(0).unsigned_abs(),
            watered: false,
        });
        // 电站、公园等零需求设施保留整栋记录，但不作为终端挂靠道路。
        if def.water_delta == 0 {
            continue;
        }
        let roads = map::cardinal(map::index_to_coord(index as u16))
            .into_iter()
            .filter_map(map::coord_to_index)
            .map(usize::from)
            .filter(|&i| state.tiles[i].occupancy == TileOccupancy::Road)
            .filter_map(|i| grid.tiles[i].component_id);
        if let Some(road_id) = roads.min() {
            building.component_id =
                Some(building.component_id.map_or(road_id, |id| id.min(road_id)));
            if def.water_delta > 0 {
                building.is_source = true;
                building.supply = network::scaled_capacity(def.water_delta, state.budget_water);
            }
        }
    }
}

fn allocate(state: &SimState, defs: &[Option<&BuildingDef>], grid: &mut WaterGrid) {
    let mut loads = Vec::new();
    for (&id, building) in &grid.buildings {
        grid.water_demand = grid.water_demand.saturating_add(building.demand);
        let Some(component_id) = building.component_id else {
            continue;
        };
        let component = grid
            .components
            .get_mut(&component_id)
            .expect("已登记的水网分量");
        component.has_source |= building.is_source;
        component.supply = component.supply.saturating_add(building.supply);
        component.demand = component.demand.saturating_add(building.demand);
        grid.water_supply = grid.water_supply.saturating_add(building.supply);
        let def = defs[usize::from(building.anchor_index)].expect("已登记的建筑定义");
        loads.push((component_id, network::load_order(state, def, id)));
    }

    loads.sort_unstable();
    for (component_id, (_, _, id)) in loads {
        let component = grid
            .components
            .get_mut(&component_id)
            .expect("已登记的水网分量");
        let building = grid.buildings.get_mut(&id).expect("已登记的建筑");
        if building.demand == 0 {
            building.watered = component.supply > 0;
        } else if building.demand <= component.supply - component.allocated {
            component.allocated += building.demand;
            building.watered = true;
        }
    }
    grid.water_outage = grid
        .buildings
        .values()
        .any(BuildingWater::is_unwatered_load);
}
