//! §4、§6、§7 自动化工厂。固定区划规模，水电分配、税收和月结均走真实 Tick。

#[path = "common/ai.rs"]
mod ai;

use ai::{apply, at, place, reject, road, save_bytes};
use sim_core::{
    clock::{TICKS_PER_DAY, TICKS_PER_MONTH},
    demand, save, SimEngine, SimState,
};
use sim_protocol::types::{
    CommandErrorCode, HudSnapshot, SimCommand, TerrainKind, TileOccupancy, TileRejectReason,
    ZoneKind, TILE_FLAG_STALLED,
};

const FACTORY: &str = "ai_auto_factory";
const CENTER: &str = "ai_compute_center";
const MS3: u8 = 1 << 2;
const ROW: usize = 3 * 64;

fn plain(mask: u8) -> SimState {
    let mut state = SimEngine::new_with_seed([10; 32], "auto-factory")
        .unwrap()
        .state()
        .clone();
    state.milestone_mask = mask;
    state.treasury_cents = 12_000_000;
    state
}

/// y=3 从左到右最多 20 栋住宅、15 栋商业、24 栋工业，全部紧邻同一条道路。
fn add_zone(state: &mut SimState, zone: ZoneKind, count: usize) {
    let (x, def, level, residents) = match zone {
        ZoneKind::Residential => (1, "res_lv3", 3, 50),
        ZoneKind::Commercial => (21, "com_lv2", 2, 0),
        ZoneKind::Industrial => (36, "ind_lv2", 2, 0),
    };
    let start = ROW + x;
    for tile in &mut state.tiles[start..start + count] {
        let id = u64::from(tile.index) + 1;
        tile.occupancy = TileOccupancy::Building;
        tile.zone = Some(zone);
        tile.def_id = Some(def.into());
        tile.level = level;
        tile.is_anchor = true;
        tile.building_id = Some(id);
        state.resident_by_building.insert(id, residents);
        state.population += residents as i32;
        let order = &mut state.building_order;
        order.last_seq += 1;
        order.by_id.insert(id, order.last_seq);
        state.next_entity_id = state.next_entity_id.max(id + 1);
    }
}

fn district(homes: usize, shops: usize, industries: usize) -> SimEngine {
    let mut state = plain(0b0111);
    add_zone(&mut state, ZoneKind::Residential, homes);
    add_zone(&mut state, ZoneKind::Commercial, shops);
    add_zone(&mut state, ZoneKind::Industrial, industries);
    let mut city = SimEngine::from_state(state).unwrap();
    apply(&mut city, place("power_coal_s", 0, 0));
    apply(&mut city, place("water_tower_s", 0, 2));
    apply(&mut city, road(at(1, 2), at(60, 2)));
    city
}

fn budget(power: u8, water: u8) -> SimCommand {
    SimCommand::SetBudget {
        power: Some(power),
        water: Some(water),
    }
}

#[test]
fn ms3_only_unlocks_at_close_and_stays_unlocked_after_population_loss() {
    let mut state = plain(0b1011);
    add_zone(&mut state, ZoneKind::Residential, 16);
    state.tick = TICKS_PER_MONTH - 1;
    state.day = 30;
    let mut city = SimEngine::from_state(state).unwrap();
    assert_eq!(city.hud_snapshot().population, 800);
    let locked = reject(&mut city, place(FACTORY, 14, 0));
    assert!(matches!(
        locked.error,
        Some(CommandErrorCode::InvalidArgument { .. })
    ));
    assert_eq!(locked.rejected_tiles.len(), 1);
    let anchor = &locked.rejected_tiles[0];
    assert_eq!(anchor.index, Some(14));
    assert_eq!(anchor.coord, at(14, 0));
    assert_eq!(anchor.reason, TileRejectReason::Locked);

    city.step_ticks(1);
    assert_ne!(city.state().milestone_mask & MS3, 0);
    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(1, 3),
            end: at(16, 3),
        },
    );
    assert_eq!(city.state().population, 0);
    assert_ne!(city.state().milestone_mask & MS3, 0);
    apply(&mut city, place(FACTORY, 14, 0));
}

