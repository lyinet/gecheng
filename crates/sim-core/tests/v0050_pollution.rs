//! 0.0.5.0 切片 1：街心小公园、K1 污染场、存读档与回放。
mod common;

use common::{coal_plant, water_tower};
use sim_core::{
    clock::{TICKS_PER_DAY, TICKS_PER_MONTH},
    coord_to_index,
    game_data::RuleOverrides,
    save, SimEngine, INITIAL_TREASURY_CENTS,
};
use sim_protocol::types::{
    BendDirection::HorizontalFirst, CommandErrorCode, CommandResult, RejectedTile, ReplayEntry,
    SimCommand, TerrainKind, TileCoord, TileOccupancy, TileRejectReason, ZoneKind,
    TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
    TILE_FLAG_STALLED,
};

const SEED: [u8; 32] = [5; 32];
const CITY: &str = "pollution";

fn fresh() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).unwrap()
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn park(anchor: TileCoord) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "park_small".into(),
        anchor,
        rotation: 0,
    }
}

fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: HorizontalFirst,
    }
}

fn zone(zone: ZoneKind, start: TileCoord) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone,
        start,
        end: start,
    }
}

fn remove(start: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect { start, end: start }
}

fn budget(power: u8, water: u8) -> SimCommand {
    SimCommand::SetBudget {
        power: Some(power),
        water: Some(water),
    }
}

fn apply(city: &mut SimEngine, command: SimCommand) -> CommandResult {
    let (result, _) = city.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
    result
}

fn reject_park(city: &mut SimEngine, anchor: TileCoord) -> CommandResult {
    let command = park(anchor);
    let mut expected = city.state().clone();
    let seq = city.state_seq();
    expected.command_seq += 1;
    expected.replay_log.push(ReplayEntry {
        tick: expected.tick,
        command_seq: expected.command_seq,
        command: command.clone(),
    });
    let (result, dirty) = city.apply_command(command);
    assert!(!result.ok && result.accepted_tiles.is_empty() && dirty.is_empty());
    assert_eq!(result.total_cost_cents, 0);
    assert_eq!(city.state_seq(), seq);
    assert_eq!(city.state(), &expected, "拒绝只记流水");
    result
}

fn pollution(city: &SimEngine, x: i32, y: i32) -> u8 {
    city.pollution_at(coord_to_index(at(x, y)).unwrap())
        .unwrap()
}

fn roundtrip(city: &SimEngine) -> SimEngine {
    let bytes = save::encode_state_payload(city.state()).unwrap();
    let restored = SimEngine::from_state(save::decode_state_payload(&bytes).unwrap()).unwrap();
    assert_eq!(restored.compute_state_hash(), city.compute_state_hash());
    assert!(save::encode_state_payload(restored.state()).unwrap() == bytes);
    for index in 0..4096 {
        assert_eq!(
            restored.pollution_at(index),
            city.pollution_at(index),
            "格 {index}"
        );
        assert_eq!(
            restored.land_value_at(index),
            city.land_value_at(index),
            "格 {index} 的地价"
        );
    }
    restored
}

