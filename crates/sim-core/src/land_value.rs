//! §8.3 地价场。地形固定，公园和污染都取自同一次 K1（含读档恢复的采样）。

use sim_protocol::types::{TerrainKind, TileSnapshot};

use crate::{
    map,
    pollution::{decay, visit_radius, PollutionField},
};

#[derive(Debug, Clone)]
pub(crate) struct LandValueField {
    water: Vec<u8>,
    pub(crate) values: Vec<u8>,
}

impl LandValueField {
    pub(crate) fn new(tiles: &[TileSnapshot], pollution: &PollutionField) -> Self {
        // 水体不随建拆变化，只在新建和读档时计算每格最大的水体加成。
        const WATER_RADIUS: u8 = 5;
        let mut water = vec![0; map::COUNT];
        for tile in tiles
            .iter()
            .filter(|tile| tile.terrain == TerrainKind::Water)
        {
            let anchor = map::index_to_coord(tile.index);
            visit_radius(anchor, [1, 1], WATER_RADIUS, |index, d| {
                water[index] = water[index].max(decay(20, WATER_RADIUS, d) as u8);
            });
        }
        let mut field = Self {
            water,
            values: vec![0; map::COUNT],
        };
        field.recalculate(pollution);
        field
    }

    pub(crate) fn recalculate(&mut self, pollution: &PollutionField) {
        for (index, value) in self.values.iter_mut().enumerate() {
            *value = land_value(
                self.water[index],
                pollution.park_sums[index],
                pollution.values[index],
            );
        }
    }
}

fn land_value(water: u8, park_sum: i32, pollution: u8) -> u8 {
    let penalty = (3 * i32::from(pollution)).div_euclid(5);
    (40 + i32::from(water) + park_sum.min(30) - penalty).clamp(0, 100) as u8
}

#[cfg(test)]
mod tests {
    use super::land_value;

    #[test]
    fn pollution_penalty_floors_after_multiplication() {
        // 加成取满，P = 100 时也能直接观察扣减，避免被地价下限遮住。
        for (p, penalty) in [(1, 0), (4, 2), (5, 3), (63, 37), (59, 35), (100, 60)] {
            assert_eq!(land_value(20, 30, p), 90 - penalty, "P = {p}");
        }
    }

    #[test]
    fn clamp_only_after_adding_bonuses_and_subtracting_pollution() {
        assert_eq!(land_value(0, 0, 100), 0);
        assert_eq!(land_value(0, 30, 100), 10);
        assert_eq!(land_value(20, 60, 0), 90);
        // 真实水体加成至多 20，合法场最高 90。合成超额加成单测上限与夹取时机。
        assert_eq!(land_value(31, 30, 0), 100);
        assert_eq!(land_value(31, 30, 5), 98);
    }
}
