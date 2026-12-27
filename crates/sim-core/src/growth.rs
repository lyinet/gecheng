//! 三类区划（住宅 / 商业 / 工业）成长与落成（v0.0.1.0，P0-10，sim-rules §5，E2–E4）。
//!
//! 状态机：空区划 → 施工中 → Lv1（本版 E4 只到 Lv1，不判升级与荒废）。
//! 日结 K1 在 `tick % 10 == 9` 的 Tick 末尾触发；第 n 次日结即 `tick = 10n − 1`。
//! 全部判定读「日初快照」，算完统一提交（sim-rules §5.2）。
//!
//! 本版口径（详见 `docs/ipc-v0.0.1.0.md` §2.2）：
//! - E1 已关闭：住宅需求改用 sim-rules §6.3 公式，名额 `Q = floor((D + 19) / 20)`，每类各算各的；
//! - 本类需求 ≤ 0 的日子，该类空区划 `ready_days` 清零且当日不计数、不开工；已开工的照常落成；
//! - E2 已关闭：宽限期后开工要求电网可达，落成后的入住和运转由引擎按供电结果处理；
//! - E4：只长到 Lv1，不判升级、不判荒废；
//! - 落成建筑的 `def_id` 按区划类别取 `res_lv1` / `com_lv1` / `ind_lv1`，居民与岗位数一律从
//!   `buildings.json` 读（由调用方传入，本模块不写死第二份）。

use std::collections::BTreeMap;

use sim_protocol::types::{
    TileOccupancy, TileRejectReason, TileSnapshot, ZoneKind, TILE_FLAG_CONSTRUCTING,
};

/// 空区划 → 施工中所需连续天数（sim-rules §5.2）
pub const READY_DAYS: u16 = 5;
/// 施工中 → Lv1 所需连续施工天数（sim-rules §5.2）
pub const CONSTRUCT_DAYS: u16 = 10;
/// 住宅 Lv1 定义 ID
pub const RES_LV1_DEF_ID: &str = "res_lv1";
/// 商业 Lv1 定义 ID
pub const COM_LV1_DEF_ID: &str = "com_lv1";
/// 工业 Lv1 定义 ID
pub const IND_LV1_DEF_ID: &str = "ind_lv1";

/// 按区划类别取 Lv1 建筑定义 ID。
pub fn lv1_def_id(zone: ZoneKind) -> &'static str {
    match zone {
        ZoneKind::Residential => RES_LV1_DEF_ID,
        ZoneKind::Commercial => COM_LV1_DEF_ID,
        ZoneKind::Industrial => IND_LV1_DEF_ID,
    }
}

/// 单格区划成长计时器（全部入档并纳入状态哈希，sim-rules §5.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ZoneTimer {
    /// 该计时器所属的区划类别（入哈希，类别 u8 = `ZoneKind as u8`）
    pub zone: ZoneKind,
    /// 空区划 → 施工中的连续满足天数（`ready_days`）
    pub ready_days: u16,
    /// 施工中 → Lv1 的连续施工天数（`construct_days`）
    pub construct_days: u16,
}

/// 一次日结的成长结果：脏地块、落成建筑与新增住宅容量。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GrowthOutcome {
    pub dirty_tiles: Vec<TileSnapshot>,
    /// 当日新落成的建筑，按施工格行主序提交，与候选开工的随机排序无关。
    pub completed_building_ids: Vec<u64>,
    pub population_delta: i64,
}

/// 某地块是否「空区划」（有区划、无建筑；含施工中）。
fn is_empty_zone(tile: &TileSnapshot) -> bool {
    tile.zone.is_some() && tile.building_id.is_none()
}

