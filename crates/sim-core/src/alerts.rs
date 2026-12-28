//! 条件预警（sim-rules §15）。从已发布的状态按需导出，不入档、不入哈希。

use crate::{demand, state::completed_residence, SimEngine};
use sim_protocol::types::{
    TileOccupancy, TILE_FLAG_ABANDONED, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
};

/// 声明顺序即预警展示顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionAlertKind {
    PowerOutage,
    WaterShortage,
    FiscalDeficit,
    ResidentialPollution,
    HighUnemployment,
    Abandoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConditionAlert {
    pub kind: ConditionAlertKind,
    /// 按栋计数，全市指标为 0。
    pub affected_count: u32,
    /// 受影响建筑的最小锚点下标，全市指标为 None。
    pub target_index: Option<u16>,
}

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

impl SimEngine {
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
