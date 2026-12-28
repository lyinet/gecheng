//! 0.0.5.0 切片 3：§8.4 满意度、经营适宜度与常住人口加权。
mod common;

use common::{coal_plant, water_tower};
use sim_core::{
    clock::TICKS_PER_DAY,
    satisfaction::{employment_score, SatisfactionBreakdown},
    save, SimEngine,
};
use sim_protocol::types::{
    BendDirection, SimCommand, TileCoord, ZoneKind,
    ZoneKind::{Commercial, Industrial, Residential},
    TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
};

const SEED: [u8; 32] = [5; 32];
const CITY: &str = "satisfaction";

fn fresh() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).unwrap()
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn apply(city: &mut SimEngine, command: SimCommand) {
    let (result, _) = city.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn park(x: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "park_small".into(),
        anchor: at(x, 0),
        rotation: 0,
    }
}

fn remove(start: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect { start, end: start }
}

fn tax(r: u8) -> SimCommand {
    SimCommand::SetTaxRates {
        r: Some(r),
        c: None,
        i: None,
    }
}

fn budget(power: u8, water: u8) -> SimCommand {
    SimCommand::SetBudget {
        power: Some(power),
        water: Some(water),
    }
}

fn district(supplied: bool, zones: &[(i32, ZoneKind)]) -> SimEngine {
    let mut city = fresh();
    apply(
        &mut city,
        SimCommand::PlaceRoadPath {
            start: at(2, 1),
            end: at(16, 1),
            bend: BendDirection::HorizontalFirst,
        },
    );
    if supplied {
        apply(&mut city, coal_plant(0, 0));
        apply(&mut city, water_tower(6, 0));
    }
    for &(x, zone) in zones {
        let start = at(x, 0);
        apply(
            &mut city,
            SimCommand::PlaceZoneRect {
                zone,
                start,
                end: start,
            },
        );
    }
    city
}

fn settled(zones: &[(i32, ZoneKind)]) -> SimEngine {
    let mut city = district(true, zones);
    city.step_ticks(16 * TICKS_PER_DAY);
    city
}

fn id(city: &SimEngine, x: usize) -> u64 {
    city.state().tiles[x].building_id.unwrap()
}

fn home(city: &SimEngine, x: usize) -> SatisfactionBreakdown {
    city.residential_satisfaction(id(city, x)).unwrap()
}

fn roundtrip(city: &SimEngine) -> SimEngine {
    let hash = city.compute_state_hash();
    let bytes = save::encode_state_payload(city.state()).unwrap();
    let loaded = SimEngine::from_state(save::decode_state_payload(&bytes).unwrap()).unwrap();
    assert_eq!(home(&loaded, 2), home(city, 2));
    assert_eq!(loaded.happiness_avg(), city.happiness_avg());
    assert_eq!(city.compute_state_hash(), hash);
    assert_eq!(loaded.compute_state_hash(), hash);
    assert!(save::encode_state_payload(loaded.state()).unwrap() == bytes);
    loaded
}

#[test]
fn coal_and_park_scores_use_last_k1_across_midday_saves_and_replay() {
    let mut city = settled(&[(2, Residential)]);
    assert_eq!(city.pollution_at(2), Some(63));
    let baseline = SatisfactionBreakdown {
        tax: 0,
        utilities: 10,
        pollution: -15,
        employment: -20,
        park: 0,
        policy: 0,
        total: 35,
    };
    let green = SatisfactionBreakdown {
        pollution: -14,
        park: 16,
        total: 52,
        ..baseline
    };
    assert_eq!(home(&city, 2), baseline);
    assert_eq!(city.happiness_avg(), Some(35));
    assert_eq!(city.hud_snapshot().happiness_avg, Some(35));

    for (command, before, after, pollution) in [
        (park(3), baseline, green, 59),
        (remove(at(3, 0)), green, baseline, 63),
    ] {
        city.step_ticks(3);
        apply(&mut city, command);
        assert_eq!(home(&city, 2), before);
        city = roundtrip(&city);
        city.step_ticks(TICKS_PER_DAY - 4);
        assert_eq!(home(&city, 2), before);
        city.step_ticks(1);
        assert_eq!(city.pollution_at(2), Some(pollution));
        assert_eq!(home(&city, 2), after);
        assert_eq!(city.happiness_avg(), Some(after.total));
    }

    for _ in 0..2 {
        let mut replay = SimEngine::replay_from_seed(SEED, CITY, city.export_replay()).unwrap();
        assert_eq!(home(&replay, 2), green);
        replay.step_ticks(city.state().tick - replay.state().tick);
        assert_eq!(home(&replay, 2), baseline);
        assert_eq!(replay.compute_state_hash(), city.compute_state_hash());
    }
}