/// 某地块是否「施工中的区划」。
fn is_constructing(tile: &TileSnapshot) -> bool {
    is_empty_zone(tile) && (tile.flags & TILE_FLAG_CONSTRUCTING) != 0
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

/// 某类每日开工名额 `Q = floor((D + 19) / 20)`，D ≤ 0 时为 0（sim-rules §5.2）。
pub fn daily_quota(demand: i32) -> u32 {
    if demand <= 0 {
        return 0;
    }
    u32::try_from((i64::from(demand) + 19) / 20).unwrap_or(0)
}

/// 区划类别下标：住宅 0、商业 1、工业 2（与 `ZoneKind as u8` 一致）。
fn zone_slot(zone: ZoneKind) -> usize {
    match zone {
        ZoneKind::Residential => 0,
        ZoneKind::Commercial => 1,
        ZoneKind::Industrial => 2,
    }
}

/// 执行一次三类日结：推进施工进度、按类名额开工、落成 Lv1。
///
/// - `tiles` / `timers`：日初快照的地块与计时器，就地提交；
/// - `rng_u32`：按行主序（index 升序）为每个空区划格抽的 1 个 `u32`（唯一抽取点，跨类统一排）；
/// - `demands`：日初快照算出的 R / C / I 需求（顺序：住宅、商业、工业）；
/// - `residents_lv1`：`res_lv1` 的居民容量（从 `buildings.json` 读）。
///
/// 候选排序键 (地价降序=0 相同, rng_u32 升序, index 升序)；每类各用各的当日名额。
pub fn zone_day_step(
    tiles: &mut [TileSnapshot],
    timers: &mut BTreeMap<u16, ZoneTimer>,
    rng_u32: &[u32],
    demands: [i32; 3],
    residents_lv1: i64,
) -> GrowthOutcome {
    let power_reachable = vec![true; tiles.len()];
    zone_day_step_with_power(
        tiles,
        timers,
        rng_u32,
        demands,
        residents_lv1,
        &power_reachable,
        true,
    )
}

/// 带电网可达性和开局宽容期的日结成长。
pub fn zone_day_step_with_power(
    tiles: &mut [TileSnapshot],
    timers: &mut BTreeMap<u16, ZoneTimer>,
    rng_u32: &[u32],
    demands: [i32; 3],
    residents_lv1: i64,
    power_reachable: &[bool],
    within_grace_period: bool,
) -> GrowthOutcome {
    let mut outcome = GrowthOutcome::default();
    let mut dirty: Vec<u16> = Vec::new();

    // 1) 施工中 → Lv1：construct_days +1，满 10 日落成（已开工的照常落成，与需求无关）
    let constructing: Vec<u16> = (0..tiles.len())
        .filter(|&index| is_constructing(&tiles[index]))
        .map(|index| index as u16)
        .collect();
    for idx in constructing {
        let position = usize::from(idx);
        let Some(zone) = tiles[position].zone else {
            continue;
        };
        let timer = timers.entry(idx).or_insert(ZoneTimer {
            zone,
            ready_days: 0,
            construct_days: 0,
        });
        timer.zone = zone;
        timer.construct_days = timer.construct_days.saturating_add(1);
        if timer.construct_days >= CONSTRUCT_DAYS {
            let id = provide_lv1(&mut tiles[position], idx, zone);
            outcome.completed_building_ids.push(id);
            if zone == ZoneKind::Residential {
                outcome.population_delta += residents_lv1;
            }
            timers.remove(&idx);
            dirty.push(idx);
        }
    }

    // 2) 空区划 → 施工中：ready_days +1，满 5 日成候选，按本类名额开工
    let mut candidates: [Vec<(u16, u32)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let empty_zones: Vec<u16> = (0..tiles.len())
        .filter(|&index| is_empty_zone(&tiles[index]) && !is_constructing(&tiles[index]))
        .map(|index| index as u16)
        .collect();
    for idx in empty_zones {
        let position = usize::from(idx);
        let Some(zone) = tiles[position].zone else {
            continue;
        };
        let slot = zone_slot(zone);
        let power_ok =
            within_grace_period || power_reachable.get(position).copied().unwrap_or(false);
        let conditions_ok = has_adjacent_road(tiles, idx) && demands[slot] > 0 && power_ok;
        if !conditions_ok {
            // 任一条件中断：计数器清零（不邻路，或本类需求 ≤ 0），当日不计数、不开工
            if let Some(timer) = timers.get_mut(&idx) {
                timer.ready_days = 0;
            }
            continue;
        }
        let timer = timers.entry(idx).or_insert(ZoneTimer {
            zone,
            ready_days: 0,
            construct_days: 0,
        });
        timer.zone = zone;
        timer.ready_days = timer.ready_days.saturating_add(1);
        if timer.ready_days >= READY_DAYS {
            let rng = rng_u32.get(position).copied().unwrap_or(0);
            candidates[slot].push((idx, rng));
        }
    }

    for (slot, pool) in candidates.iter_mut().enumerate() {
        if pool.is_empty() {
            continue;
        }
        pool.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        let max_start = usize::try_from(daily_quota(demands[slot])).unwrap_or(usize::MAX);
        for &(idx, _) in pool.iter().take(max_start) {
            tiles[idx as usize].flags |= TILE_FLAG_CONSTRUCTING;
            let timer = timers.entry(idx).or_insert(ZoneTimer {
                zone: tiles[idx as usize].zone.unwrap_or(ZoneKind::Residential),
                ready_days: 0,
                construct_days: 0,
            });
            // 开工后清理「主计数」；施工计数从 0 开始
            timer.construct_days = 0;
            dirty.push(idx);
        }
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

/// 把某格变成落成的 Lv1 建筑（按区划类别取 `def_id`）。
fn provide_lv1(tile: &mut TileSnapshot, idx: u16, zone: ZoneKind) -> u64 {
    let id = u64::from(idx) + 1;
    tile.flags &= !TILE_FLAG_CONSTRUCTING;
    tile.occupancy = TileOccupancy::Building;
    tile.def_id = Some(lv1_def_id(zone).to_string());
    tile.level = 1;
    tile.building_id = Some(id);
    tile.is_anchor = true;
    id
}

/// 拆除一格区划（含已落成建筑 / 施工中 / 空区划）后的地块复位。
///
/// `settled_residents` 为该格已落成建筑在 `buildings.json` 里的居民数（商业、工业为 0）；
/// 返回人口变化。不返还区划费；岗位随建筑消失（由地块表现场计数）。
pub fn clear_zone_tile(tile: &mut TileSnapshot, settled_residents: i64) -> ZoneClearResult {
    let was_settled = tile.building_id.is_some() && tile.level >= 1;
    let population = if was_settled { -settled_residents } else { 0 };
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

    fn empty_zone_tile(tiles: &mut [TileSnapshot], x: i32, y: i32, zone: ZoneKind) {
        let index = (y * 64 + x) as usize;
        tiles[index].zone = Some(zone);
        tiles[index].occupancy = TileOccupancy::Zone;
    }

    #[test]
    fn quota_formula_matches_sim_rules() {
        assert_eq!(daily_quota(0), 0);
        assert_eq!(daily_quota(-5), 0);
        assert_eq!(daily_quota(1), 1);
        assert_eq!(daily_quota(40), 2);
        assert_eq!(daily_quota(50), 3);
        assert_eq!(daily_quota(100), 5);
    }

    #[test]
    fn road_neighbours_use_cardinal_only() {
        let mut tiles = new_tiles();
        // (5,5) 放区划，斜对角 (6,6) 放路：不算相邻
        empty_zone_tile(&mut tiles, 5, 5, ZoneKind::Residential);
        tiles[(6 * 64 + 6) as usize].occupancy = TileOccupancy::Road;
        assert!(!has_adjacent_road(&tiles, (5 * 64 + 5) as u16));
        // 正东放路则相连
        tiles[(5 * 64 + 6) as usize].occupancy = TileOccupancy::Road;
        assert!(has_adjacent_road(&tiles, (5 * 64 + 5) as u16));
    }

    #[test]
    fn zero_demand_resets_ready_days_and_blocks_start() {
        let mut tiles = new_tiles();
        let mut timers: BTreeMap<u16, ZoneTimer> = BTreeMap::new();
        tiles[(5 * 64 + 6) as usize].occupancy = TileOccupancy::Road;
        empty_zone_tile(&mut tiles, 5, 5, ZoneKind::Residential);
        let idx = (5 * 64 + 5) as u16;
        let rng_u32 = vec![0u32; tiles.len()];

        for _ in 0..4 {
            zone_day_step(&mut tiles, &mut timers, &rng_u32, [40, 20, 20], 10);
        }
        assert_eq!(timers.get(&idx).map(|t| t.ready_days), Some(4));
        // 需求 ≤ 0：清零且当日不计数
        zone_day_step(&mut tiles, &mut timers, &rng_u32, [0, 20, 20], 10);
        assert_eq!(timers.get(&idx).map(|t| t.ready_days), Some(0));
        assert_eq!(tiles[idx as usize].flags & TILE_FLAG_CONSTRUCTING, 0);
    }

    #[test]
    fn each_class_uses_its_own_quota() {
        let mut tiles = new_tiles();
        let mut timers: BTreeMap<u16, ZoneTimer> = BTreeMap::new();
        // 一条路 (5..=9, 6)，北侧 y=5 三类各 1 格
        for x in 5..=9 {
            tiles[(6 * 64 + x) as usize].occupancy = TileOccupancy::Road;
        }
        empty_zone_tile(&mut tiles, 5, 5, ZoneKind::Residential);
        empty_zone_tile(&mut tiles, 6, 5, ZoneKind::Commercial);
        empty_zone_tile(&mut tiles, 7, 5, ZoneKind::Industrial);
        let rng_u32 = vec![0u32; tiles.len()];
        for _ in 0..5 {
            zone_day_step(&mut tiles, &mut timers, &rng_u32, [40, 20, 20], 10);
        }
        for x in 5..=7 {
            assert_ne!(
                tiles[(5 * 64 + x) as usize].flags & TILE_FLAG_CONSTRUCTING,
                0,
                "第 5 次日结三类各开工 1 格：x={x}"
            );
        }
    }

    #[test]
    fn clear_zone_tile_reports_population_loss_only_when_settled() {
        let tiles = new_tiles();
        let mut settled = tiles[0].clone();
        settled.zone = Some(ZoneKind::Residential);
        settled.occupancy = TileOccupancy::Zone;
        settled.building_id = Some(9);
        settled.level = 1;
        let cleared = clear_zone_tile(&mut settled, 10);
        assert_eq!(cleared.population_delta, -10);
        assert!(settled.zone.is_none() && settled.building_id.is_none());

        let mut empty_zone = tiles[1].clone();
        empty_zone.zone = Some(ZoneKind::Commercial);
        empty_zone.occupancy = TileOccupancy::Zone;
        let c2 = clear_zone_tile(&mut empty_zone, 0);
        assert_eq!(c2.population_delta, 0);
    }
}
