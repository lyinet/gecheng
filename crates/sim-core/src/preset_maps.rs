//! 固定的 64×64 地形。地图 ID 同时标识地形规则，生成与存档校验共用同一套坐标函数。

use crate::map;
use sim_protocol::{TerrainKind, TileCoord, TileSnapshot};

pub const PLAIN: &str = "plain";
pub const COASTAL_PLAIN: &str = "coastal_plain";
pub const RIVER_VALLEY: &str = "river_valley";

#[derive(Debug, Clone, Copy)]
pub struct MapPreset {
    pub id: &'static str,
    pub name: &'static str,
    terrain: fn(TileCoord) -> TerrainKind,
}

/// 首项是兼容旧城的默认平地。
pub const PRESETS: &[MapPreset] = &[
    MapPreset {
        id: PLAIN,
        name: "平地",
        terrain: |_| TerrainKind::Plain,
    },
    MapPreset {
        id: COASTAL_PLAIN,
        name: "滨海平原",
        terrain: coastal_plain,
    },
    MapPreset {
        id: RIVER_VALLEY,
        name: "河谷盆地",
        terrain: river_valley,
    },
];

pub(crate) fn lookup(map_id: &str) -> Result<&'static MapPreset, String> {
    PRESETS
        .iter()
        .find(|preset| preset.id == map_id)
        .ok_or_else(|| "未知地图预设".into())
}

impl MapPreset {
    pub(crate) fn terrain_at(&self, index: u16) -> TerrainKind {
        (self.terrain)(map::index_to_coord(index))
    }
}

/// 按行主序生成空置地块，不消耗城市随机数流。
pub fn generate(map_id: &str) -> Result<Vec<TileSnapshot>, String> {
    let preset = lookup(map_id)?;
    let mut tiles = map::empty_map();
    for tile in &mut tiles {
        tile.terrain = preset.terrain_at(tile.index);
    }
    Ok(tiles)
}

/// 沿南北方向每 8 行取一个控制点，行间用整数线性插值。输入行号为 0..64。
fn profile(y: i32, points: [i32; 9]) -> i32 {
    let i = (y / 8) as usize;
    let offset = y % 8;
    (points[i] * (8 - offset) + points[i + 1] * offset) / 8
}

fn coastal_plain(TileCoord { x, y }: TileCoord) -> TerrainKind {
    let coast = profile(y, [56, 53, 50, 51, 55, 57, 54, 51, 53]);
    if x >= coast {
        TerrainKind::Water
    } else if (x - 10).pow(2) + (y - 12).pow(2) <= 25
        || (x - 15).pow(2) + (y - 15).pow(2) <= 16
        || (x - 8).pow(2) + (y - 52).pow(2) <= 16
    {
        TerrainKind::Mountain
    } else {
        TerrainKind::Plain
    }
}

fn river_valley(TileCoord { x, y }: TileCoord) -> TerrainKind {
    // 三格宽的河道每行至多偏移一格，南北四邻连通。东岸留出大片连续平地。
    let river = profile(y, [9, 12, 8, 6, 9, 13, 10, 7, 9]);
    let west = profile(y, [3, 5, 3, 1, 3, 6, 4, 2, 4]);
    let east = profile(y, [5, 2, 1, 4, 6, 3, 1, 2, 5]);
    if (river..river + 3).contains(&x) {
        TerrainKind::Water
    } else if x < west || x >= i32::from(map::WIDTH) - east {
        TerrainKind::Mountain
    } else {
        TerrainKind::Plain
    }
}
