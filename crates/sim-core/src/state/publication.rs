//! 暂停建拆、调整拨款或 K1 落成后，HUD 仍显示上次 K3 的结果。
//! 只记录求值输入，读档时用正常分配算法重算，不接受外部提供的分量或缓存索引。

use super::{BuildingOrder, SimEngine, SimState};
use crate::{map, power, preset_maps, save::validate_network, water};
use serde::{Deserialize, Serialize};
use sim_protocol::{TileOccupancy, TileSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PublishedNetwork {
    budget_power: u8,
    budget_water: u8,
    building_order: BuildingOrder,
    tiles: Vec<TileSnapshot>,
}

impl SimState {
    pub(crate) fn network_dirty(&self) -> bool {
        self.power_topology_dirty || self.power_capacity_dirty || self.water_dirty()
    }
}

fn participates(tile: &TileSnapshot) -> bool {
    matches!(
        tile.occupancy,
        TileOccupancy::Road | TileOccupancy::PowerLine | TileOccupancy::Building
    )
}

impl PublishedNetwork {
    pub(super) fn capture(state: &SimState) -> Self {
        Self {
            budget_power: state.budget_power,
            budget_water: state.budget_water,
            building_order: state.building_order.clone(),
            tiles: state
                .tiles
                .iter()
                .filter(|t| participates(t))
                .cloned()
                .collect(),
        }
    }
}

impl SimEngine {
    pub(crate) fn restore_publication(
        &mut self,
        saved: Option<PublishedNetwork>,
    ) -> Result<(), String> {
        if self.state.network_dirty() != saved.is_some() {
            return Err("水电脏标记与上次发布记录不符".into());
        }
        let Some(saved) = saved else { return Ok(()) };
        // 旧图允许包含刚拆除的建筑，必须独立校验占地和落成顺序。
        let mut prior = self.state.clone();
        prior.budget_power = saved.budget_power;
        prior.budget_water = saved.budget_water;
        prior.building_order = saved.building_order.clone();
        prior.tiles = preset_maps::generate(&prior.map_id)?;
        let mut previous = None;
        for tile in &saved.tiles {
            let i = usize::from(tile.index);
            if i >= map::COUNT || !participates(tile) || previous.is_some_and(|p| p >= i) {
                return Err("上次发布的水电地块不合法".into());
            }
            prior.tiles[i] = tile.clone();
            previous = Some(i);
        }
        validate_network(&prior, &self.game_data)?;
        let topology = power::build_topology(&prior, &self.game_data);
        let grid = power::evaluate_with_topology(&prior, &self.game_data, &topology);
        // 只改容量时下次 K3 会复用拓扑，不能让旧图改变未来分配。
        if !self.state.power_topology_dirty
            && (topology != self.power_topology
                || (!self.state.power_capacity_dirty && grid != self.power_grid_cache))
        {
            return Err("上次发布的电网与调度标记不符".into());
        }
        if let Some(current) = &mut self.water_grid_cache {
            let grid = water::evaluate(&prior, &self.game_data);
            if !self.state.water_dirty() && grid != *current {
                return Err("上次发布的水网与调度标记不符".into());
            }
            *current = grid;
        }
        self.power_topology = topology;
        self.power_grid_cache = grid;
        self.published_network = saved;
        Ok(())
    }
}