#[test]
fn placement_is_atomic_and_bulldozing_two_nonanchors_refunds_once() {
    let mut state = plain(MS3);
    state.treasury_cents = 1_200_000;
    state.tiles[65].terrain = TerrainKind::Water;
    let mut city = SimEngine::from_state(state).unwrap();
    let terrain = reject(&mut city, place(FACTORY, 0, 0));
    assert_eq!(
        terrain.rejected_tiles[0].reason,
        TileRejectReason::InvalidTerrain
    );
    let edge = reject(&mut city, place(FACTORY, 63, 0));
    assert_eq!(edge.rejected_tiles[0].reason, TileRejectReason::OutOfBounds);
    let mut short = city.state().clone();
    short.treasury_cents -= 1;
    let mut poor = SimEngine::from_state(short).unwrap();
    assert!(matches!(
        reject(&mut poor, place(FACTORY, 14, 0)).error,
        Some(CommandErrorCode::InsufficientFunds { .. })
    ));

    let built = apply(&mut city, place(FACTORY, 14, 0));
    assert_eq!(built.total_cost_cents, 1_200_000);
    assert_eq!(city.state().treasury_cents, 0);
    assert_eq!(built.accepted_tiles, [14, 15, 78, 79]);
    let id = city.state().tiles[14].building_id.unwrap();
    assert!(city.state().building_order.by_id.contains_key(&id));
    for &index in &built.accepted_tiles {
        let tile = &city.state().tiles[usize::from(index)];
        assert_eq!(tile.def_id.as_deref(), Some(FACTORY));
        assert_eq!(tile.is_anchor, index == 14);
        assert_eq!(tile.building_id, Some(id));
    }
    let overlap = reject(&mut city, place(FACTORY, 15, 1));
    assert_eq!(overlap.rejected_tiles[0].reason, TileRejectReason::Occupied);
    let removed = apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(14, 1),
            end: at(15, 1),
        },
    );
    assert_eq!(removed.accepted_tiles, built.accepted_tiles);
    assert_eq!(removed.total_cost_cents, -360_000);
    assert_eq!(city.state().treasury_cents, 360_000);
    assert!(!city.state().building_order.by_id.contains_key(&id));
    for index in removed.accepted_tiles {
        let tile = &city.state().tiles[usize::from(index)];
        assert_eq!(tile.occupancy, TileOccupancy::Empty);
        assert_eq!(tile.building_id, None);
    }
}

#[test]
fn one_two_three_factories_pay_full_rate_and_each_costs_upkeep_once() {
    let mut city = district(0, 0, 0);
    for (x, n, tax) in [(14, 1u32, 120_000i64), (12, 2, 240_000), (10, 3, 360_000)] {
        apply(&mut city, place(FACTORY, x, 0));
        let before = city.state().treasury_cents;
        city.step_ticks(TICKS_PER_MONTH);
        let hud = city.hud_snapshot();
        assert_eq!((hud.power_demand, hud.water_demand), (250 * n, 30 * n));
        assert_eq!((hud.jobs_ai, hud.effective_jobs), (10 * n, 10 * n));
        assert_eq!((hud.displaced_jobs, hud.unemployment_bp), (0, 0));
        assert_eq!(city.inspect_building(79).unwrap().jobs, 10);
        let record = hud.monthly_records.last().unwrap();
        let upkeep = 40_000 + 10_000 + 60 * 200 + i64::from(n) * 40_000;
        assert_eq!(record.ai_tax_cents, tax);
        assert_eq!(record.industrial_tax_cents, 0);
        assert_eq!(record.road_upkeep_cents, upkeep);
        assert_eq!(record.net_cents, tax - upkeep);
        assert_eq!(hud.treasury_cents, before + record.net_cents);
    }
}

#[test]
fn factories_before_and_between_centers_never_take_a_rank() {
    let mut city = district(0, 0, 6);
    apply(&mut city, place("power_coal_s", 2, 0));
    for (def, x) in [
        (FACTORY, 14),
        (CENTER, 12),
        (FACTORY, 10),
        (CENTER, 8),
        (CENTER, 6),
    ] {
        apply(&mut city, place(def, x, 0));
    }
    city.step_ticks(TICKS_PER_MONTH);
    let hud = city.hud_snapshot();
    assert_eq!(hud.monthly_records[0].ai_tax_cents, 240_000 + 330_000);
    assert_eq!((hud.jobs_ai, hud.displaced_jobs), (80, 120));
    assert_eq!(hud.effective_jobs, 150 - 120 + 80);
}

