//! 条件预警（sim-rules §15）。从已发布的状态按需导出，不入档、不入哈希。

use crate::{demand, network::tile_definition, state::completed_residence, SimEngine};
use sim_protocol::types::{
    PowerInspection, TileOccupancy, TileSnapshot, TILE_FLAG_ABANDONED, TILE_FLAG_NO_POWER,
    TILE_FLAG_NO_WATER,
};

pub use sim_protocol::types::{ConditionAlert, ConditionAlertKind};

#[derive(Default)]
struct AffectedBuildings {
    count: u32,
    target: Option<u16>,
}

impl AffectedBuildings {
    fn record(&mut self, index: u16) {
        self.count += 1;
        self.target = Some(self.target.map_or(index, |old| old.min(index)));
    }

    fn alert(self, kind: ConditionAlertKind) -> Option<ConditionAlert> {
        Some(ConditionAlert {
            kind,
            affected_count: self.count,
            target_index: Some(self.target?),
        })
    }
}

fn citywide(kind: ConditionAlertKind, active: bool) -> Option<ConditionAlert> {
    active.then_some(ConditionAlert {
        kind,
        affected_count: 0,
        target_index: None,
    })
}

/// 只读观测值。首次落成、月结、冷却和提案历史由壳层判断。
#[derive(Default)]
pub struct ProposalConditions {
    pub completed_ai: u8,
    pub factory_operating: bool,
    pub severe_pollution: bool,
    pub capacity_outage: bool,
    pub unemployment_bp: u32,
}

impl ProposalConditions {
    pub fn jobs_triggered(&self) -> bool {
        self.factory_operating && self.unemployment_bp > 1_800
    }

    fn observe_ai(&mut self, engine: &SimEngine, anchor: &TileSnapshot) {
        match anchor.def_id.as_deref() {
            Some("ai_compute_center") => self.completed_ai |= 1,
            Some("ai_auto_factory") => {
                self.completed_ai |= 2;
                let Some(building_id) = anchor.building_id else {
                    return;
                };
                if let Some(def) = tile_definition(anchor, engine.game_data()) {
                    let (_, _, operating) = engine.building_operation(anchor, building_id, def);
                    self.factory_operating |= operating;
                }
            }
            _ => {}
        }
    }
}

fn capacity_outage(power: &PowerInspection) -> bool {
    power.has_outage
        && !power.is_island_outage
        && power.building.as_ref().is_some_and(|b| b.is_unpowered_load)
}

impl SimEngine {
    pub fn proposal_conditions(&self) -> ProposalConditions {
        let mut facts = ProposalConditions {
            unemployment_bp: demand::unemployment_bp(&self.city_counts()),
            ..Default::default()
        };
        let mut pollution = None;
        for tile in &self.state().tiles {
            if tile.occupancy != TileOccupancy::Building {
                continue;
            }
            if !facts.severe_pollution
                && completed_residence(tile, self.game_data()).is_some()
                && self.published_flags(tile) & TILE_FLAG_ABANDONED == 0
            {
                let cells = pollution.get_or_insert_with(|| self.pollution_overlay());
                facts.severe_pollution = cells[usize::from(tile.index)] > 70;
            }
            if !tile.is_anchor {
                continue;
            }
            facts.observe_ai(self, tile);
            if !facts.capacity_outage && self.published_flags(tile) & TILE_FLAG_NO_POWER != 0 {
                facts.capacity_outage = self
                    .inspect_tile(tile.index)
                    .and_then(|inspection| inspection.power)
                    .as_ref()
                    .is_some_and(capacity_outage);
            }
        }
        facts
    }

    /// 按固定顺序返回当前生效的预警，每类至多一条。
    pub fn condition_alerts(&self) -> Vec<ConditionAlert> {
        use ConditionAlertKind::*;

        let mut power = AffectedBuildings::default();
        let mut water = AffectedBuildings::default();
        let mut pollution = AffectedBuildings::default();
        let mut abandoned = AffectedBuildings::default();
        for tile in &self.state().tiles {
            if !tile.is_anchor || tile.occupancy != TileOccupancy::Building {
                continue;
            }
            let flags = self.published_flags(tile);
            if flags & TILE_FLAG_NO_POWER != 0 {
                power.record(tile.index);
            }
            if flags & TILE_FLAG_NO_WATER != 0 {
                water.record(tile.index);
            }
            if flags & TILE_FLAG_ABANDONED != 0 {
                abandoned.record(tile.index);
            } else if completed_residence(tile, self.game_data())
                .and_then(|(id, _)| self.building_pollution(id))
                .is_some_and(|value| value > 50)
            {
                pollution.record(tile.index);
            }
        }

        let unemployment_bp = demand::unemployment_bp(&self.city_counts());
        [
            power.alert(PowerOutage),
            water.alert(WaterShortage),
            citywide(FiscalDeficit, self.deficit_warning()),
            pollution.alert(ResidentialPollution),
            citywide(HighUnemployment, unemployment_bp > 1_800),
            abandoned.alert(Abandoned),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

#[cfg(test)]
mod proposal_tests {
    use super::*;
    use sim_protocol::types::BuildingPowerInspection;

    #[test]
    fn capacity_requires_an_unpowered_load_in_a_component_with_a_source() {
        // 电站拨款为零和孤岛都可能供给为零，须以拓扑区分。
        let mut power = PowerInspection {
            component_id: 0,
            supply: 0,
            demand: 10,
            allocated: 0,
            has_outage: true,
            is_island_outage: true,
            building: Some(BuildingPowerInspection {
                building_id: 1,
                anchor_index: 0,
                is_source: false,
                powered: false,
                is_unpowered_load: true,
            }),
        };
        assert!(!capacity_outage(&power));
        power.is_island_outage = false;
        assert!(capacity_outage(&power));
        power.building.as_mut().unwrap().is_unpowered_load = false;
        assert!(!capacity_outage(&power));
    }

    #[test]
    fn unpowered_ai_factory_does_not_trigger_jobs_at_high_unemployment() {
        let engine = SimEngine::new_with_seed([1; 32], "jobs").unwrap();
        let mut anchor = engine.state().tiles[0].clone();
        anchor.occupancy = TileOccupancy::Building;
        anchor.is_anchor = true;
        anchor.level = 1;
        anchor.building_id = Some(1);
        anchor.def_id = Some("ai_auto_factory".into());
        assert!(tile_definition(&anchor, engine.game_data()).is_some());
        let mut facts = ProposalConditions {
            unemployment_bp: 1_801,
            ..Default::default()
        };
        facts.observe_ai(&engine, &anchor);
        assert_eq!(facts.completed_ai, 2);
        assert!(!facts.jobs_triggered());
        facts.factory_operating = true;
        assert!(facts.jobs_triggered());
    }
}