#[test]
fn park_charges_once_pays_full_upkeep_and_refunds_thirty_percent() {
    let mut city = fresh();
    apply(&mut city, budget(0, 0));
    let site = at(63, 63);
    let result = apply(&mut city, park(site));
    assert_eq!(result.accepted_tiles, [4095]);
    assert_eq!(result.total_cost_cents, 50_000);
    assert_eq!(city.state().treasury_cents, INITIAL_TREASURY_CENTS - 50_000);
    let tile = &city.state().tiles[4095];
    assert!(tile.is_anchor && tile.occupancy == TileOccupancy::Building);
    assert_eq!(tile.def_id.as_deref(), Some("park_small"));
    let id = tile.building_id.unwrap();
    city.step_ticks(TICKS_PER_MONTH);
    let grid = city.water_grid();
    assert!(grid.components.is_empty());
    assert_eq!((grid.water_supply, grid.water_demand), (0, 0));
    assert_eq!(grid.buildings[&id].component_id, None);
    let report = &city.state().monthly_records[0];
    assert_eq!(
        (report.road_upkeep_cents, report.net_cents),
        (2_000, -2_000)
    );
    assert_eq!(city.state().treasury_cents, INITIAL_TREASURY_CENTS - 52_000);
    assert_eq!(apply(&mut city, remove(site)).total_cost_cents, -15_000);
    assert_eq!(city.state().treasury_cents, INITIAL_TREASURY_CENTS - 37_000);
    assert_eq!(city.state().tiles[4095].occupancy, TileOccupancy::Empty);
    assert!(!city.state().building_order.by_id.contains_key(&id));
    city.step_ticks(TICKS_PER_MONTH);
    assert_eq!(city.state().monthly_records[1].road_upkeep_cents, 0);
}

#[test]
fn unaffordable_or_bankrupt_park_is_atomic() {
    for balance in [49_999, 0, -1] {
        let mut state = fresh().state().clone();
        state.treasury_cents = balance;
        let mut city = SimEngine::from_state(state).unwrap();
        let expected = if balance <= 0 {
            CommandErrorCode::Bankrupt
        } else {
            CommandErrorCode::InsufficientFunds {
                needed_cents: 50_000,
                available_cents: balance,
            }
        };
        assert_eq!(reject_park(&mut city, at(0, 0)).error, Some(expected));
    }
}

#[test]
fn park_requires_an_empty_plain_tile_in_bounds() {
    use TileRejectReason::{InvalidTerrain, Occupied, OutOfBounds};
    let mut state = fresh().state().clone();
    state.tiles[0].terrain = TerrainKind::Water;
    state.tiles[1].terrain = TerrainKind::Mountain;
    let mut city = SimEngine::from_state(state).unwrap();
    apply(&mut city, road(at(2, 0), at(2, 0)));
    apply(&mut city, zone(ZoneKind::Residential, at(3, 0)));
    apply(&mut city, coal_plant(4, 0));
    apply(&mut city, park(at(6, 0)));
    for (coord, reason) in [
        (at(0, 0), InvalidTerrain),
        (at(1, 0), InvalidTerrain),
        (at(2, 0), Occupied),
        (at(3, 0), Occupied),
        (at(5, 1), Occupied),
        (at(6, 0), Occupied),
        (at(-1, 0), OutOfBounds),
        (at(0, 64), OutOfBounds),
    ] {
        let result = reject_park(&mut city, coord);
        assert!(matches!(
            result.error,
            Some(CommandErrorCode::InvalidArgument { .. })
        ));
        assert_eq!(
            result.rejected_tiles,
            [RejectedTile {
                index: coord_to_index(coord),
                coord,
                reason
            }]
        );
    }
}

#[test]
fn home_next_to_coal_and_park_changes_only_at_k1_even_across_save_and_replay() {
    let mut city = fresh();
    apply(&mut city, coal_plant(0, 0));
    apply(&mut city, road(at(2, 1), at(4, 1)));
    apply(&mut city, water_tower(4, 0));
    apply(&mut city, zone(ZoneKind::Residential, at(2, 0)));
    city.step_ticks(16 * TICKS_PER_DAY);
    assert_eq!(city.state().tiles[2].def_id.as_deref(), Some("res_lv1"));
    assert_eq!(city.state().population, 10);
    assert_eq!(pollution(&city, 2, 0), 63);
    assert!(city.state().pollution_sources.is_none());
    city = roundtrip(&city);

    let site = at(3, 0);
    for (command, before, after) in [(park(site), 63, 59), (remove(site), 59, 63)] {
        apply(&mut city, command);
        assert!(city.state().pollution_sources.is_some());
        assert_eq!(pollution(&city, 2, 0), before);
        city = roundtrip(&city);
        city.step_ticks(TICKS_PER_DAY - 1);
        assert_eq!(pollution(&city, 2, 0), before);
        city.step_ticks(1);
        assert_eq!(pollution(&city, 2, 0), after);
        assert!(city.state().pollution_sources.is_none());
    }
    for _ in 0..2 {
        let mut replay = SimEngine::replay_from_seed(SEED, CITY, city.export_replay()).unwrap();
        assert_eq!(pollution(&replay, 2, 0), 59);
        replay.step_ticks(city.state().tick - replay.state().tick);
        assert_eq!(pollution(&replay, 2, 0), 63);
        assert_eq!(replay.compute_state_hash(), city.compute_state_hash());
    }
}

