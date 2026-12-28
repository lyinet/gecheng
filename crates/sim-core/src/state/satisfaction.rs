//! §8.4 住宅满意度与经营适宜度。按需读取当前税率、水电、就业和上次 K1 的环境场。

use sim_protocol::types::{
    TileSnapshot, ZoneKind, TILE_FLAG_ABANDONED, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
};

use super::SimEngine;
use crate::{clock::TICKS_PER_DAY, demand, network};

/// T、U、E、J、K、Pol 和最终分值。商业、工业不适用的分项为 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SatisfactionBreakdown {
    pub tax: i16,
    pub utilities: i16,
    pub pollution: i16,
    pub employment: i16,
    pub park: i16,
    pub policy: i16,
    pub total: u8,
}

/// J 的输入为失业率万分比。超过 15% 后，负分也向下取整。
pub fn employment_score(unemployment_bp: u32) -> i16 {
    (2 * (1500 - i64::from(unemployment_bp)))
        .div_euclid(300)
        .clamp(-20, 10) as i16
}

fn score(
    tax_rate: u8,
    powered: bool,
    watered: bool,
    pollution_level: u8,
    park_bonus: u8,
    employment: i16,
) -> SatisfactionBreakdown {
    let tax = (-3 * (i16::from(tax_rate) - 9)).clamp(-25, 15);
    let utilities = (if powered { 5 } else { -15 }) + (if watered { 5 } else { -15 });
    let pollution = -i16::from(pollution_level.div_euclid(4));
    let park = i16::from(park_bonus);
    let policy = 0; // 本版没有生效的 HappinessTempBonus。
    let total = (60 + tax + utilities + pollution + employment + park + policy).clamp(0, 100);
    SatisfactionBreakdown {
        tax,
        utilities,
        pollution,
        employment,
        park,
        policy,
        total: total as u8,
    }
}

impl SimEngine {
    /// 已入网的 R/C/I 最近一次 K3 实际分配，E3 开启时免检供水。
    pub(super) fn k3_supply(&self, tile: &TileSnapshot) -> (bool, bool) {
        (
            tile.flags & TILE_FLAG_NO_POWER == 0,
            self.water_grid_cache.is_none() || tile.flags & TILE_FLAG_NO_WATER == 0,
        )
    }

    fn residential_employment_score(&self) -> i16 {
        // 脏存档读入会为 HUD 重建两网。满意度的 J 和 U 在下次 K3 前仍取
        // 同一次已分配的水电，避免拆除导电公园后仅靠存读档就改变分值。
        let counts = if self.state.power_topology_dirty
            || self.state.power_capacity_dirty
            || self.state.water_dirty()
        {
            self.city_counts_with_supply(|tile, _, _| self.k3_supply(tile) == (true, true))
        } else {
            self.city_counts()
        };
        employment_score(demand::unemployment_bp(&counts))
    }

    fn scoring_anchor(&self, id: u64) -> Option<&TileSnapshot> {
        self.state
            .tiles
            .iter()
            .find(|tile| tile.is_anchor && tile.building_id == Some(id))
    }

    fn park_bonus_at(&self, index: u16) -> Option<u8> {
        self.pollution_cache
            .park_sums
            .get(usize::from(index))
            .map(|&sum| sum.min(20) as u8)
    }

