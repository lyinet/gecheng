//! 0.0.2.0 切片 3：电网 K3、运转口径、断电标志和 D-T-30。

use sim_core::{coord_to_index, save, SimEngine};
use sim_protocol::types::{
    BendDirection::HorizontalFirst, SimCommand, TileCoord, ZoneKind, TILE_FLAG_CONSTRUCTING,
    TILE_FLAG_NO_POWER,
};

const SEED: [u8; 32] = [0x21; 32];

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: HorizontalFirst,
    }
}

fn zone(kind: ZoneKind, x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone: kind,
        start: at(x, y),
        end: at(x, y),
    }
}

fn plant(x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "power_coal_s".to_string(),
        anchor: at(x, y),
        rotation: 0,
    }
}

fn bulldoze(x: i32, y: i32) -> SimCommand {
    SimCommand::BulldozeRect {
        start: at(x, y),
        end: at(x, y),
    }
}

fn apply(engine: &mut SimEngine, command: SimCommand) {
    let (result, _) = engine.apply_command(command);
    assert!(result.ok, "{result:?}");
}

fn tile(engine: &SimEngine, x: i32, y: i32) -> &sim_protocol::types::TileSnapshot {
    &engine.state().tiles[usize::from(coord_to_index(at(x, y)).unwrap())]
}

fn powered_city() -> SimEngine {
    let mut engine = SimEngine::new_from_seed(SEED).unwrap();
    apply(&mut engine, plant(0, 0));
    apply(&mut engine, road(at(2, 1), at(6, 1)));
    apply(&mut engine, zone(ZoneKind::Residential, 2, 0));
    apply(&mut engine, zone(ZoneKind::Residential, 5, 0));
    apply(&mut engine, zone(ZoneKind::Commercial, 4, 2));
    engine
}

#[test]
fn e2_is_closed_and_new_city_starts_with_a_clean_empty_cache() {
    let engine = SimEngine::new_from_seed(SEED).unwrap();
    assert!(engine
        .game_data()
        .rules_profile
        .iter()
        .any(|rule| rule.id == "E2" && !rule.enabled));
    assert!(!engine.state().power_topology_dirty);
    assert!(!engine.state().power_capacity_dirty);
    assert_eq!(engine.hud_snapshot().power_supply, 0);
}

#[test]
fn outage_flags_change_on_next_tick_and_clear_after_reconnection() {
    let mut engine = powered_city();
    engine.step_ticks(15 * 10 + 1);
    assert_eq!(engine.hud_snapshot().population, 20);
    assert_eq!(tile(&engine, 5, 0).flags & TILE_FLAG_NO_POWER, 0);

    apply(&mut engine, bulldoze(3, 1));
    assert_eq!(tile(&engine, 5, 0).flags & TILE_FLAG_NO_POWER, 0);
    let dirty = engine.step_ticks(1);
    assert!(dirty
        .iter()
        .any(|tile| tile.index == coord_to_index(at(5, 0)).unwrap()));
    assert_ne!(tile(&engine, 5, 0).flags & TILE_FLAG_NO_POWER, 0);
    // 断电保留常住人口，只有仍在供电的另一栋住宅参与需求和计税。
    assert_eq!(engine.hud_snapshot().population, 20);
    assert_eq!(engine.hud_snapshot().demand_r, 34);

    apply(&mut engine, road(at(3, 1), at(3, 1)));
    engine.step_ticks(1);
    assert_eq!(tile(&engine, 5, 0).flags & TILE_FLAG_NO_POWER, 0);
}

#[test]
fn zero_demand_power_plant_never_gets_no_power_flag() {
    let mut engine = SimEngine::new_from_seed(SEED).unwrap();
    apply(&mut engine, plant(0, 0));
    apply(
        &mut engine,
        SimCommand::SetBudget {
            power: Some(0),
            water: None,
        },
    );
    engine.step_ticks(1);
    for tile in engine
        .state()
        .tiles
        .iter()
        .filter(|tile| tile.building_id.is_some())
    {
        assert_eq!(tile.flags & TILE_FLAG_NO_POWER, 0);
    }
}