#[test]
fn coal_uses_nearest_tile_once_and_emits_at_zero_budget() {
    let mut city = fresh();
    apply(&mut city, budget(0, 0));
    apply(&mut city, coal_plant(0, 0));
    city.step_ticks(TICKS_PER_DAY - 1);
    assert_eq!(pollution(&city, 0, 0), 0);
    assert!(
        city.state().pollution_sources.is_none(),
        "首次 K1 前可由时钟还原"
    );
    city = roundtrip(&city);
    city.step_ticks(1);
    for (x, y, value) in [
        (0, 0, 70),
        (1, 0, 70),
        (0, 1, 70),
        (1, 1, 70),
        (2, 2, 56),
        (10, 1, 7),
        (11, 1, 0),
        (63, 0, 0),
    ] {
        assert_eq!(pollution(&city, x, y), value);
    }
    assert_eq!(city.pollution_at(4096), None);
    apply(&mut city, park(at(5, 1)));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(pollution(&city, 1, 0), 70); // 公园 d = 5
    assert_eq!(pollution(&city, 1, 1), 69); // 公园 d = 4
    assert_eq!(pollution(&city, 5, 1), 37); // 公园 d = 0，电站 d = 4
    let id = city.state().tiles[0].building_id.unwrap();
    assert_eq!(city.building_pollution(id), Some(69)); // 279 / 4
    apply(&mut city, remove(at(1, 1)));
    city = roundtrip(&city);
    assert_eq!(city.building_pollution(id), None);
    assert_eq!(pollution(&city, 1, 1), 69);
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(pollution(&city, 1, 1), 0);
}

#[test]
fn projected_coal_distance_matches_nearest_of_four_tiles_across_the_map() {
    for (x, y) in [(28, 40), (62, 62)] {
        let mut city = fresh();
        apply(&mut city, coal_plant(x, y));
        city.step_ticks(TICKS_PER_DAY);
        let footprint = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
        for index in 0..4096 {
            let tile = sim_core::index_to_coord(index);
            let distance = footprint
                .iter()
                .map(|(cx, cy)| tile.x.abs_diff(*cx) + tile.y.abs_diff(*cy))
                .min()
                .unwrap();
            let expected = 70u32.saturating_sub(7 * distance) as u8;
            assert_eq!(city.pollution_at(index), Some(expected), "{tile:?}");
        }
    }
}

#[test]
fn park_kernel_caps_at_twenty_and_clamping_follows_all_contributions() {
    let mut city = fresh();
    apply(&mut city, coal_plant(0, 0));
    apply(&mut city, park(at(3, 0)));
    apply(&mut city, park(at(2, 1)));
    apply(&mut city, park(at(63, 63)));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(pollution(&city, 2, 0), 58); // 63 - min(16 + 16, 20) / 4
    assert_eq!(pollution(&city, 0, 0), 66); // 两个公园 d = 3，合计 16
    assert_eq!(pollution(&city, 63, 63), 0);
    apply(&mut city, coal_plant(4, 0));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(pollution(&city, 2, 0), 100); // 63 + 56 - 5，再夹取
    assert_eq!(pollution(&city, 3, 6), 49); // 21 + 28
}

