//! §9.5 结构校验。先检查所有索引，再用受信任的内嵌建筑定义核对占地和引用。

use std::collections::BTreeSet;

use crate::{clock, command, game_data::GameData, growth, map, preset_maps, state, SimState};
use sim_protocol::{
    check_safe_i64, check_safe_u64, TerrainKind, TileCoord, TileOccupancy, TileSnapshot,
    TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
    TILE_FLAG_STALLED,
};

impl SimState {
    pub(crate) fn validate_basics(&self) -> Result<(), String> {
        if state::normalize_city_name(&self.city_name)? != self.city_name {
            return Err("城市名未规范化".into());
        }
        let preset = preset_maps::lookup(&self.map_id)?;
        if self.tiles.len() != map::COUNT
            || self
                .tiles
                .iter()
                .enumerate()
                .any(|(i, t)| usize::from(t.index) != i)
            || self
                .zone_timers
                .keys()
                .any(|&i| usize::from(i) >= map::COUNT)
        {
            return Err("地图尺寸或地块下标不合法".into());
        }
        // 旧档可在 plain 上手工设置地形。新预设建拆均不改变地形，连同占用格一起核对。
        if preset.id != preset_maps::PLAIN
            && self
                .tiles
                .iter()
                .any(|tile| tile.terrain != preset.terrain_at(tile.index))
        {
            return Err("地块地形与地图预设不符".into());
        }
        // 64 位块号，每块 16 个 u32。set_word_pos 会静默截掉更高位。
        if self.rng.word_pos >= 1 << 68 {
            return Err("随机数游标越界".into());
        }
        Ok(())
    }
}

fn valid_non_building(state: &SimState, tile: &TileSnapshot) -> bool {
    if tile.building_id.is_some() || tile.rotation != 0 {
        return false;
    }
    let def = match tile.occupancy {
        TileOccupancy::Empty | TileOccupancy::Zone => {
            let zoned = tile.occupancy == TileOccupancy::Zone;
            return tile.zone.is_some() == zoned
                && tile.def_id.is_none()
                && tile.level == 0
                && !tile.is_anchor
                && (tile.flags == 0 || (zoned && tile.flags == TILE_FLAG_CONSTRUCTING));
        }
        TileOccupancy::Road => {
            if tile.road_mask != command::compute_road_mask(&state.tiles, tile.index) {
                return false;
            }
            command::ROAD_BASIC_DEF_ID
        }
        TileOccupancy::PowerLine => command::POWER_LINE_DEF_ID,
        TileOccupancy::Building => return false,
    };
    tile.def_id.as_deref() == Some(def)
        && tile.zone.is_none()
        && tile.level == 1
        && tile.is_anchor
        && tile.flags == 0
}

/// 同时用于当前地图和有待刷新时保存的上次 K3 输入。
pub(crate) fn validate_network(state: &SimState, data: &GameData) -> Result<(), String> {
    state.validate_basics()?;
    if state.budget_power > 100
        || state.budget_water > 100
        || state.next_entity_id == 0
        || check_safe_u64(state.next_entity_id).is_err()
    {
        return Err("水电拨款或实体序号越界".into());
    }
    let mut covered = [false; map::COUNT];
    let mut ids = BTreeSet::new();
    let mut sequences = BTreeSet::new();
    for tile in &state.tiles {
        let invalid = || format!("地块 {} 的占用或建筑引用不合法", tile.index);
        if tile.rotation > 3
            || tile.road_mask > 15
            || (tile.terrain != TerrainKind::Plain && tile.occupancy != TileOccupancy::Empty)
        {
            return Err(invalid());
        }
        if tile.occupancy != TileOccupancy::Building {
            if !valid_non_building(state, tile) {
                return Err(invalid());
            }
            continue;
        }
        // 锚点总在左上角。非锚点只有被先前的锚点完整覆盖才合法。
        if !tile.is_anchor {
            if !covered[usize::from(tile.index)] {
                return Err(invalid());
            }
            continue;
        }
        let id = tile.building_id.ok_or_else(invalid)?;
        let seq = *state.building_order.by_id.get(&id).ok_or_else(invalid)?;
        let def = tile
            .def_id
            .as_deref()
            .and_then(|name| data.find_building(name))
            .ok_or_else(invalid)?;
        if id >= state.next_entity_id
            || !ids.insert(id)
            || seq == 0
            || seq > state.building_order.last_seq
            || !sequences.insert(seq)
        {
            return Err(invalid());
        }
        if let Some(zone) = tile.zone {
            if id != u64::from(tile.index) + 1
                || !(1..=3).contains(&tile.level)
                || def.def_id != growth::level_def_id(zone, tile.level)
                || tile.rotation != 0
                || tile.flags
                    & !(TILE_FLAG_NO_POWER
                        | TILE_FLAG_NO_WATER
                        | TILE_FLAG_ABANDONED
                        | TILE_FLAG_STALLED)
                    != 0
            {
                return Err(invalid());
            }
        } else {
            let allowed_flags = match def.def_id.as_str() {
                command::COMPUTE_CENTER_DEF_ID => TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER,
                command::AUTO_FACTORY_DEF_ID => {
                    TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER | TILE_FLAG_STALLED
                }
                _ => 0,
            };
            if id <= map::COUNT as u64
                || !command::is_placeable_building(&def.def_id)
                || tile.level != 1
                || tile.flags & !allowed_flags != 0
            {
                return Err(invalid());
            }
        }
        let anchor = map::index_to_coord(tile.index);
        for dy in 0..def.footprint[1] {
            for dx in 0..def.footprint[0] {
                let pos = TileCoord {
                    x: anchor.x + i32::from(dx),
                    y: anchor.y + i32::from(dy),
                };
                let index = usize::from(map::coord_to_index(pos).ok_or_else(invalid)?);
                let other = &state.tiles[index];
                if std::mem::replace(&mut covered[index], true)
                    || other.occupancy != TileOccupancy::Building
                    || other.building_id != Some(id)
                    || other.is_anchor != (other.index == tile.index)
                    || other.def_id != tile.def_id
                    || other.rotation != tile.rotation
                    || other.level != tile.level
                    || other.zone != tile.zone
                    || other.flags != tile.flags
                {
                    return Err(invalid());
                }
            }
        }
    }
    if ids.len() != state.building_order.by_id.len() {
        return Err("落成序号引用不存在的建筑".into());
    }
    Ok(())
}