#[test]
fn park_as_power_bridge_roundtrips_when_removed_midday() {
    let mut city = settled(&[(12, Residential)]);
    let bridge = at(2, 1);
    apply(&mut city, remove(bridge));
    apply(
        &mut city,
        SimCommand::PlaceBuilding {
            def_id: "park_small".into(),
            anchor: bridge,
            rotation: 0,
        },
    );
    city.step_ticks(TICKS_PER_DAY + 3);
    assert_eq!(home(&city, 12).utilities, 10);
    apply(&mut city, remove(bridge));
    let bytes = save::encode_state_payload(city.state()).unwrap();
    let mut loaded = SimEngine::from_state(save::decode_state_payload(&bytes).unwrap()).unwrap();
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
    assert_eq!(home(&loaded, 12), home(&city, 12));
    assert_eq!(loaded.happiness_avg(), city.happiness_avg());
    // 保持原 HUD 口径：读档已重建电网，尚未读档的城市仍发布旧网。
    // 满意度两端都按上次 K3 的 10 个运转居民、0 个岗位计分。
    assert_eq!(city.hud_snapshot().unemployment_bp, 10_000);
    assert_eq!(city.hud_snapshot().demand_r, 34);
    assert_eq!(loaded.hud_snapshot().unemployment_bp, 0);
    assert_eq!(loaded.hud_snapshot().demand_r, 40);
    assert_eq!(home(&loaded, 12).total, 50);
    city.step_ticks(1);
    loaded.step_ticks(1);
    assert_eq!(home(&city, 12).utilities, -10);
    assert_eq!(home(&city, 12).total, 60);
    assert_eq!(loaded.hud_snapshot(), city.hud_snapshot());
    assert_eq!(home(&loaded, 12), home(&city, 12));
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
}

#[test]
fn pending_water_cut_preserves_scores_but_does_not_override_rebuilt_hud() {
    let mut city = settled(&[(2, Residential)]);
    apply(&mut city, budget(100, 0));
    let mut loaded = roundtrip(&city);
    assert_eq!(home(&loaded, 2).utilities, 10);
    assert_eq!(home(&loaded, 2).employment, -20);
    assert_eq!(loaded.hud_snapshot().unemployment_bp, 0);
    for simulation in [&mut city, &mut loaded] {
        simulation.step_ticks(1);
        assert_eq!(home(simulation, 2).utilities, -10);
        assert_eq!(home(simulation, 2).employment, 10);
    }
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
}

#[test]
fn abandoned_home_keeps_recovery_score_but_has_no_weight() {
    let city = settled(&[(12, Residential)]);
    let mut state = city.state().clone();
    state.tiles[12].flags |= TILE_FLAG_ABANDONED;
    state.resident_by_building.insert(id(&city, 12), 0);
    state.power_topology_dirty = true;
    state.power_capacity_dirty = true;
    let abandoned = SimEngine::from_state(state).unwrap();
    assert_eq!(home(&abandoned, 12).utilities, 10);
    assert_eq!(home(&abandoned, 12).total, 80);
    assert_eq!(abandoned.happiness_avg(), None);
}

#[test]
fn legacy_e3_ignores_missing_water_but_still_requires_power() {
    let city = district(false, &[(2, Residential)]);
    let mut legacy = SimEngine::from_state_with_rules(
        city.state().clone(),
        sim_core::game_data::RuleOverrides { e3: Some(true) },
    )
    .unwrap();
    legacy.step_ticks(15 * TICKS_PER_DAY);
    assert_eq!(home(&legacy, 2).utilities, -10);
    legacy.step_ticks(1);
    assert_eq!(home(&legacy, 2).utilities, -10);
    apply(&mut legacy, coal_plant(0, 0));
    legacy.step_ticks(1);
    assert_eq!(home(&legacy, 2).utilities, 10);
    assert_eq!(legacy.state().population, 10);
}