#[test]
fn park_bridges_power_at_k3_and_industry_emits_only_at_supplied_k1_even_in_grace() {
    let mut city = fresh();
    let bridge = at(2, 1);
    // 工业格距电站和公园均超过各自半径，水塔直接接触右侧路网。
    for command in [
        coal_plant(0, 0),
        park(bridge),
        road(at(3, 1), at(14, 1)),
        water_tower(14, 0),
        zone(ZoneKind::Industrial, at(13, 0)),
    ] {
        apply(&mut city, command);
    }
    city.step_ticks(15 * TICKS_PER_DAY);
    assert_eq!(city.state().tiles[13].def_id.as_deref(), Some("ind_lv1"));
    assert_eq!(pollution(&city, 13, 0), 0, "K1 先采样后落成");
    assert_eq!(city.land_value_at(13), Some(40));
    city = roundtrip(&city);
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(pollution(&city, 13, 0), 20);
    assert_eq!(city.land_value_at(13), Some(28));
    assert_eq!(pollution(&city, 14, 0), 16);
    assert_eq!(pollution(&city, 18, 0), 3);
    assert_eq!(pollution(&city, 19, 0), 0);

    for (command, flags, value) in [
        (remove(bridge), TILE_FLAG_NO_POWER, 0),
        (park(bridge), 0, 20),
        (budget(100, 0), TILE_FLAG_NO_WATER, 0),
        (budget(0, 0), TILE_FLAG_NO_WATER | TILE_FLAG_NO_POWER, 0),
        (budget(100, 100), 0, 20),
    ] {
        let before = pollution(&city, 13, 0);
        let before_land_value = city.land_value_at(13);
        let topology_change = !matches!(command, SimCommand::SetBudget { .. });
        apply(&mut city, command);
        assert_eq!(city.state().power_topology_dirty, topology_change);
        city.step_ticks(1);
        assert!(!city.state().power_topology_dirty);
        assert_eq!(city.state().tiles[13].flags, flags);
        assert_eq!(pollution(&city, 13, 0), before);
        assert_eq!(city.land_value_at(13), before_land_value);
        city = roundtrip(&city);
        city.step_ticks(TICKS_PER_DAY - 1);
        assert_eq!(pollution(&city, 13, 0), value);
        assert_eq!(
            city.land_value_at(13),
            Some(if value == 20 { 28 } else { 40 })
        );
    }
}

// 预置未开放的等级和 AI 建筑，仍由 K3 实际分配水电，不改变 E4 或建造权限。
fn with_load(def_id: &str, level: u8, flags: u8) -> SimEngine {
    let mut city = fresh();
    apply(&mut city, coal_plant(0, 0));
    apply(&mut city, road(at(2, 1), at(16, 1)));
    apply(&mut city, water_tower(14, 0));
    let def = city.game_data().find_building(def_id).unwrap();
    let mut state = city.state().clone();
    let id = state.next_entity_id;
    state.next_entity_id += 1;
    for y in 0..i32::from(def.footprint[1]) {
        for x in 0..i32::from(def.footprint[0]) {
            let index = coord_to_index(at(15 + x, 2 + y)).unwrap();
            let tile = &mut state.tiles[usize::from(index)];
            tile.occupancy = TileOccupancy::Building;
            tile.level = level;
            tile.def_id = Some(def_id.into());
            tile.building_id = Some(id);
            tile.is_anchor = x == 0 && y == 0;
            tile.flags = flags;
        }
    }
    SimEngine::from_state(state).unwrap()
}

