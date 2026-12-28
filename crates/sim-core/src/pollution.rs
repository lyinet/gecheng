//! 日结污染场（sim-rules §8.1–§8.3）。只在 K1 成长前采样，读档时重建。

use serde::{Deserialize, Serialize};
use sim_protocol::types::{
    TileCoord, TILE_FLAG_ABANDONED, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER, TILE_FLAG_STALLED,
};

use crate::{clock::TICKS_PER_DAY, game_data::GameData, map, network, SimState};

/// 上次 K1 的有效污染源或公园。拆除后仍可凭定义和锚点还原原有影响范围。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    anchor: u16,
    def_id: String,
}

/// K3 已把整栋实际分配结果写入地块。宽容期只放宽开工和坏天数，不豁免运转条件。
fn sources(state: &SimState, data: &GameData) -> Vec<Source> {
    let mut inactive = TILE_FLAG_ABANDONED | TILE_FLAG_STALLED | TILE_FLAG_NO_POWER;
    if !data.e3_enabled() {
        inactive |= TILE_FLAG_NO_WATER;
    }
    let mut buildings = Vec::new();
    for tile in state.tiles.iter().filter(|tile| tile.is_anchor) {
        let Some(id) = tile.building_id else { continue };
        let Some(def) = network::tile_definition(tile, data) else {
            continue;
        };
        if def.park_intensity == 0 && def.pollution_intensity == 0 {
            continue;
        }
        if matches!(def.category.as_str(), "industrial" | "ai") && tile.flags & inactive != 0 {
            continue;
        }
        let seq = state.building_order.by_id.get(&id).copied().unwrap_or(0);
        buildings.push((seq, id, tile.index, &def.def_id));
    }
    buildings.sort_unstable();
    buildings.dedup_by_key(|&mut (_, id, _, _)| id);
    buildings
        .into_iter()
        .map(|(_, _, anchor, def_id)| Source {
            anchor,
            def_id: def_id.clone(),
        })
        .collect()
}

#[derive(Debug, Clone)]
pub(crate) struct PollutionField {
    sources: Vec<Source>,
    pub(crate) values: Vec<u8>,
    /// 同一批 K1 源的原始公园贡献。污染和地价分别截到 20 和 30。
    pub(crate) park_sums: Vec<i32>,
}

impl Default for PollutionField {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            values: vec![0; map::COUNT],
            park_sums: vec![0; map::COUNT],
        }
    }
}

impl PollutionField {
    pub(crate) fn restore(state: &SimState, data: &GameData) -> Result<Self, String> {
        if state.tick < TICKS_PER_DAY {
            if state.pollution_sources.is_some() {
                return Err("首次日结前不应有污染源快照".into());
            }
            return Ok(Self::default());
        }
        let Some(saved) = &state.pollution_sources else {
            return Ok(Self::evaluate(state, data));
        };
        let mut seen = [false; map::COUNT];
        for source in saved {
            let Some(anchor) = map::try_index_to_coord(source.anchor) else {
                return Err("污染源快照锚点越界".into());
            };
            let Some(def) = data.find_building(&source.def_id) else {
                return Err("污染源快照含未知建筑定义".into());
            };
            if def.pollution_intensity == 0 && def.park_intensity == 0 {
                return Err("污染源快照含无效源".into());
            }
            // 校验上次 K1 的完整占地，日内可能已经拆除，不能拿当前地块比对。
            for y in anchor.y..anchor.y + i32::from(def.footprint[1]) {
                for x in anchor.x..anchor.x + i32::from(def.footprint[0]) {
                    let Some(index) = map::coord_to_index(TileCoord { x, y }) else {
                        return Err("污染源快照占格越界".into());
                    };
                    if std::mem::replace(&mut seen[usize::from(index)], true) {
                        return Err("污染源快照占格重叠".into());
                    }
                }
            }
        }
        Ok(Self::from_sources(saved.clone(), data))
    }

    pub(crate) fn evaluate(state: &SimState, data: &GameData) -> Self {
        Self::from_sources(sources(state, data), data)
    }

    /// 仅在日内建拆、K3 断供或 K1 落成改变了源列表时，存档才需额外保留上次采样。
    pub(crate) fn sync_snapshot(&self, state: &mut SimState, data: &GameData) {
        if state.tick < TICKS_PER_DAY || self.matches_sources(sources(state, data)) {
            state.pollution_sources = None;
        } else if state.pollution_sources.is_none() {
            state.pollution_sources = Some(self.sources.clone());
        }
    }