#[test]
fn power_water_and_stalls_gate_tax_jobs_displacement_and_pollution_together() {
    // 三栋工业优先取得 24 电、12 水，工厂还需 250 电和 30 水。
    let mut base = district(0, 0, 3);
    let built = apply(&mut base, place(FACTORY, 14, 0));
    let mut city = base.clone();
    apply(&mut city, budget(28, 7));
    city.step_ticks(TICKS_PER_DAY);
    let hud = city.hud_snapshot();
    assert_eq!((hud.power_demand, hud.water_demand), (274, 42));
    assert_eq!(hud.jobs_ai, 10);
    assert_eq!((hud.displaced_jobs, hud.effective_jobs), (60, 25));
    assert_eq!(city.pollution_at(14), Some(30));
    assert_eq!(city.pollution_at(20), Some(5));
    assert_eq!(city.pollution_at(21), Some(0));

    for (power, water, stalled) in [(27, 7, false), (28, 6, false), (28, 7, true)] {
        let mut stopped = if stalled {
            let mut state = base.state().clone();
            for &index in &built.accepted_tiles {
                state.tiles[usize::from(index)].flags |= TILE_FLAG_STALLED;
            }
            SimEngine::from_state(state).unwrap()
        } else {
            base.clone()
        };
        apply(&mut stopped, budget(power, water));
        stopped.step_ticks(TICKS_PER_MONTH);
        let building = stopped.inspect_building(79).unwrap();
        assert_eq!(building.powered, Some(power == 28));
        assert_eq!(building.watered, Some(water == 7));
        assert_eq!((building.jobs, building.job_capacity), (0, 10));
        assert_eq!(stopped.pollution_at(14), Some(0));
        let hud = stopped.hud_snapshot();
        assert_eq!(hud.jobs_ai, 0);
        assert_eq!((hud.displaced_jobs, hud.effective_jobs), (0, 75));
        let record = &hud.monthly_records[0];
        assert_eq!(record.ai_tax_cents, 0);
        assert_eq!(record.industrial_tax_cents, 75 * 270);
        let utilities = i64::from(power) * 400 + i64::from(water) * 100;
        assert_eq!(record.road_upkeep_cents, utilities + 60 * 200 + 40_000);
        let bytes = save_bytes(&stopped);
        let loaded = save::decode_envelope(&bytes).unwrap().engine;
        assert_eq!(loaded.hud_snapshot(), hud);
    }
}

#[test]
fn acceptance_5_displacement_raises_unemployment_but_keeps_the_industrial_tax_base() {
    let mut city = district(20, 10, 16);
    // 对照城市同样完成第一次水电分配，建厂城市保留完整的 300 个计税 Tick。
    let before = city.clone().step_ticks_frame(1).unwrap().hud;
    assert_eq!((before.effective_jobs, before.unemployment_bp), (600, 0));
    assert_eq!(
        (before.demand_r, before.demand_c, before.demand_i),
        (40, 40, 5)
    );

    apply(&mut city, place(FACTORY, 14, 0));
    let frame = city.step_ticks_frame(1).unwrap();
    let hud = city.full_snapshot("0.0.1.0").hud;
    assert_eq!(frame.hud, hud);
    assert_eq!(hud.population, 1_000);
    assert_eq!(demand::labor_force(i64::from(hud.population)), 600);
    assert_eq!(hud.jobs_industrial_raw, 400);
    assert_eq!(hud.displaced_jobs, 60);
    assert_eq!(hud.jobs_ai, 10);
    assert_eq!(hud.effective_jobs, 550);
    assert_eq!(hud.unemployment_bp, 833);
    assert_eq!((hud.demand_r, hud.demand_c, hud.demand_i), (31, 40, 20));
    let home = city.inspect_building(193).unwrap();
    assert_eq!(home.satisfaction.unwrap().employment, 4);
    assert_eq!(city.state().acc_tax_i, 400 * 3_000 * 9 * 100);
    city.step_ticks(TICKS_PER_MONTH - 1);
    let record = &city.state().monthly_records[0];
    assert_eq!(record.industrial_tax_cents, 108_000);
    assert_eq!(record.ai_tax_cents, 120_000);
}

