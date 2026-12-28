//! K1 日结（§5、§8）。先算整批已落成建筑的变化，再提交开工、落成和等级流转。

use std::collections::BTreeMap;

use sim_protocol::types::{TileSnapshot, TILE_FLAG_ABANDONED, TILE_FLAG_STALLED};

use super::{satisfaction::employment_score, SimEngine};
use crate::{clock, demand, growth, pollution::PollutionField, rng::DeterministicRng};

enum Transition {
    Abandon,
    SetLevel(u8),
}

#[derive(Default)]
struct BuildingDay {
    good: BTreeMap<u64, u16>,
    bad: BTreeMap<u64, u16>,
    recover: BTreeMap<u64, u16>,
    changes: Vec<(usize, Transition)>,
}

impl SimEngine {
    pub(crate) fn run_day_step(&mut self, dirty: &mut Vec<TileSnapshot>) {
        self.pollution_cache = PollutionField::evaluate(&self.state, &self.game_data);
        self.land_value_cache.recalculate(&self.pollution_cache);
        self.state.pollution_sources = None;

        let counts = self.city_counts();
        let demands = demand::demands(
            &counts,
            i64::from(self.state.tax_r),
            i64::from(self.state.tax_c),
            i64::from(self.state.tax_i),
        )
        .as_array();
        let employment = employment_score(demand::unemployment_bp(&counts));
        let grace = self.state.tick < clock::TICKS_PER_DAY * 90;
        let buildings = self.plan_building_day(demands, employment, grace);

        let residents_lv1 = self.res_lv1_residents();
        let reachable = self.utility_reachable_tiles();
        let mut rng = DeterministicRng::from_state(self.state.rng);
        let outcome = growth::zone_day_step_ranked(
            &mut self.state.tiles,
            &mut self.state.zone_timers,
            demands,
            residents_lv1,
            &reachable,
            grace,
            |index| (self.land_value_cache.values[index], rng.next_u32()),
        );
        self.state.rng = rng.snapshot();

        if !outcome.completed_building_ids.is_empty() {
            for id in outcome.completed_building_ids {
                // 区划仍复用 index + 1，分配游标须大于所有在用 ID（§9.5）。
                self.state.next_entity_id = self.state.next_entity_id.max(id + 1);
                self.state.building_order.record(id);
                self.state.resident_by_building.insert(id, 0);
            }
            self.mark_network_topology_dirty();
            self.mark_network_capacity_dirty();
        }
        dirty.extend(outcome.dirty_tiles);
        self.commit_building_day(buildings, dirty);
    }

    /// §5.2 只把仍在连续累计的天数写入下一日，条件中断和转换完成都自然归零。
    fn plan_building_day(&self, demands: [i32; 3], employment: i16, grace: bool) -> BuildingDay {
        let mut next = BuildingDay::default();
        for (index, tile) in self.state.tiles.iter().enumerate() {
            let (true, Some(zone), Some(id)) = (tile.is_anchor, tile.zone, tile.building_id) else {
                continue;
            };
            // 和 §8.4 三个逐栋查询共用计算，住宅就业项全城只算一次。
            let Some(score) = self.score_at(tile, zone, employment) else {
                continue;
            };
            let supplied = self.k3_supply(tile) == (true, true);
            let demand = demands[growth::zone_slot(zone)];

            if tile.flags & TILE_FLAG_ABANDONED != 0 {
                if supplied
                    && score.total >= 40
                    && demand > 0
                    && growth::has_adjacent_road(&self.state.tiles, tile.index)
                {
                    let days = self.state.recover_days(id).saturating_add(1);
                    if days >= growth::RECOVER_DAYS {
                        next.changes.push((index, Transition::SetLevel(1)));
                    } else {
                        next.recover.insert(id, days);
                    }
                }
                continue;
            }

            // 宽容期仅免除断供这一项，低满意度仍独立触发 bad。
            if (!grace && !supplied) || score.total < 25 {
                let days = self.state.bad_days(id).saturating_add(1);
                if days >= growth::ABANDON_DAYS {
                    next.changes.push((index, Transition::Abandon));
                } else {
                    next.bad.insert(id, days);
                }
                continue;
            }

            let (min_score, min_land) = match tile.level {
                1 => (65, 45),
                2 => (80, 70),
                _ => continue,
            };
            if supplied
                && demand > 10
                && score.total >= min_score
                && self
                    .building_land_value(id)
                    .is_some_and(|value| value >= min_land)
            {
                let days = self.state.good_days(id).saturating_add(1);
                if days >= growth::UPGRADE_DAYS {
                    next.changes
                        .push((index, Transition::SetLevel(tile.level + 1)));
                } else {
                    next.good.insert(id, days);
                }
            }
        }
        next
    }

    fn commit_building_day(&mut self, next: BuildingDay, dirty: &mut Vec<TileSnapshot>) {
        self.state.good_days_by_building = next.good;
        self.state.bad_days_by_building = next.bad;
        self.state.recover_days_by_building = next.recover;
        if next.changes.is_empty() {
            return;
        }

        for (index, change) in next.changes {
            let tile = &mut self.state.tiles[index];
            let id = tile.building_id.expect("已落成的区划建筑");
            let residents = match change {
                Transition::Abandon => {
                    // 保留原定义、等级与落成序号，继续导电并按原负荷参与两网分配。
                    tile.flags |= TILE_FLAG_ABANDONED;
                    0
                }
                Transition::SetLevel(level) => {
                    let zone = tile.zone.expect("已落成建筑的区划");
                    let def_id = growth::level_def_id(zone, level);
                    let def = self
                        .game_data
                        .find_building(def_id)
                        .expect("§4 区划建筑定义");
                    tile.flags &= !(TILE_FLAG_ABANDONED | TILE_FLAG_STALLED);
                    tile.level = level;
                    tile.def_id = Some(def_id.to_owned());
                    def.residents
                }
            };
            // 升级和复苏都已满足实际供给，当日满员。岗位按新定义和荒废位实时导出。
            self.state.resident_by_building.insert(id, residents);
            dirty.push(tile.clone());
            match change {
                Transition::Abandon => self.mark_network_topology_dirty(),
                Transition::SetLevel(_) => self.mark_network_capacity_dirty(),
            }
        }
        self.state.population = self.state.resident_population();
    }
}