    pub(super) fn score_at(
        &self,
        anchor: &TileSnapshot,
        kind: ZoneKind,
        employment: i16,
    ) -> Option<SatisfactionBreakdown> {
        let id = anchor.building_id?;
        let def = network::tile_definition(anchor, &self.game_data)?;
        let (tax_rate, employment) = match (kind, def.category.as_str()) {
            (ZoneKind::Residential, "residential") => (self.state.tax_r, employment),
            (ZoneKind::Commercial, "commercial") => (self.state.tax_c, 0),
            (ZoneKind::Industrial, "industrial") => (self.state.tax_i, 0),
            _ => return None,
        };
        // K 和 P 都先逐格截断再平均。单格直接采样，避免全城加权时逐栋扫描地图。
        let (pollution, park) = if kind == ZoneKind::Industrial {
            (0, 0)
        } else if def.footprint == [1, 1] {
            (
                self.pollution_at(anchor.index)?,
                self.park_bonus_at(anchor.index)?,
            )
        } else {
            (
                self.building_pollution(id)?,
                self.building_average(id, |index| self.park_bonus_at(index))?,
            )
        };
        // K1 落成同时标记拓扑、容量待更新，下一 Tick 开头即完成 K3。
        // 仅在这个窗口，读档重建的网里可能已有尚未首次分配的住宅。
        let supply = self.k3_supply(anchor);
        let awaiting_first_k3 = kind == ZoneKind::Residential
            && self.state.power_topology_dirty
            && self.state.power_capacity_dirty
            && self.state.tick.is_multiple_of(TICKS_PER_DAY)
            && anchor.flags & TILE_FLAG_ABANDONED == 0
            && supply == (true, true)
            && self.state.resident_by_building.get(&id) == Some(&0);
        let (powered, watered) =
            if awaiting_first_k3 || !self.power_grid_cache.buildings.contains_key(&id) {
                (false, self.water_grid_cache.is_none())
            } else {
                supply
            };
        Some(score(
            tax_rate, powered, watered, pollution, park, employment,
        ))
    }

    /// 已落成住宅的 H 及分项，含未入住、停摆住宅。不存在、施工中或类别不符时返回 None。
    pub fn residential_satisfaction(&self, building_id: u64) -> Option<SatisfactionBreakdown> {
        let anchor = self.scoring_anchor(building_id)?;
        self.score_at(
            anchor,
            ZoneKind::Residential,
            self.residential_employment_score(),
        )
    }

    /// 已落成商业的 B_C 及分项，不计就业。
    pub fn commercial_suitability(&self, building_id: u64) -> Option<SatisfactionBreakdown> {
        self.score_at(self.scoring_anchor(building_id)?, ZoneKind::Commercial, 0)
    }

    /// 已落成工业的 B_I 及分项，不计就业、污染和公园。
    pub fn industrial_suitability(&self, building_id: u64) -> Option<SatisfactionBreakdown> {
        self.score_at(self.scoring_anchor(building_id)?, ZoneKind::Industrial, 0)
    }

    /// 按常住人口加权，停摆住宅仍保留居民。失业率只统计运转人口，全城只算一次。
    pub fn happiness_avg(&self) -> Option<u8> {
        if self.state.population == 0 {
            return None;
        }
        let employment = self.residential_employment_score();
        let mut weighted = 0u64;
        let mut population = 0u64;
        for tile in &self.state.tiles {
            if !tile.is_anchor || tile.flags & TILE_FLAG_ABANDONED != 0 {
                continue;
            }
            let Some(id) = tile.building_id else { continue };
            let residents = self
                .state
                .resident_by_building
                .get(&id)
                .copied()
                .unwrap_or(0);
            if residents == 0 {
                continue;
            }
            if let Some(h) = self.score_at(tile, ZoneKind::Residential, employment) {
                weighted += u64::from(h.total) * u64::from(residents);
                population += u64::from(residents);
            }
        }
        weighted.checked_div_euclid(population).map(|avg| avg as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_protocol::types::TileOccupancy;

    #[test]
    fn multi_tile_home_averages_pollution_and_capped_park_bonuses_separately() {
        // 当前 R/C/I 均为单格，仅在测试中给住宅配置 2×2 占地和一组 K1 样本。
        let mut city = SimEngine::new_with_seed([5; 32], "multi-tile").unwrap();
        let def = city
            .game_data
            .catalog
            .buildings
            .iter_mut()
            .find(|def| def.def_id == "res_lv1")
            .unwrap();
        def.footprint = [2, 2];
        for (index, pollution, parks) in [(0, 63, 32), (1, 56, 16), (64, 55, 12), (65, 49, 8)] {
            let tile = &mut city.state.tiles[index];
            tile.occupancy = TileOccupancy::Building;
            tile.building_id = Some(1);
            tile.is_anchor = index == 0;
            tile.def_id = Some(def.def_id.clone());
            tile.level = 1;
            city.pollution_cache.values[index] = pollution;
            city.pollution_cache.park_sums[index] = parks;
        }
        let h = city.residential_satisfaction(1).unwrap();
        assert_eq!(city.building_pollution(1), Some(55)); // 223 / 4
        assert_eq!(h.pollution, -13);
        assert_eq!(h.park, 14); // (20 + 16 + 12 + 8) / 4
    }
}