#[test]
fn higher_industry_and_ai_use_catalog_kernels_and_full_utility_allocations() {
    for (def_id, level, intensity, edge_x, edge_value) in [
        ("ind_lv2", 2, 30, 20, 5),
        ("ind_lv3", 3, 40, 20, 6),
        ("ai_auto_factory", 1, 30, 21, 5),
        ("ai_compute_center", 1, 2, 17, 1),
    ] {
        let mut city = with_load(def_id, level, 0);
        city.step_ticks(TICKS_PER_DAY);
        assert_eq!(pollution(&city, 15, 2), intensity, "{def_id}");
        assert_eq!(pollution(&city, edge_x, 2), edge_value, "{def_id}");
        assert_eq!(pollution(&city, edge_x + 1, 2), 0);
        for command in [budget(0, 100), budget(100, 0)] {
            apply(&mut city, command);
            city.step_ticks(TICKS_PER_DAY);
            assert_eq!(pollution(&city, 15, 2), 0, "{def_id}");
        }
    }
}

#[test]
fn incomplete_stalled_and_abandoned_industry_do_not_emit() {
    for flag in [
        TILE_FLAG_CONSTRUCTING,
        TILE_FLAG_STALLED,
        TILE_FLAG_ABANDONED,
    ] {
        let mut city = with_load("ind_lv1", 1, flag);
        city.step_ticks(TICKS_PER_DAY);
        assert_eq!(pollution(&city, 15, 2), 0);
    }
}

#[test]
fn legacy_e3_treats_industry_as_watered_but_still_requires_power() {
    let mut city = SimEngine::new_with_rules(SEED, CITY, RuleOverrides { e3: Some(true) }).unwrap();
    apply(&mut city, coal_plant(0, 0));
    apply(&mut city, road(at(2, 1), at(13, 1)));
    apply(&mut city, zone(ZoneKind::Industrial, at(13, 0)));
    city.step_ticks(16 * TICKS_PER_DAY);
    assert_eq!(pollution(&city, 13, 0), 20);
    apply(&mut city, budget(0, 100));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(pollution(&city, 13, 0), 0);
}

#[test]
fn only_unrecoverable_daily_sources_need_save_bytes_and_do_not_drive_future_ticks() {
    let mut city = fresh();
    apply(&mut city, coal_plant(0, 0));
    city.step_ticks(TICKS_PER_DAY);
    let bytes = save::encode_state_payload(city.state()).unwrap();
    assert!(!std::str::from_utf8(&bytes)
        .unwrap()
        .contains("pollution_sources"));
    let old = save::decode_state_payload(&bytes).unwrap();
    assert!(save::encode_state_payload(&old).unwrap() == bytes);
    apply(&mut city, park(at(3, 0)));
    let mut without_snapshot = city.state().clone();
    assert!(without_snapshot.pollution_sources.take().is_some());
    let mut rebuilt = SimEngine::from_state(without_snapshot).unwrap();
    assert_eq!(pollution(&city, 2, 0), 63);
    assert_eq!(pollution(&rebuilt, 2, 0), 59);
    assert_eq!(city.compute_state_hash(), rebuilt.compute_state_hash());
    city.step_ticks(TICKS_PER_DAY);
    rebuilt.step_ticks(TICKS_PER_DAY);
    assert_eq!(pollution(&city, 2, 0), 59);
    assert_eq!(city.state(), rebuilt.state());
}

#[test]
fn invalid_saved_sources_are_rejected_before_rebuilding_the_field() {
    use serde_json::json;
    let mut city = fresh();
    city.step_ticks(TICKS_PER_DAY);
    let mut payload = serde_json::to_value(city.state()).unwrap();
    let plant = json!({"anchor": 0, "def_id": "power_coal_s"});
    payload["pollution_sources"] = json!([plant]);
    payload["tick"] = json!(TICKS_PER_DAY - 1);
    assert!(SimEngine::from_state(serde_json::from_value(payload.clone()).unwrap()).is_err());
    payload["tick"] = json!(TICKS_PER_DAY);
    for invalid in [
        json!([{"anchor": 4096, "def_id": "park_small"}]),
        json!([{"anchor": 63, "def_id": "power_coal_s"}]),
        json!([{"anchor": 4032, "def_id": "power_coal_s"}]),
        json!([{"anchor": 0, "def_id": "unknown"}]),
        json!([{"anchor": 0, "def_id": "water_tower_s"}]),
        json!([plant, plant]),
        json!([plant, {"anchor": 65, "def_id": "park_small"}]),
    ] {
        payload["pollution_sources"] = invalid;
        let state = serde_json::from_value(payload.clone()).unwrap();
        assert!(SimEngine::from_state(state).is_err());
    }
}

