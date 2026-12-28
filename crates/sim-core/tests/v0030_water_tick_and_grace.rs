//! P0-13 供水 K3、开工、宽容期、运转、确定性与旧 E3 兼容性。
mod common;

use sha2::{Digest, Sha256};
use sim_core::{coord_to_index, game_data::RuleOverrides, hash, save, SimEngine};
use sim_protocol::types::{
    BendDirection::HorizontalFirst, SimCommand, TileCoord, TileSnapshot, ZoneKind,
    TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
    TILE_FLAG_STALLED,
};

const SEED: [u8; 32] = [0x31; 32];
const CITY: &str = "water-tick";

const LEGACY_E3: RuleOverrides = RuleOverrides { e3: Some(true) };
const HOME: TileCoord = TileCoord { x: 3, y: 0 };
const TOWER: TileCoord = TileCoord { x: 8, y: 0 };
const OUTAGE: u8 = TILE_FLAG_NO_WATER | TILE_FLAG_NO_POWER;

fn fresh() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).unwrap()
}

fn legacy_e3() -> SimEngine {
    SimEngine::new_with_rules(SEED, CITY, LEGACY_E3).unwrap()
}

fn tile(engine: &SimEngine, pos: TileCoord) -> &TileSnapshot {
    &engine.state().tiles[usize::from(coord_to_index(pos).unwrap())]
}

fn remove(pos: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect {
        start: pos,
        end: pos,
    }
}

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

fn tower(anchor: TileCoord) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "water_tower_s".into(),
        anchor,
        rotation: 0,
    }
}

fn zone(zone: ZoneKind, pos: TileCoord) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone,
        start: pos,
        end: pos,
    }
}

fn budget(water: u8) -> SimCommand {
    SimCommand::SetBudget {
        power: None,
        water: Some(water),
    }
}