    fn matches_sources(&self, mut current: Vec<Source>) -> bool {
        if current.len() != self.sources.len() {
            return false;
        }
        if current == self.sources {
            return true;
        }
        // 原位拆建可能改变落成顺序。求和与顺序无关，按锚点对齐后再比较。
        let mut previous: Vec<_> = self.sources.iter().collect();
        previous.sort_unstable_by_key(|s| s.anchor);
        current.sort_unstable_by_key(|s| s.anchor);
        previous.into_iter().eq(&current)
    }

    fn from_sources(sources: Vec<Source>, data: &GameData) -> Self {
        if sources.is_empty() {
            return Self::default();
        }
        // 每格至多 4096 个源各贡献 255，先完整累加，再扣公园、夹取。
        let mut emissions = vec![0i32; map::COUNT];
        let mut park_sums = vec![0i32; map::COUNT];
        for source in &sources {
            let def = data
                .find_building(&source.def_id)
                .expect("污染源定义已校验");
            let anchor = map::index_to_coord(source.anchor);
            let radius = def.pollution_radius.max(def.park_radius);
            visit_radius(anchor, def.footprint, radius, |index, d| {
                emissions[index] += decay(def.pollution_intensity, def.pollution_radius, d);
                park_sums[index] += decay(def.park_intensity, def.park_radius, d);
            });
        }
        let values = emissions
            .into_iter()
            .zip(park_sums.iter().copied())
            .map(|(emissions, parks)| (emissions - parks.min(20).div_euclid(4)).clamp(0, 100) as u8)
            .collect();
        Self {
            sources,
            values,
            park_sums,
        }
    }
}

/// §8.1 向占地矩形投影即最近占格。每行只遍历 d < r 的范围，同一源每格只算一次。
pub(crate) fn visit_radius(
    anchor: TileCoord,
    footprint: [u8; 2],
    radius: u8,
    mut visit: impl FnMut(usize, i32),
) {
    if radius == 0 {
        return;
    }
    let right = anchor.x + i32::from(footprint[0]) - 1;
    let bottom = anchor.y + i32::from(footprint[1]) - 1;
    let reach = i32::from(radius) - 1;
    let last_y = (bottom + reach).min(i32::from(map::HEIGHT) - 1);
    for y in (anchor.y - reach).max(0)..=last_y {
        let dy = (y - y.clamp(anchor.y, bottom)).abs();
        let dx = reach - dy;
        let last_x = (right + dx).min(i32::from(map::WIDTH) - 1);
        for x in (anchor.x - dx).max(0)..=last_x {
            let d = dy + (x - x.clamp(anchor.x, right)).abs();
            visit((y * i32::from(map::WIDTH) + x) as usize, d);
        }
    }
}

pub(crate) fn decay(intensity: u8, radius: u8, distance: i32) -> i32 {
    let r = i32::from(radius);
    if distance >= r {
        return 0;
    }
    (i32::from(intensity) * (r - distance)).div_euclid(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radius_visits_each_tile_once_at_its_nearest_manhattan_distance() {
        for (x, y, size) in [(0, 0, 1), (62, 62, 2), (30, 30, 3)] {
            let anchor = TileCoord { x, y };
            for radius in [0, 1, 5, 10, u8::MAX] {
                let mut visited = vec![None; map::COUNT];
                visit_radius(anchor, [size, size], radius, |index, d| {
                    assert!(visited[index].replace(d).is_none(), "重复访问格 {index}");
                });
                // 独立枚举所有占格，避免用投影算法验证自身。
                for (index, actual) in visited.into_iter().enumerate() {
                    let tile = map::index_to_coord(index as u16);
                    let mut nearest = i32::MAX;
                    for dy in 0..i32::from(size) {
                        for dx in 0..i32::from(size) {
                            let d = (tile.x - x - dx).abs() + (tile.y - y - dy).abs();
                            nearest = nearest.min(d);
                        }
                    }
                    let expected = (nearest < i32::from(radius)).then_some(nearest);
                    assert_eq!(actual, expected, "锚点 {anchor:?} 半径 {radius} 格 {index}");
                }
            }
        }
    }

    #[test]
    fn decay_handles_zero_radius_fractional_contributions_and_cutoff() {
        assert_eq!(decay(70, 0, 0), 0);
        assert_eq!(decay(20, 6, 1), 16);
        assert_eq!(decay(70, 10, 0), 70);
        assert_eq!(decay(70, 10, 9), 7);
        assert_eq!(decay(70, 10, 10), 0);
        assert_eq!(decay(70, 10, 11), 0);
    }
}