#[test]
fn acceptance_6_surplus_jobs_absorb_displacement_without_a_happiness_penalty() {
    let mut city = district(20, 15, 24);
    apply(&mut city, place(FACTORY, 14, 0));
    city.step_ticks(TICKS_PER_DAY);
    let hud = city.hud_snapshot();
    assert_eq!(hud.population, 1_000);
    assert_eq!(hud.jobs_industrial_raw, 600);
    assert_eq!(hud.displaced_jobs, 60);
    assert_eq!(hud.effective_jobs, 850);
    assert_eq!(hud.unemployment_bp, 0);
    assert_eq!((hud.demand_r, hud.demand_c, hud.demand_i), (81, 0, -38));
    let home = city.inspect_building(193).unwrap();
    assert_eq!(home.satisfaction.unwrap().employment, 10);
}

#[test]
fn displacement_cannot_consume_commercial_or_ai_jobs() {
    let mut city = district(0, 1, 1);
    apply(&mut city, place(FACTORY, 14, 0));
    city.step_ticks(1);
    let hud = city.hud_snapshot();
    assert_eq!((hud.jobs_industrial_raw, hud.displaced_jobs), (25, 25));
    assert_eq!((hud.jobs_ai, hud.effective_jobs), (10, 30));
    assert_eq!((hud.demand_r, hud.demand_i), (70, -20));
}

#[test]
fn mid_month_save_preserves_outages_displacement_and_fractional_tax() {
    let mut city = district(20, 10, 16);
    apply(&mut city, place(FACTORY, 14, 0));
    apply(&mut city, place(FACTORY, 62, 0)); // 右端孤岛没有水电
    let mut state = city.state().clone();
    state.acc_tax_ai = 1_234_567;
    let mut city = SimEngine::from_state(state).unwrap();
    city.step_ticks(137);
    let bytes = save_bytes(&city);
    let mut loaded = save::decode_envelope(&bytes).unwrap().engine;
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
    assert_eq!(loaded.hud_snapshot(), city.hud_snapshot());
    assert_eq!(loaded.hud_snapshot().displaced_jobs, 60);
    assert_eq!(loaded.inspect_building(62).unwrap().jobs, 0);
    let accrued = 1_234_567 + 137i64 * 120_000 * 100 * 100;
    assert_eq!(loaded.state().acc_tax_ai, accrued);
    for engine in [&mut city, &mut loaded] {
        engine.step_ticks(TICKS_PER_MONTH / 2 - 137);
        apply(engine, budget(100, 0));
        engine.step_ticks(TICKS_PER_MONTH / 2);
        assert_eq!(engine.hud_snapshot().displaced_jobs, 0);
        assert_eq!(engine.state().monthly_records[0].ai_tax_cents, 60_000);
        assert_eq!(engine.state().acc_tax_ai, 1_234_567);
    }
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
}

#[test]
fn old_hud_defaults_to_zero_and_saves_never_persist_derived_jobs() {
    let mut city = district(0, 1, 1);
    city.step_ticks(1);
    let bytes = save_bytes(&city);
    let payload = std::str::from_utf8(&bytes[save::SAVE_HEADER_LEN..]).unwrap();
    let mut old = serde_json::to_value(city.hud_snapshot()).unwrap();
    for field in [
        "jobs_industrial_raw",
        "displaced_jobs",
        "jobs_ai",
        "effective_jobs",
    ] {
        assert!(!payload.contains(field));
        assert!(old.as_object_mut().unwrap().remove(field).is_some());
    }
    let hud: HudSnapshot = serde_json::from_value(old).unwrap();
    assert_eq!((hud.jobs_industrial_raw, hud.displaced_jobs), (0, 0));
    assert_eq!((hud.jobs_ai, hud.effective_jobs), (0, 0));
    let loaded = save::decode_envelope(&bytes).unwrap().engine;
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
    assert_eq!(loaded.hud_snapshot().jobs_industrial_raw, 25);
    assert_eq!(loaded.hud_snapshot().effective_jobs, 45);
}