fn apply(engine: &mut SimEngine, command: SimCommand) {
    let (result, _) = engine.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn district(engine: &mut SimEngine) {
    apply(engine, road(at(2, 1), at(8, 1)));
    apply(engine, zone(ZoneKind::Residential, HOME));
    apply(engine, zone(ZoneKind::Commercial, at(4, 0)));
    apply(engine, zone(ZoneKind::Industrial, at(5, 0)));
}

fn play_to_dirty_save(engine: &mut SimEngine) {
    apply(engine, common::coal_plant(0, 0));
    district(engine);
    engine.step_ticks(920);
    apply(engine, tower(TOWER));
    apply(engine, budget(0));
}

#[test]
fn legacy_e3_preserves_water_override_and_v5_state_hash() {
    let mut engine = legacy_e3();
    assert!(engine.game_data().e3_enabled());
    assert_ne!(
        engine.game_data().game_data_hash,
        fresh().game_data().game_data_hash
    );
    play_to_dirty_save(&mut engine);
    let payload = save::encode_state_payload(engine.state()).unwrap();
    let restored =
        SimEngine::from_state_with_rules(save::decode_state_payload(&payload).unwrap(), LEGACY_E3)
            .unwrap();
    let replay =
        SimEngine::replay_with_rules(SEED, CITY, engine.export_replay(), LEGACY_E3).unwrap();
    for city in [restored, replay] {
        assert!(city.game_data().e3_enabled());
        let hud = city.hud_snapshot();
        assert_eq!((hud.water_supply, hud.water_demand), (0, 0));
        assert!(!hud.water_outage);
        assert!(city.inspect_tile(3).unwrap().water.is_none());
        assert!(city.water_overlay().iter().all(|&cell| cell == 0));
        assert_eq!(city.compute_state_hash(), engine.compute_state_hash());
    }
    // E3 只豁免供水。规则 5 按候选格抽随机数，结构 2 保存全部成长天数。
    assert_eq!(
        engine.compute_state_hash(),
        "fed910a3d31f64cb035ced7c6f45109d9335fc5caf17ec702842ab1a550bbd24"
    );
    // 内存载荷直接序列化 SimState，acc_tax_ai 和月报 ai_tax_cents 即使为零也会写入。
    // .simsave 信封仍省略这两个字段的零值，沿用旧档字节布局。
    assert_eq!(
        format!("{:x}", Sha256::digest(payload)),
        "520c1d8f8add9f238f7332f5335a5a632a40e0271b2cbe6c8ccd67c489520a53"
    );
}

fn taxes(engine: &SimEngine) -> (i64, i64, i64) {
    let state = engine.state();
    (state.acc_tax_r, state.acc_tax_c, state.acc_tax_i)
}

fn demands(engine: &SimEngine) -> (i8, i8, i8) {
    let hud = engine.hud_snapshot();
    (hud.demand_r, hud.demand_c, hud.demand_i)
}

fn assert_district(engine: &SimEngine, flags: u8, bad_days: u16) {
    for x in 3..=5 {
        let building = tile(engine, at(x, 0));
        assert_eq!(building.level, 1);
        assert_eq!(building.flags & OUTAGE, flags);
        assert_eq!(
            engine.state().bad_days(building.building_id.unwrap()),
            bad_days
        );
    }
}

#[test]
fn roads_tower_and_water_budget_only_change_outages_at_k3() {
    let mut engine = fresh();
    apply(&mut engine, common::coal_plant(0, 0));
    district(&mut engine);
    engine.step_ticks(152);
    assert_district(&engine, TILE_FLAG_NO_WATER, 0);
    let gap = at(7, 1);

    for (command, expected) in [
        (tower(TOWER), 0),
        (remove(gap), TILE_FLAG_NO_WATER),
        (road(gap, gap), 0),
        (budget(0), TILE_FLAG_NO_WATER),
        (budget(100), 0),
        (remove(TOWER), TILE_FLAG_NO_WATER),
    ] {
        let topology = !matches!(command, SimCommand::SetBudget { .. });
        apply(&mut engine, command);
        assert_eq!(engine.state().water_topology_dirty, topology);
        assert_eq!(engine.state().water_capacity_dirty, !topology);
        assert_district(&engine, expected ^ TILE_FLAG_NO_WATER, 0);
        let index = tile(&engine, HOME).index;
        let snapshot = engine.full_snapshot("test");
        assert_eq!(
            snapshot.tiles[usize::from(index)].flags,
            expected ^ TILE_FLAG_NO_WATER
        );
        let frame = engine.step_ticks_frame(1).unwrap();
        let published = frame.dirty_tiles.iter().find(|t| t.index == index).unwrap();
        assert_eq!(published.flags, expected);
        assert_district(&engine, expected, 0);
        assert!(!engine.state().water_topology_dirty);
        assert_eq!(tile(&engine, at(0, 0)).flags & TILE_FLAG_NO_WATER, 0);
        assert_eq!(tile(&engine, TOWER).flags & TILE_FLAG_NO_WATER, 0);
        engine.step_ticks(1); // 首次入住引起的容量重算
        assert!(!engine.state().water_capacity_dirty);
    }
    apply(&mut engine, budget(100));
    assert!(!engine.state().water_capacity_dirty);
}

#[test]
fn grace_ends_after_day_90_and_zones_are_abandoned_on_bad_day_60() {
    let mut engine = fresh();
    district(&mut engine);
    engine.step_ticks(50);
    apply(&mut engine, budget(0));
    engine.step_ticks(1);
    for x in 3..=5 {
        assert_eq!(tile(&engine, at(x, 0)).flags, TILE_FLAG_CONSTRUCTING);
    }
    engine.step_ticks(99);
    assert_district(&engine, 0, 0);
    assert!(engine.state().water_topology_dirty && engine.state().water_capacity_dirty);
    engine.step_ticks(1);
    assert_district(&engine, OUTAGE, 0);
    engine.step_ticks(749);
    assert_eq!(engine.state().tick, 900);
    assert_district(&engine, OUTAGE, 0);
    assert_eq!(engine.state().population, 0);
    assert_eq!(demands(&engine), (40, 20, 20));
    assert_eq!(taxes(&engine), (0, 0, 0));
    assert_eq!(engine.state().monthly_records.len(), 3);
    for month in &engine.state().monthly_records {
        assert_eq!(
            (
                month.residential_tax_cents,
                month.commercial_tax_cents,
                month.industrial_tax_cents
            ),
            (0, 0, 0)
        );
    }

    engine.step_ticks(9);
    assert_district(&engine, OUTAGE, 0);
    engine.step_ticks(1); // 执行 tick 909，第 91 次日结
    assert_district(&engine, OUTAGE, 1);
    apply(&mut engine, tower(TOWER));
    apply(&mut engine, budget(100));
    engine.step_ticks(10);
    assert_district(&engine, TILE_FLAG_NO_POWER, 2);
    assert_eq!(engine.state().population, 0);
    apply(&mut engine, budget(0));
    apply(&mut engine, common::coal_plant(0, 0));
    engine.step_ticks(570);
    assert_district(&engine, TILE_FLAG_NO_WATER, 59);
    engine.step_ticks(10);
    assert_district(&engine, TILE_FLAG_NO_WATER, 0);
    for x in 3..=5 {
        assert_ne!(tile(&engine, at(x, 0)).flags & TILE_FLAG_ABANDONED, 0);
    }
    assert!(engine.state().power_topology_dirty && engine.state().water_topology_dirty);
    assert_eq!(engine.state().population, 0);

    let id = tile(&engine, HOME).building_id.unwrap();
    apply(&mut engine, remove(HOME));
    assert_eq!(engine.state().bad_days(id), 0);
    assert!(engine.state().water_topology_dirty);
    assert_eq!(tile(&engine, HOME).flags, 0);
    apply(&mut engine, budget(100));
    engine.step_ticks(10);
    assert_eq!(tile(&engine, HOME).flags, 0);
    assert!(engine.state().bad_days_by_building.is_empty());
}

#[test]
fn after_grace_requires_both_networks_and_an_adjacent_sourced_road_but_no_margin() {
    let mut engine = fresh();
    engine.step_ticks(900);
    apply(&mut engine, common::coal_plant(0, 0));
    apply(&mut engine, road(at(2, 1), at(5, 1)));
    apply(&mut engine, road(at(7, 0), at(7, 0)));
    apply(&mut engine, tower(at(6, 0)));
    let pos = at(5, 0);
    apply(&mut engine, zone(ZoneKind::Residential, pos));
    engine.step_ticks(50);
    assert_eq!(
        tile(&engine, pos).flags,
        0,
        "直接邻水塔的空区划仍需邻接有源道路"
    );

    apply(&mut engine, road(at(6, 1), at(6, 1)));
    apply(&mut engine, budget(0));
    engine.step_ticks(40);
    let index = tile(&engine, pos).index;
    assert_eq!(engine.state().zone_timers[&index].ready_days, 4);
    apply(&mut engine, remove(at(0, 0)));
    engine.step_ticks(50);
    assert_eq!(engine.state().zone_timers[&index].ready_days, 0);
    apply(&mut engine, common::coal_plant(0, 0));
    engine.step_ticks(50);
    assert_eq!(tile(&engine, pos).flags, TILE_FLAG_CONSTRUCTING);

    apply(&mut engine, remove(at(6, 0)));
    engine.step_ticks(100);
    let building = tile(&engine, pos);
    assert_eq!(building.level, 1, "施工中断水不阻碍落成");
    let id = building.building_id.unwrap();
    assert_eq!(building.flags, 0);
    assert_eq!(engine.state().bad_days(id), 0);
    engine.step_ticks(1);
    assert_eq!(tile(&engine, pos).flags, TILE_FLAG_NO_WATER);
    assert_eq!(engine.state().bad_days(id), 0);
    engine.step_ticks(9);
    assert_eq!(engine.state().bad_days(id), 1);
}

#[test]
fn only_running_ticks_count_toward_labor_jobs_and_monthly_taxes() {
    let mut engine = fresh();
    apply(&mut engine, common::coal_plant(0, 0));
    district(&mut engine);
    engine.step_ticks(150);
    assert_eq!(
        demands(&engine),
        (40, 20, 20),
        "未分配水量的商工不能提前营业"
    );
    engine.step_ticks(1);
    assert_eq!(taxes(&engine), (0, 0, 0));
    assert_eq!(engine.state().population, 0);
    apply(&mut engine, tower(TOWER));
    engine.step_ticks(1);
    assert_eq!(engine.state().population, 10);
    assert!(engine.state().water_capacity_dirty);
    assert_eq!(demands(&engine), (54, -4, -16));
    let running_tax = |ticks: i64| (ticks * 18_000_000, ticks * 21_600_000, ticks * 32_400_000);
    assert_eq!(taxes(&engine), running_tax(1));
    engine.step_ticks(1);
    apply(&mut engine, budget(0));
    assert_eq!(demands(&engine), (54, -4, -16));
    engine.step_ticks(5);
    assert_district(&engine, TILE_FLAG_NO_WATER, 0);
    assert_eq!(engine.hud_snapshot().population, 10);
    assert_eq!(
        demands(&engine),
        (40, 20, 20),
        "停摆住宅不计入劳动力，商工岗位归零"
    );
    assert_eq!(taxes(&engine), running_tax(2));

    apply(&mut engine, budget(100));
    engine.step_ticks(1);
    assert_eq!(engine.state().population, 10);
    assert_eq!(demands(&engine), (54, -4, -16));
    assert_eq!(taxes(&engine), running_tax(3));
    engine.step_ticks(141);
    let month = &engine.state().monthly_records[0];
    // tick 151..=299 中有 5 Tick 停水。
    let (r, c, i) = running_tax(144);
    assert_eq!(month.residential_tax_cents, r / 3_000_000);
    assert_eq!(month.commercial_tax_cents, c / 3_000_000);
    assert_eq!(month.industrial_tax_cents, i / 3_000_000);
    assert_eq!(
        taxes(&engine),
        (r % 3_000_000, c % 3_000_000, i % 3_000_000)
    );
}

fn roundtrip(engine: &SimEngine) -> SimEngine {
    let payload = save::encode_state_payload(engine.state()).unwrap();
    let decoded = save::decode_state_payload(&payload).unwrap();
    let restored = SimEngine::from_state(decoded).unwrap();
    assert_eq!(
        restored.game_data().game_data_hash,
        engine.game_data().game_data_hash
    );
    assert_eq!(restored.compute_state_hash(), engine.compute_state_hash());
    assert!(restored.state() == engine.state());
    restored
}

#[test]
fn dirty_saves_and_replay_preserve_water_rules_counters_and_continuation() {
    let mut engine = fresh();
    assert!(!engine.game_data().e3_enabled());
    assert_eq!(
        engine.game_data().game_data_hash,
        sim_core::game_data::GameData::load_embedded()
            .unwrap()
            .game_data_hash
    );
    play_to_dirty_save(&mut engine);
    assert!(engine.state().water_topology_dirty && engine.state().water_capacity_dirty);
    assert_district(&engine, TILE_FLAG_NO_WATER, 2);
    let mut restored = roundtrip(&engine);
    for city in [&mut engine, &mut restored] {
        city.step_ticks(10);
        assert_district(city, TILE_FLAG_NO_WATER, 3);
        apply(city, budget(100));
    }
    let mut replay = SimEngine::replay_from_seed(SEED, CITY, engine.export_replay()).unwrap();
    assert!(!replay.state().water_topology_dirty && replay.state().water_capacity_dirty);
    assert_district(&replay, TILE_FLAG_NO_WATER, 3);
    assert_eq!(
        replay.game_data().game_data_hash,
        engine.game_data().game_data_hash
    );
    assert_eq!(engine.compute_state_hash(), replay.compute_state_hash());
    let mut pending = roundtrip(&engine);
    assert!(!pending.state().water_topology_dirty && pending.state().water_capacity_dirty);
    let before = pending.compute_state_hash();
    let snapshot = pending.full_snapshot("test");
    let index = usize::from(coord_to_index(HOME).unwrap());
    assert_eq!(snapshot.tiles[index].flags, 0, "读档发布副本用重建后的水网");
    assert_eq!(pending.compute_state_hash(), before);
    assert_district(&pending, TILE_FLAG_NO_WATER, 3);
    for city in [&mut engine, &mut restored, &mut pending, &mut replay] {
        city.step_ticks(1);
        assert_district(city, 0, 3);
        assert_eq!(city.state().population, 10);
        city.step_ticks(9);
        assert_district(city, 0, 0);
        city.step_ticks(300);
    }
    for city in [restored, pending, replay] {
        assert_eq!(city.compute_state_hash(), engine.compute_state_hash());
    }
}

#[test]
fn each_dirty_bit_outage_and_bad_day_changes_the_hash() {
    let mut engine = fresh();
    play_to_dirty_save(&mut engine);
    let index = usize::from(coord_to_index(HOME).unwrap());
    let id = engine.state().tiles[index].building_id.unwrap();
    let original = engine.compute_state_hash();
    let check = |mutate: &dyn Fn(&mut sim_core::SimState)| {
        let mut state = engine.state().clone();
        mutate(&mut state);
        assert_ne!(
            hash::compute_state_hash(&state, &engine.game_data().game_data_hash),
            original
        );
    };
    check(&|s| s.water_topology_dirty = false);
    check(&|s| s.water_capacity_dirty = false);
    check(&|s| s.tiles[index].flags &= !TILE_FLAG_NO_WATER);
    check(&|s| *s.bad_days_by_building.get_mut(&id).unwrap() += 1);
}

#[test]
fn loading_a_clean_grid_with_stale_flags_schedules_repairs_for_k3() {
    let mut engine = fresh();
    district(&mut engine);
    engine.step_ticks(152);
    let mut state = engine.state().clone();
    assert!(!state.water_topology_dirty && !state.water_capacity_dirty);
    let home = usize::from(coord_to_index(HOME).unwrap());
    let road = usize::from(coord_to_index(at(3, 1)).unwrap());
    state.tiles[home].flags &= !TILE_FLAG_NO_WATER;
    state.tiles[road].flags |= TILE_FLAG_NO_WATER;
    let mut restored = SimEngine::from_state(state).unwrap();
    assert!(!restored.state().water_topology_dirty && restored.state().water_capacity_dirty);
    assert_eq!(restored.state().tiles[home].flags, TILE_FLAG_NO_POWER);
    let dirty = restored.step_ticks(1);
    assert_eq!(dirty.len(), 2);
    assert_eq!(restored.state().tiles[home].flags, OUTAGE);
    assert_eq!(restored.state().tiles[road].flags, 0);
    engine.step_ticks(1);
    assert_eq!(restored.compute_state_hash(), engine.compute_state_hash());
}

#[test]
fn completion_hud_counts_jobs_when_both_grids_cover_the_batch_but_taxes_wait_for_k3() {
    let mut engine = fresh();
    apply(&mut engine, common::coal_plant(0, 0));
    district(&mut engine);
    apply(&mut engine, tower(TOWER));
    engine.step_ticks(150);
    assert_eq!(engine.state().population, 0);
    assert_eq!(taxes(&engine), (0, 0, 0));
    assert_eq!(
        demands(&engine),
        (60, -12, -28),
        "已发布水电余量足够容纳整批新负荷"
    );
    assert_eq!(demands(&roundtrip(&engine)), demands(&engine));

    apply(&mut engine, budget(0));
    assert_eq!(demands(&engine), (60, -12, -28), "暂停时仅沿用已发布的余量");
    engine.step_ticks(1);
    assert_eq!(demands(&engine), (40, 20, 20));
    assert_eq!(taxes(&engine), (0, 0, 0));
}

#[test]
fn completion_hud_waits_for_water_allocation_if_the_whole_batch_does_not_fit() {
    let mut engine = fresh();
    apply(&mut engine, common::coal_plant(0, 0));
    district(&mut engine);
    apply(&mut engine, zone(ZoneKind::Residential, at(6, 0)));
    apply(&mut engine, tower(TOWER));
    apply(&mut engine, budget(1)); // 水量 6，两住宅、一商业、一工业需要 7。
    engine.step_ticks(150);
    assert_eq!(demands(&engine), (40, 20, 20));
    assert_eq!(taxes(&engine), (0, 0, 0));
    engine.step_ticks(1);
    assert_eq!(demands(&engine), (36, 8, 48));
    assert_eq!(tile(&engine, at(5, 0)).flags, TILE_FLAG_NO_WATER);
    assert_eq!(taxes(&engine), (36_000_000, 21_600_000, 0));
}

#[test]
fn day_boundary_uses_supply_after_that_ticks_k3_even_when_move_in_marks_capacity_dirty() {
    let mut engine = fresh();
    apply(&mut engine, common::coal_plant(0, 0));
    district(&mut engine);
    engine.step_ticks(909);
    assert_district(&engine, TILE_FLAG_NO_WATER, 0);
    apply(&mut engine, tower(TOWER));
    engine.step_ticks(1);
    assert_district(&engine, 0, 0);
    assert!(engine.state().water_capacity_dirty);
    engine.step_ticks(1);
    assert!(!engine.state().water_capacity_dirty);
    engine.step_ticks(8);
    apply(&mut engine, budget(0));
    engine.step_ticks(1);
    assert_district(&engine, TILE_FLAG_NO_WATER, 1);
    engine.step_ticks(9);
    apply(&mut engine, budget(100));
    engine.step_ticks(1);
    assert_district(&engine, 0, 0);
    assert!(!engine.state().water_capacity_dirty, "原居民复工不重复入住");
}

#[test]
fn paused_plant_and_line_edits_only_schedule_water_when_e3_is_off() {
    for (mut engine, enabled) in [(fresh(), true), (legacy_e3(), false)] {
        for command in [
            common::coal_plant(0, 0),
            SimCommand::PlacePowerLinePath {
                start: at(2, 1),
                end: at(2, 1),
                bend: HorizontalFirst,
            },
            remove(at(2, 1)),
            remove(at(0, 0)),
        ] {
            let tick = engine.state().tick;
            apply(&mut engine, command);
            assert!(engine.step_ticks_frame(0).is_none());
            assert_eq!(engine.state().tick, tick);
            assert_eq!(engine.state().water_topology_dirty, enabled);
            assert!(!engine.state().water_capacity_dirty);
            engine.step_ticks(1);
            assert!(!engine.state().water_topology_dirty);
        }
    }
}

#[test]
fn dirty_load_publishes_independent_bits_and_preserves_other_flags_until_k3() {
    let mut engine = fresh();
    apply(&mut engine, common::coal_plant(0, 0));
    district(&mut engine);
    apply(&mut engine, tower(TOWER));
    apply(&mut engine, budget(0));
    engine.step_ticks(152);
    let index = usize::from(coord_to_index(HOME).unwrap());
    for (water, expected) in [(None, OUTAGE), (Some(100), TILE_FLAG_NO_POWER)] {
        let mut state = engine.state().clone();
        state.tiles[index].flags |= TILE_FLAG_STALLED;
        let mut city = SimEngine::from_state(state).unwrap();
        apply(
            &mut city,
            SimCommand::SetBudget {
                power: Some(0),
                water,
            },
        );
        assert_eq!(city.state().water_capacity_dirty, water.is_some());
        let mut restored = roundtrip(&city);
        let hash = restored.compute_state_hash();
        let published = restored.full_snapshot("test");
        assert_eq!(published.tiles[index].flags, expected | TILE_FLAG_STALLED);
        assert_eq!(restored.compute_state_hash(), hash);
        assert_eq!(
            tile(&restored, HOME).flags,
            TILE_FLAG_NO_WATER | TILE_FLAG_STALLED
        );
        restored.step_ticks(1);
        assert_eq!(tile(&restored, HOME).flags, expected | TILE_FLAG_STALLED);
    }
}

#[test]
fn restoring_discards_counters_for_demolished_zones_and_non_zone_facilities() {
    let mut engine = fresh();
    play_to_dirty_save(&mut engine);
    let home_id = tile(&engine, HOME).building_id.unwrap();
    let tower_id = tile(&engine, TOWER).building_id.unwrap();
    apply(&mut engine, remove(HOME));
    let mut state = engine.state().clone();
    state.bad_days_by_building.insert(home_id, 1);
    state.bad_days_by_building.insert(tower_id, 1);
    let restored = SimEngine::from_state(state).unwrap();
    assert_eq!(
        restored.state().bad_days_by_building,
        engine.state().bad_days_by_building
    );
    assert_eq!(restored.compute_state_hash(), engine.compute_state_hash());
}

#[test]
fn completion_hud_keeps_separate_water_components_on_one_power_grid() {
    let mut engine = fresh();
    apply(&mut engine, common::coal_plant(0, 0));
    apply(&mut engine, road(at(2, 1), at(4, 1)));
    apply(&mut engine, road(at(6, 1), at(8, 1)));
    apply(
        &mut engine,
        SimCommand::PlacePowerLinePath {
            start: at(5, 1),
            end: at(5, 1),
            bend: HorizontalFirst,
        },
    );
    apply(&mut engine, tower(TOWER));
    apply(&mut engine, zone(ZoneKind::Commercial, at(4, 0)));
    apply(&mut engine, zone(ZoneKind::Industrial, at(6, 0)));
    engine.step_ticks(150);
    assert_eq!(
        demands(&engine),
        (52, 20, -28),
        "高压线只连通电网，右侧工业有水"
    );
    engine.step_ticks(1);
    assert_eq!(demands(&engine), (52, 20, -28));
    assert_eq!(taxes(&engine), (0, 0, 32_400_000));
    assert_eq!(tile(&engine, at(4, 0)).flags, TILE_FLAG_NO_WATER);
    assert_eq!(tile(&engine, at(6, 0)).flags, 0);
}
