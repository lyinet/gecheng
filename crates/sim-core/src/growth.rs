//! 住宅区划成长与入住（0.0.0.3，P0-06，sim-rules §2 / §5，E1–E4）。
//!
//! 状态机：空区划 → 施工中 → Lv1（本版 E4 只到 Lv1，不判升级与荒废）。
//! 日结 K1 在 `tick % 10 == 9` 的 Tick 末尾触发；第 n 次日结即 `tick = 10n − 1`。
//! 全部判定读「日初快照」，算完统一提交（sim-rules §5.2）。
//!
//! 本版口径（详见 `docs/ipc-v0.0.0.3.md`）：
//! - E1：D_R 固定 +50；每日开工名额 `Q = floor((50 + 19) / 20) = 3`。
//! - E2/E3：水电视为满足；落成当天入住满员。
//! - E4：只长到 Lv1，不判升级、不判荒废。
//! - 区划成本取 `buildings.json.zone_cost_cents`（5000 分 = ¥50/格）。

use std::collections::BTreeMap;

use sim_protocol::types::{
    TileOccupancy, TileRejectReason, TileSnapshot, ZoneKind, TILE_FLAG_CONSTRUCTING,
};

/// 空区划 → 施工中所需连续天数（sim-rules §5.2）
pub const READY_DAYS: u16 = 5;
/// 施工中 → Lv1 所需连续天数（sim-rules §5.2）
pub const CONSTRUCT_DAYS: u16 = 10;
/// 住宅定义 ID（Lv1）
pub const RES_LV1_DEF_ID: &str = "res_lv1";
/// E1 固定住宅需求（sim-rules §13）
pub const E1_DEMAND_R: i32 = 50;

/// 单格住宅成长计时器（全部入档并纳入状态哈希，sim-rules §5.2）。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResTimer {
    /// 空区划 → 施工中的连续满足天数（`ready_days`）
    pub ready_days: u16,
    /// 施工中 → Lv1 的连续施工天数（`construct_days`）
    pub construct_days: u16,
}

/// 一次日结的成长结果：脏地块 + 人口变化。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GrowthOutcome {
    pub dirty_tiles: Vec<TileSnapshot>,
    pub population_delta: i64,
}

/// 某地块是否「空住宅区划」（zone=Residential、无建筑、occupancy=Zone）。
fn is_empty_res_zone(tile: &TileSnapshot) -> bool {
    tile.zone == Some(ZoneKind::Residential) && tile.building_id.is_none()
}

/// 某地块是否「施工中的住宅区划」。
fn is_constructing_res(tile: &TileSnapshot) -> bool {
    is_empty_res_zone(tile) && (tile.flags & TILE_FLAG_CONSTRUCTING) != 0
}

/// 该格 4 邻是否（按 N、E、S、W）有道路。
fn has_adjacent_road(tiles: &[TileSnapshot], index: u16) -> bool {
    let coord = crate::map::index_to_coord(index);
    crate::map::cardinal(coord).into_iter().any(|neighbor| {
        crate::map::coord_to_index(neighbor)
            .map(|n| tiles[n as usize].occupancy == TileOccupancy::Road)
            .unwrap_or(false)
    })
}

/// 住宅每日开工名额 `Q = floor((D + 19) / 20)`，D 由 E1 固定；D ≤ 0 时为 0。
pub fn daily_quota(demand_r: i32) -> u32 {
    if demand_r <= 0 {
        return 0;
    }
    u32::try_from((i64::from(demand_r) + 19) / 20).unwrap_or(0)
}

/// 执行一次住宅日结：推进计时器、开工名额、施工进度与入住。
///
/// 输入日初快照与 `rng_u32`（按行主序为每个空住宅区划抽 1 个 `u32`，sim-rules §1.4），
/// 返回脏地块与人口变化。E4 下只长到 Lv1，不判升级荒废，故无 else 分支。
pub fn residential_day_step(
    tiles: &mut [TileSnapshot],
    timers: &mut BTreeMap<u16, ResTimer>,
    rng_u32: &[u32],
    quota: u32,
) -> GrowthOutcome {
    let mut outcome = GrowthOutcome::default();
    let mut dirty: Vec<u16> = Vec::new();

    // 1) 施工中 → Lv1：construct_days +1，满 10 日落成、入住
    for index in 0..tiles.len() {
        let idx = index as u16;
        if !is_constructing_res(&tiles[index]) {
            continue;
        }
        let timer = timers.entry(idx).or_default();
        timer.construct_days = timer.construct_days.saturating_add(1);
        if timer.construct_days >= CONSTRUCT_DAYS {
            let capacity = provide_res_lv1(tiles, idx);
            outcome.population_delta += capacity;
            timers.remove(&idx);
            dirty.push(idx);
        }
    }

    // 2) 空区划 → 施工中：ready_days +1，满 5 日成候选，按名额开工
    let mut candidates: Vec<(u16, u32)> = Vec::with_capacity(16);
    for index in 0..tiles.len() {
        let idx = index as u16;
        if !is_empty_res_zone(&tiles[index]) || is_constructing_res(&tiles[index]) {
            continue;
        }
        if !has_adjacent_road(tiles, idx) {
            // 不连道路：计数器清零（sim-rules §5.2「任一条件中断，对应计数器清零」）
            if let Some(timer) = timers.get_mut(&idx) {
                timer.ready_days = 0;
            }
            continue;
        }
        let timer = timers.entry(idx).or_default();
        timer.ready_days = timer.ready_days.saturating_add(1);
        if timer.ready_days >= READY_DAYS {
            // 候选：本版没有地价，排序键 (地价降序=0 相同, rng_u32 升序, 下标升序)
            let rng = rng_u32.get(index).copied().unwrap_or(0);
            candidates.push((idx, rng));
        }
    }
    candidates.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));

    let max_start = usize::try_from(quota).unwrap_or(usize::MAX);
    for &(idx, _) in candidates.iter().take(max_start) {
        let tile = &mut tiles[idx as usize];
        tile.flags |= TILE_FLAG_CONSTRUCTING;
        let timer = timers.entry(idx).or_default();
        // 开工后清理「主计数」；施工计数从 0 开始
        timer.construct_days = 0;
        dirty.push(idx);
    }

    // 候选池里没抢到名额的格保留 ready_days（次日继续竞争），不再额外计数。
    dirty.sort_unstable();
    dirty.dedup();
    outcome.dirty_tiles = dirty
        .into_iter()
        .map(|idx| tiles[idx as usize].clone())
        .collect();
    outcome
}