#[test]
fn residential_tax_changes_unclipped_demand_by_twenty_one_and_has_its_own_limits() {
    let mut city = settled(&[(2, Residential)]);
    // 10 人、6 劳动力、0 岗位：D_R = 40 - 6，再扣税率项，两次都未触及 ±100。
    assert_eq!(city.state().tax_r, 9);
    assert_eq!(home(&city, 2).tax, 0);
    let before = city.hud_snapshot().demand_r;
    assert_eq!(before, 34);
    apply(&mut city, tax(16));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(home(&city, 2).tax, -21);
    assert_eq!(before - city.hud_snapshot().demand_r, 21);
    for (rate, expected) in [(0, 15), (20, -25)] {
        apply(&mut city, tax(rate));
        assert_eq!(home(&city, 2).tax, expected);
    }
}

#[test]
fn employment_uses_basis_points_and_floors_negative_fractions() {
    for (bp, expected) in [
        (0, 10),
        (1500, 0),
        (1501, -1),
        (1651, -2),
        (4500, -20),
        (10_000, -20),
    ] {
        assert_eq!(employment_score(bp), expected, "{bp} bp");
    }
}

#[test]
fn actual_k3_supply_controls_utilities_during_grace_and_stalled_residents_still_count() {
    let mut city = settled(&[(2, Residential)]);
    for (power, water, flags, utilities) in [
        (0, 100, TILE_FLAG_NO_POWER, -10),
        (100, 0, TILE_FLAG_NO_WATER, -10),
        (0, 0, TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER, -30),
        (100, 100, 0, 10),
    ] {
        let before = home(&city, 2);
        apply(&mut city, budget(power, water));
        assert_eq!(home(&city, 2), before);
        city.step_ticks(1);
        assert_eq!(city.state().tiles[2].flags, flags);
        assert_eq!(city.state().population, 10);
        let h = home(&city, 2);
        assert_eq!(h.utilities, utilities);
        assert_eq!(h.employment, if flags == 0 { -20 } else { 10 });
        assert_eq!(
            h.employment,
            employment_score(city.hud_snapshot().unemployment_bp)
        );
        assert_eq!(city.happiness_avg(), Some(h.total));
    }
}

#[test]
fn empty_city_construction_and_unoccupied_home_have_no_average() {
    assert_eq!(fresh().happiness_avg(), None);
    let mut city = district(false, &[(2, Residential)]);
    city.step_ticks(5 * TICKS_PER_DAY);
    assert_ne!(city.state().tiles[2].flags & TILE_FLAG_CONSTRUCTING, 0);
    assert_eq!(city.residential_satisfaction(3), None);
    city.step_ticks(10 * TICKS_PER_DAY);
    assert_eq!(home(&city, 2).utilities, -30, "刚落成尚未入网");
    city = roundtrip(&city);
    city.step_ticks(1);
    assert_eq!(home(&city, 2).utilities, -30);
    assert_eq!(city.state().population, 0);
    assert_eq!(city.happiness_avg(), None);
}

#[test]
fn a_new_home_waits_for_k3_even_with_both_networks_available_on_load() {
    let mut city = district(true, &[(2, Residential)]);
    city.step_ticks(15 * TICKS_PER_DAY);
    assert_eq!(home(&city, 2).utilities, -30);
    assert_eq!(city.happiness_avg(), None);
    city = roundtrip(&city);
    city.step_ticks(1);
    assert_eq!(home(&city, 2).utilities, 10);
    assert_eq!(city.happiness_avg(), Some(35));
}

#[test]
fn two_adjacent_parks_cap_at_twenty_and_happiness_caps_at_one_hundred() {
    let mut city = settled(&[(12, Residential), (15, Commercial)]);
    apply(&mut city, tax(0));
    apply(&mut city, park(11));
    apply(&mut city, park(13));
    city.step_ticks(TICKS_PER_DAY);
    // P = 0，原始公园贡献 32，地价加 30，K 只加 20。8 个岗位足以覆盖 6 人。
    assert_eq!(city.land_value_at(12), Some(70));
    let h = home(&city, 12);
    assert_eq!(
        (h.tax, h.utilities, h.pollution, h.employment, h.park),
        (15, 10, 0, 10, 20)
    );
    assert_eq!(h.total, 100);
    assert_eq!(city.happiness_avg(), Some(100));
}

