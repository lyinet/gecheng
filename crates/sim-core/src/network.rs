//! 水电共用的节点筛选、四邻连通和容量分配规则（sim-rules §3）。

use sim_protocol::types::{TileOccupancy, TileSnapshot, TILE_FLAG_CONSTRUCTING};

use crate::{
    game_data::{BuildingDef, GameData},
    map, SimState,
};

/// 只取基础设施和已落成建筑。停产、荒废不影响建筑参与水电计算。
pub(crate) fn tile_definition<'a>(
    tile: &TileSnapshot,
    data: &'a GameData,
) -> Option<&'a BuildingDef> {
    match tile.occupancy {
        TileOccupancy::Road | TileOccupancy::PowerLine => {}
        TileOccupancy::Building
            if tile.building_id.is_some()
                && tile.level > 0
                && tile.flags & TILE_FLAG_CONSTRUCTING == 0 => {}
        _ => return None,
    }
    data.find_building(tile.def_id.as_deref()?)
}

/// 按行主序选起点，成员列表兼作 BFS 队列。入队时标记，首格即最小下标。
pub(crate) fn connected_components(mut pending: Vec<bool>) -> Vec<Vec<u16>> {
    let mut components = Vec::new();
    for start in 0..map::COUNT {
        if !pending[start] {
            continue;
        }
        pending[start] = false;
        let mut members = vec![start as u16];
        let mut head = 0;
        while head < members.len() {
            let coord = map::index_to_coord(members[head]);
            head += 1;
            for neighbor in map::cardinal(coord) {
                let Some(index) = map::coord_to_index(neighbor) else {
                    continue;
                };
                if pending[usize::from(index)] {
                    pending[usize::from(index)] = false;
                    members.push(index);
                }
            }
        }
        components.push(members);
    }
    components
}

/// 逐座按拨款缩放并向下取整，之后才可累加。
pub(crate) fn scaled_capacity(delta: i32, budget_pct: u8) -> u32 {
    let capacity = (i64::from(delta.max(0)) * i64::from(budget_pct)).div_euclid(100);
    u32::try_from(capacity).unwrap_or(u32::MAX)
}

pub(crate) fn load_order(state: &SimState, def: &BuildingDef, id: u64) -> (u8, u64, u64) {
    let priority = match def.category.as_str() {
        "residential" => 0,
        "commercial" => 1,
        "industrial" => 2,
        "ai" => 3,
        _ => u8::MAX,
    };
    // 旧载荷没有逐栋序号，已有建筑并列在新建筑之前，按 ID 破同分。
    let built_seq = state.building_order.by_id.get(&id).copied().unwrap_or(0);
    (priority, built_seq, id)
}