fn validate_growth(state: &SimState, data: &GameData) -> Result<(), String> {
    let mut population = 0;
    let mut zones = 0;
    for tile in &state.tiles {
        let constructing = tile.flags & TILE_FLAG_CONSTRUCTING != 0;
        if let Some(timer) = state.zone_timers.get(&tile.index) {
            if tile.occupancy != TileOccupancy::Zone
                || tile.zone != Some(timer.zone)
                || timer.construct_days >= growth::CONSTRUCT_DAYS
                || (constructing && timer.ready_days != 0)
                || (!constructing && timer.construct_days != 0)
            {
                return Err("区划计时器不合法".into());
            }
        } else if constructing {
            return Err("施工地块缺少计时器".into());
        }
        let (Some(id), Some(_)) = (tile.building_id, tile.zone) else {
            continue;
        };
        zones += 1;
        let residents = *state
            .resident_by_building
            .get(&id)
            .ok_or("区划建筑缺少入住记录")?;
        let def = tile
            .def_id
            .as_deref()
            .and_then(|name| data.find_building(name))
            .ok_or("区划建筑定义不合法")?;
        if residents > def.residents || (tile.flags & TILE_FLAG_ABANDONED != 0 && residents != 0) {
            return Err("建筑入住人数不合法".into());
        }
        population += i64::from(residents);
    }
    if zones != state.resident_by_building.len() || population != i64::from(state.population) {
        return Err("入住记录与人口不符".into());
    }
    let mut seen = BTreeSet::new();
    for (counters, limit) in [
        (&state.good_days_by_building, growth::UPGRADE_DAYS),
        (&state.bad_days_by_building, growth::ABANDON_DAYS),
        (&state.recover_days_by_building, growth::RECOVER_DAYS),
    ] {
        for (&id, &days) in counters {
            if !seen.insert(id)
                || !(1..limit).contains(&days)
                || !state.resident_by_building.contains_key(&id)
            {
                return Err("建筑连续天数不合法".into());
            }
        }
    }
    Ok(())
}

fn validate_finance(state: &SimState) -> Result<(), String> {
    let months = state.tick / clock::TICKS_PER_MONTH;
    let records = &state.monthly_records;
    if records.len() as u64 != months.min(clock::MONTHS_PER_YEAR)
        || state.last_month_net_cents != records.last().map_or(0, |r| r.net_cents)
        || [state.tax_r, state.tax_c, state.tax_i]
            .into_iter()
            .any(|v| v > 20)
        || [
            state.acc_tax_r,
            state.acc_tax_c,
            state.acc_tax_i,
            state.acc_tax_ai,
            state.acc_upkeep,
        ]
        .into_iter()
        .any(|v| v < 0)
        || check_safe_i64(state.treasury_cents).is_err()
    {
        return Err("税率、国库、累加器或月报不合法".into());
    }
    for (i, record) in records.iter().rev().enumerate() {
        let date = clock::tick_to_date((months - i as u64 - 1) * clock::TICKS_PER_MONTH);
        let [r, c, i, ai, upkeep] = [
            record.residential_tax_cents,
            record.commercial_tax_cents,
            record.industrial_tax_cents,
            record.ai_tax_cents,
            record.road_upkeep_cents,
        ];
        if (record.year, record.month) != (date.year, date.month)
            || [r, c, i, ai, upkeep]
                .into_iter()
                .any(|v| v < 0 || check_safe_i64(v).is_err())
            || check_safe_i64(record.net_cents).is_err()
            || r + c + i + ai - upkeep != record.net_cents
        {
            return Err("月报日期或收支不符".into());
        }
    }
    Ok(())
}

pub(super) fn validate_state(state: &SimState, data: &GameData) -> Result<(), String> {
    let date = clock::tick_to_date(state.tick);
    if state.tick / clock::TICKS_PER_YEAR >= u64::from(u32::MAX)
        || (state.year, state.month, state.day) != (date.year, date.month, date.day)
        || state.last_proposal_tick > state.tick
        || check_safe_u64(state.command_seq).is_err()
        || check_safe_u64(state.proposal_seq).is_err()
        || (data.e3_enabled() && state.water_dirty())
    {
        return Err("时钟、指令序号或调度标记不合法".into());
    }
    validate_network(state, data)?;
    validate_growth(state, data)?;
    validate_finance(state)
}