#[test]
fn business_scores_use_own_taxes_and_only_commerce_counts_environment() {
    let mut city = settled(&[(2, Commercial), (4, Industrial)]);
    let (c, i) = (id(&city, 2), id(&city, 4));
    apply(
        &mut city,
        SimCommand::SetTaxRates {
            r: Some(16),
            c: Some(13),
            i: Some(5),
        },
    );
    // 商业格受燃煤 63 与相距两格工业 13 影响。全城失业率为 0，商工均不加 J。
    assert_eq!(city.pollution_at(2), Some(76));
    let commercial = city.commercial_suitability(c).unwrap();
    assert_eq!(
        commercial,
        SatisfactionBreakdown {
            tax: -12,
            utilities: 10,
            pollution: -19,
            employment: 0,
            park: 0,
            policy: 0,
            total: 39,
        }
    );
    let industrial = city.industrial_suitability(i).unwrap();
    assert_eq!(
        industrial,
        SatisfactionBreakdown {
            tax: 12,
            utilities: 10,
            pollution: 0,
            employment: 0,
            park: 0,
            policy: 0,
            total: 82,
        }
    );
    apply(&mut city, park(3));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(
        city.commercial_suitability(c),
        Some(SatisfactionBreakdown {
            pollution: -18,
            park: 16,
            total: 56,
            ..commercial
        })
    );
    assert_eq!(city.pollution_at(4), Some(65));
    assert_eq!(city.industrial_suitability(i), Some(industrial));
    apply(&mut city, budget(100, 0));
    city.step_ticks(1);
    assert_eq!(city.commercial_suitability(c).unwrap().total, 36);
    assert_eq!(city.industrial_suitability(i).unwrap().total, 62);
    assert_eq!(city.happiness_avg(), None);
}

#[test]
fn weighted_average_floors_by_resident_count_including_a_disconnected_home() {
    let city = settled(&[(2, Residential), (12, Residential)]);
    // 预置第二栋为满员 Lv2，不触发升级。
    let mut state = city.state().clone();
    state.tiles[12].def_id = Some("res_lv2".into());
    state.tiles[12].level = 2;
    state.resident_by_building.insert(id(&city, 12), 25);
    let mut city = SimEngine::from_state(state).unwrap();
    city.step_ticks(1);
    assert_eq!(city.state().population, 35);
    assert_eq!((home(&city, 2).total, home(&city, 12).total), (35, 50));
    assert_eq!(city.happiness_avg(), Some(45)); // 1600 / 35

    apply(&mut city, remove(at(8, 1)));
    city.step_ticks(1);
    assert_eq!(city.state().population, 35);
    assert_eq!((home(&city, 2).total, home(&city, 12).total), (35, 10));
    assert_eq!(city.happiness_avg(), Some(17)); // (350 + 250) / 35
    apply(&mut city, tax(20));
    assert_eq!(home(&city, 12).total, 0); // 60 - 25 - 30 - 20
    assert_eq!(city.happiness_avg(), Some(2)); // 先逐栋夹取，再算 (10 × 10 + 25 × 0) / 35
}

#[test]
fn missing_wrong_category_and_unfinished_buildings_are_excluded() {
    let city = settled(&[(2, Residential), (12, Residential)]);
    let house = id(&city, 2);
    assert_eq!(city.commercial_suitability(house), None);
    assert_eq!(city.industrial_suitability(house), None);
    for other in [u64::MAX, id(&city, 0)] {
        // 2×2 燃煤电站不属于 R/C/I。
        assert_eq!(city.residential_satisfaction(other), None);
        assert_eq!(city.commercial_suitability(other), None);
        assert_eq!(city.industrial_suitability(other), None);
    }
    for flag in [TILE_FLAG_CONSTRUCTING, TILE_FLAG_ABANDONED] {
        let mut state = city.state().clone();
        state.tiles[2].flags |= flag;
        let flagged = SimEngine::from_state(state).unwrap();
        if flag == TILE_FLAG_CONSTRUCTING {
            assert_eq!(flagged.residential_satisfaction(house), None);
        }
        assert_eq!(flagged.happiness_avg(), Some(home(&flagged, 12).total));
    }
}