#[test]
fn rebuilding_earlier_park_restores_sources_despite_new_construction_order() {
    let mut city = fresh();
    let first = at(61, 62);
    apply(&mut city, coal_plant(62, 62));
    apply(&mut city, park(first));
    apply(&mut city, park(at(63, 61)));
    city.step_ticks(TICKS_PER_DAY);
    let before = pollution(&city, 63, 63);
    assert_eq!(city.land_value_at(4095), Some(21)); // 40 + (8 + 12) - 39
    apply(&mut city, remove(first));
    let saved = city.state().pollution_sources.clone().unwrap();
    reject_park(&mut city, at(63, 63));
    apply(&mut city, park(at(50, 50)));
    assert_eq!(city.state().pollution_sources.as_ref(), Some(&saved));
    city = roundtrip(&city);
    assert_eq!(pollution(&city, 63, 63), before);
    apply(&mut city, remove(at(50, 50)));
    apply(&mut city, park(first));
    assert!(city.state().pollution_sources.is_none());
    assert_eq!(city.land_value_at(4095), Some(21));
    assert_eq!(pollution(&roundtrip(&city), 63, 63), before);
}

#[test]
fn industry_load_shedding_on_k1_uses_current_allocation_and_recovers_midday() {
    let mut city = with_load("ind_lv3", 3, 0);
    let index = usize::from(coord_to_index(at(15, 2)).unwrap());
    city.step_ticks(2 * TICKS_PER_DAY - 1);
    assert_eq!(pollution(&city, 15, 2), 40);
    // 电力 10 < 14，供水 6 < 8。各自仍有非零余量，均不能部分供给。
    apply(&mut city, budget(1, 100));
    city.step_ticks(1);
    assert_eq!(city.state().tiles[index].flags, TILE_FLAG_NO_POWER);
    assert_eq!(pollution(&city, 15, 2), 0);
    apply(&mut city, budget(100, 100));
    city.step_ticks(1);
    assert_eq!(city.state().tiles[index].flags, 0);
    assert!(city.state().pollution_sources.is_some());
    city = roundtrip(&city);
    assert_eq!(pollution(&city, 15, 2), 0);
    apply(&mut city, budget(100, 1));
    city.step_ticks(1);
    assert_eq!(city.state().tiles[index].flags, TILE_FLAG_NO_WATER);
    assert!(city.state().pollution_sources.is_none());
    city.step_ticks(TICKS_PER_DAY - 2);
    assert_eq!(pollution(&city, 15, 2), 0);
}

#[test]
fn batched_and_single_ticks_agree_during_grace_with_an_unserved_new_industry() {
    let mut city = fresh();
    apply(&mut city, road(at(1, 0), at(1, 0)));
    apply(&mut city, zone(ZoneKind::Industrial, at(0, 0)));
    let mut single = city.clone();
    for ticks in [15 * TICKS_PER_DAY, 1, TICKS_PER_DAY - 1] {
        city.step_ticks(ticks);
        for _ in 0..ticks {
            single.step_ticks(1);
        }
        assert_eq!(city.state(), single.state());
        assert_eq!(pollution(&city, 0, 0), 0);
        assert_eq!(pollution(&single, 0, 0), 0);
        city = roundtrip(&city);
    }
    assert_eq!(city.state().tiles[0].def_id.as_deref(), Some("ind_lv1"));
    assert_eq!(
        city.state().tiles[0].flags,
        TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER
    );
}