/// 把某格变成 Lv1 住宅（落成并入住满员），返回入住人口。
fn provide_res_lv1(tiles: &mut [TileSnapshot], idx: u16) -> i64 {
    let tile = &mut tiles[idx as usize];
    tile.flags &= !TILE_FLAG_CONSTRUCTING;
    tile.occupancy = TileOccupancy::Building;
    tile.def_id = Some(RES_LV1_DEF_ID.to_string());
    tile.level = 1;
    tile.building_id = Some(u64::from(idx) + 1);
    tile.is_anchor = true;
    // res_lv1 居民 10
    RES_LV1_RESIDENTS
}

/// res_lv1 居民容量（buildings.json：`res_lv1.residents = 10`）
pub const RES_LV1_RESIDENTS: i64 = 10;

/// 拆除一格区划（含已落成住宅 / 施工中 / 空区划）后的地块复位与人口变化。
///
/// 返回 (被拆后的地块已复位, 人口变化, 是否需要清理计时器)。不返还区划费。
pub fn clear_zone_tile(tile: &mut TileSnapshot) -> ZoneClearResult {
    let was_settled = tile.building_id.is_some() && tile.level >= 1;
    let population = if was_settled { -RES_LV1_RESIDENTS } else { 0 };
    tile.zone = None;
    tile.occupancy = TileOccupancy::Empty;
    tile.flags = 0;
    tile.def_id = None;
    tile.level = 0;
    tile.building_id = None;
    tile.is_anchor = false;
    ZoneClearResult {
        population_delta: population,
    }
}

/// 区划格是否「有东西可拆」——轻确认计数只数这类格（道路/区划/建筑，空地不算）。
pub fn is_bulldozable(tile: &TileSnapshot) -> bool {
    tile.occupancy != TileOccupancy::Empty || tile.zone.is_some()
}

/// `clear_zone_tile` 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoneClearResult {
    pub population_delta: i64,
}

/// 区划拒绝原因映射（occupied / out_of_bounds 等既有变体，不新增）。
pub fn zone_reject_reason_for(occupancy: TileOccupancy) -> Option<TileRejectReason> {
    match occupancy {
        TileOccupancy::Empty => None,
        _ => Some(TileRejectReason::Occupied),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map;

    fn new_tiles() -> Vec<TileSnapshot> {
        map::empty_map()
    }

    #[test]
    fn quota_formula_matches_sim_rules() {
        assert_eq!(daily_quota(0), 0);
        assert_eq!(daily_quota(-5), 0);
        assert_eq!(daily_quota(40), 2);
        assert_eq!(daily_quota(50), 3);
        assert_eq!(daily_quota(100), 5);
    }

    #[test]
    fn road_neighbours_use_cardinal_only() {
        let mut tiles = new_tiles();
        // (5,5) 放区划，斜对角 (6,6) 放路：不算相邻
        tiles[(5 * 64 + 5) as usize].zone = Some(ZoneKind::Residential);
        tiles[(5 * 64 + 5) as usize].occupancy = TileOccupancy::Zone;
        tiles[(6 * 64 + 6) as usize].occupancy = TileOccupancy::Road;
        assert!(!has_adjacent_road(&tiles, (5 * 64 + 5) as u16));
        // 正东放路则相连
        tiles[(5 * 64 + 6) as usize].occupancy = TileOccupancy::Road;
        assert!(has_adjacent_road(&tiles, (5 * 64 + 5) as u16));
    }

    #[test]
    fn clear_zone_tile_reports_population_loss_only_when_settled() {
        let tiles = new_tiles();
        let mut settled = tiles[0].clone();
        settled.zone = Some(ZoneKind::Residential);
        settled.occupancy = TileOccupancy::Zone;
        settled.building_id = Some(9);
        settled.level = 1;
        let cleared = clear_zone_tile(&mut settled);
        assert_eq!(cleared.population_delta, -RES_LV1_RESIDENTS);
        assert!(settled.zone.is_none() && settled.building_id.is_none());

        let mut empty_zone = tiles[1].clone();
        empty_zone.zone = Some(ZoneKind::Residential);
        empty_zone.occupancy = TileOccupancy::Zone;
        let c2 = clear_zone_tile(&mut empty_zone);
        assert_eq!(c2.population_delta, 0);
    }
}
