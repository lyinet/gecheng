//! 地图与格网（tech-architecture §6，sim-rules §1.3 / §4）。
//!
//! 64×64，`index = y * 64 + x` 行主序。坐标用有符号 `i32` 以便指令层显式判越界；
//! 4 邻接固定顺序 N、E、S、W（`cardinal` 返回即按此序），与道路 4-bit 掩码位定义一致。

use sim_protocol::types::{
    TerrainKind, TileCoord, TileOccupancy, TileSnapshot, MAP_HEIGHT, MAP_WIDTH, ROAD_MASK_E,
    ROAD_MASK_N, ROAD_MASK_S, ROAD_MASK_W, TILE_COUNT,
};

/// 地图宽（格），与协议常量一致
pub const WIDTH: u16 = MAP_WIDTH;
/// 地图高（格），与协议常量一致
pub const HEIGHT: u16 = MAP_HEIGHT;
/// 地块总数 64 × 64
pub const COUNT: usize = TILE_COUNT;

/// 将格网坐标转为行主序下标（`y * 64 + x`），越界返回 `None`。
pub fn coord_to_index(coord: TileCoord) -> Option<u16> {
    if coord.x < 0 || coord.y < 0 {
        return None;
    }
    if coord.x >= i32::from(WIDTH) || coord.y >= i32::from(HEIGHT) {
        return None;
    }
    Some((coord.y as u16) * WIDTH + (coord.x as u16))
}

/// 将行主序下标转为格网坐标（骨架 87f4038 的公开签名：全函数，不做越界判定）。
///
/// 下标 ≥ 4096 时返回的坐标已在地图外，调用方需再用 [`coord_to_index`] 校验；
/// 内核内部需要「越界返回 None」时用 [`try_index_to_coord`]。
pub fn index_to_coord(index: u16) -> TileCoord {
    TileCoord {
        x: i32::from(index % WIDTH),
        y: i32::from(index / WIDTH),
    }
}

/// 将行主序下标转为格网坐标；下标越界返回 `None`（内核内部安全版本）。
pub fn try_index_to_coord(index: u16) -> Option<TileCoord> {
    if usize::from(index) >= COUNT {
        return None;
    }
    Some(index_to_coord(index))
}

/// 4 邻接坐标，固定顺序 N、E、S、W（越界坐标原样返回，调用方自行 `coord_to_index` 过滤）。
pub fn cardinal(coord: TileCoord) -> [TileCoord; 4] {
    [
        TileCoord {
            x: coord.x,
            y: coord.y - 1,
        },
        TileCoord {
            x: coord.x + 1,
            y: coord.y,
        },
        TileCoord {
            x: coord.x,
            y: coord.y + 1,
        },
        TileCoord {
            x: coord.x - 1,
            y: coord.y,
        },
    ]
}

/// 东、南、西、北四邻对应的道路掩码位（与 [`cardinal`] 的返回顺序一一对应）。
pub const CARDINAL_ROAD_BITS: [u8; 4] = [ROAD_MASK_N, ROAD_MASK_E, ROAD_MASK_S, ROAD_MASK_W];

/// 构造一块空地平地地块。
pub fn empty_tile(index: u16) -> TileSnapshot {
    TileSnapshot {
        index,
        terrain: TerrainKind::Plain,
        occupancy: TileOccupancy::Empty,
        zone: None,
        def_id: None,
        level: 0,
        building_id: None,
        is_anchor: false,
        road_mask: 0,
        flags: 0,
        rotation: 0,
    }
}

/// 全图空地平地地块（行主序，长度恒为 [`COUNT`]）。
pub fn empty_map() -> Vec<TileSnapshot> {
    (0..COUNT as u16).map(empty_tile).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_and_coord_roundtrip_and_bounds() {
        for index in [0u16, 63, 64, 4095] {
            let coord = index_to_coord(index);
            assert_eq!(coord_to_index(coord), Some(index));
            assert_eq!(try_index_to_coord(index), Some(coord));
        }
        assert_eq!(
            coord_to_index(TileCoord { x: 0, y: 0 }),
            Some(0),
            "左上角为 0"
        );
        assert_eq!(
            coord_to_index(TileCoord { x: 1, y: 0 }),
            Some(1),
            "x 方向步进 1"
        );
        assert_eq!(
            coord_to_index(TileCoord { x: 0, y: 1 }),
            Some(64),
            "y 方向步进 64"
        );
        assert_eq!(coord_to_index(TileCoord { x: 63, y: 63 }), Some(4095));
        assert_eq!(try_index_to_coord(4096), None, "下标 4096 越界");
        assert_eq!(
            index_to_coord(4096),
            TileCoord { x: 0, y: 64 },
            "全函数版本照骨架语义换算，越界由调用方校验"
        );
    }

    #[test]
    fn out_of_bounds_coords_are_rejected() {
        assert_eq!(coord_to_index(TileCoord { x: -1, y: 0 }), None);
        assert_eq!(coord_to_index(TileCoord { x: 0, y: -1 }), None);
        assert_eq!(coord_to_index(TileCoord { x: 64, y: 0 }), None);
        assert_eq!(coord_to_index(TileCoord { x: 0, y: 64 }), None);
        assert_eq!(
            coord_to_index(TileCoord {
                x: i32::MAX,
                y: i32::MAX
            }),
            None
        );
    }

    #[test]
    fn cardinal_is_north_east_south_west() {
        let c = TileCoord { x: 10, y: 10 };
        let n = cardinal(c);
        assert_eq!(n[0], TileCoord { x: 10, y: 9 }, "第一项是北");
        assert_eq!(n[1], TileCoord { x: 11, y: 10 }, "第二项是东");
        assert_eq!(n[2], TileCoord { x: 10, y: 11 }, "第三项是南");
        assert_eq!(n[3], TileCoord { x: 9, y: 10 }, "第四项是西");
        assert_eq!(
            CARDINAL_ROAD_BITS,
            [ROAD_MASK_N, ROAD_MASK_E, ROAD_MASK_S, ROAD_MASK_W]
        );
    }

    #[test]
    fn empty_map_has_full_size_and_is_plain_empty() {
        let map = empty_map();
        assert_eq!(map.len(), COUNT);
        for (i, tile) in map.iter().enumerate() {
            assert_eq!(tile.index as usize, i, "行主序下标连续");
            assert_eq!(tile.terrain, TerrainKind::Plain);
            assert_eq!(tile.occupancy, TileOccupancy::Empty);
            assert_eq!(tile.road_mask, 0);
        }
    }
}