#[test]
fn legacy_population_backfill_skips_constructing_homes_with_building_ids() {
    let mut engine = powered_city();
    engine.step_ticks(151);
    let settled_id = tile(&engine, 2, 0).building_id.unwrap();
    let mut state = engine.state().clone();
    // 模拟缺少逐栋记录的旧载荷，施工格仍带有住宅定义和建筑 ID。
    let unfinished = &mut state.tiles[usize::from(coord_to_index(at(5, 0)).unwrap())];
    unfinished.flags |= TILE_FLAG_CONSTRUCTING;
    state.population = 10;
    let mut legacy = serde_json::to_value(state).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("resident_by_building")
        .unwrap();
    let saved = save::decode_state_payload(&serde_json::to_vec(&legacy).unwrap()).unwrap();
    let mut loaded = SimEngine::from_state(saved).unwrap();
    let expected = [(settled_id, 10)].into();
    assert_eq!(loaded.state().resident_by_building, expected);
    assert_eq!(loaded.state().population, 10);
    loaded.step_ticks(1);
    assert_eq!(loaded.state().resident_by_building, expected);
    assert_eq!(loaded.state().population, 10);
    assert_eq!(
        loaded.state().acc_tax_r,
        engine.state().acc_tax_r + 10 * 2_000 * 9 * 100
    );
}

#[test]
fn unpowered_new_homes_do_not_move_in_and_grace_period_stops_new_starts() {
    let mut engine = SimEngine::new_from_seed(SEED).unwrap();
    apply(&mut engine, road(at(10, 10), at(12, 10)));
    apply(&mut engine, zone(ZoneKind::Residential, 11, 9));
    engine.step_ticks(15 * 10 + 1);
    assert!(tile(&engine, 11, 9).building_id.is_some());
    assert_eq!(engine.hud_snapshot().population, 0);
    assert_ne!(tile(&engine, 11, 9).flags & TILE_FLAG_NO_POWER, 0);

    engine.step_ticks(90 * 10 - engine.state().tick);
    apply(&mut engine, zone(ZoneKind::Residential, 12, 9));
    engine.step_ticks(60);
    assert!(tile(&engine, 12, 9).building_id.is_none());
}

#[test]
fn monthly_tax_accumulator_counts_only_running_ticks_and_plant_upkeep() {
    let mut engine = powered_city();
    engine.step_ticks(15 * 10 + 1);
    let mut prepared = engine.state().clone();
    prepared.acc_tax_r = 0;
    prepared.acc_upkeep = 0;
    let mut engine = SimEngine::from_state(prepared).unwrap();
    engine.step_ticks(5);
    let expected_residential = 5i64 * 20 * 2_000 * 9 * 100;
    assert_eq!(engine.state().acc_tax_r, expected_residential);

    apply(&mut engine, bulldoze(3, 1));
    engine.step_ticks(5);
    assert_eq!(
        engine.state().acc_tax_r,
        expected_residential + 5 * 10 * 2_000 * 9 * 100
    );

    let mut plant_only = SimEngine::new_from_seed(SEED).unwrap();
    apply(&mut plant_only, plant(0, 0));
    plant_only.step_ticks(300);
    assert_eq!(
        plant_only.state().monthly_records[0].road_upkeep_cents,
        40_000
    );
}

#[test]
fn building_order_counter_and_each_sequence_are_hashed_and_roundtrip_deterministic() {
    let engine = SimEngine::new_from_seed(SEED).unwrap();
    let mut counter = engine.state().clone();
    counter.building_order.last_seq = 1;
    let counter_engine = SimEngine::from_state(counter).unwrap();
    assert_ne!(
        engine.compute_state_hash(),
        counter_engine.compute_state_hash()
    );

    let mut sequence = engine.state().clone();
    sequence.building_order.by_id.insert(99, 1);
    let sequence_engine = SimEngine::from_state(sequence).unwrap();
    assert_ne!(
        engine.compute_state_hash(),
        sequence_engine.compute_state_hash()
    );

    let payload = save::encode_state_payload(&counter_engine.state().clone()).unwrap();
    let loaded = SimEngine::from_state(save::decode_state_payload(&payload).unwrap()).unwrap();
    assert_eq!(
        loaded.compute_state_hash(),
        counter_engine.compute_state_hash()
    );
}

#[test]
fn save_resume_and_replay_keep_the_same_power_tick_result() {
    let mut engine = powered_city();
    engine.step_ticks(150);
    apply(&mut engine, bulldoze(3, 1));
    let saved =
        save::decode_state_payload(&save::encode_state_payload(engine.state()).unwrap()).unwrap();
    let mut loaded = SimEngine::from_state(saved).unwrap();
    engine.step_ticks(20);
    loaded.step_ticks(20);
    assert_eq!(engine.state(), loaded.state());
    assert_eq!(engine.compute_state_hash(), loaded.compute_state_hash());

    let stream = engine.export_replay().to_vec();
    let mut replay =
        SimEngine::replay_from_seed(SEED, engine.state().city_id.clone(), &stream).unwrap();
    replay.step_ticks(engine.state().tick - replay.state().tick);
    assert_eq!(replay.compute_state_hash(), engine.compute_state_hash());
}
