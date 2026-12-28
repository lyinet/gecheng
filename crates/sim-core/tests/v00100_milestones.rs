//! §7.3、§12 人口里程碑。通过普通 Tick 进入月结，覆盖记账、发奖和援助的顺序。

use sim_core::{clock, save, SimEngine, SimState, INITIAL_TREASURY_CENTS};
use sim_protocol::types::{SimCommand, TileCoord, TileOccupancy, ZoneKind};

/// 距首次月结还剩两个 Tick。断供住宅保留住户，运转人口与税收均为零。
fn before_close(population: u32) -> SimState {
    let city = SimEngine::new_with_seed([10; 32], "milestones").unwrap();
    let mut state = city.state().clone();
    state.tick = clock::TICKS_PER_MONTH - 2;
    state.day = clock::tick_to_date(state.tick).day;
    state.population = population as i32;
    let mut remaining = population;
    for tile in &mut state.tiles[..population.div_ceil(50) as usize] {
        let id = u64::from(tile.index) + 1;
        tile.occupancy = TileOccupancy::Building;
        tile.zone = Some(ZoneKind::Residential);
        tile.def_id = Some("res_lv3".into());
        tile.level = 3;
        tile.is_anchor = true;
        tile.building_id = Some(id);
        state.building_order.by_id.insert(id, id);
        state.building_order.last_seq = id;
        state.next_entity_id = id + 1;
        let residents = remaining.min(50);
        state.resident_by_building.insert(id, residents);
        remaining -= residents;
    }
    state
}

#[test]
fn each_tier_pays_at_its_threshold_but_not_one_resident_earlier() {
    for (threshold, previous, expected, reward) in [
        (100, 0, 0b0001, 100_000),
        (300, 0b0001, 0b0011, 300_000),
        (800, 0b0011, 0b0111, 500_000),
        (1_500, 0b0111, 0b1111, 1_000_000),
    ] {
        let cases = [(threshold - 1, previous, 0), (threshold, expected, reward)];
        for (population, mask, cents) in cases {
            let mut state = before_close(population);
            state.milestone_mask = previous;
            let mut city = SimEngine::from_state(state).unwrap();
            city.step_ticks(2);
            let hud = city.hud_snapshot();
            assert_eq!(hud.population, population);
            assert_eq!(city.state().milestone_mask, mask, "人口 {population}");
            assert_eq!(hud.milestone_mask, mask);
            assert_eq!(hud.treasury_cents, INITIAL_TREASURY_CENTS + cents);
        }
    }
}

#[test]
fn only_month_close_pays_all_new_tiers_and_leaves_the_record_unchanged() {
    for (previous, reward) in [(0, 1_900_000), (0b0001, 1_800_000), (0b0101, 1_300_000)] {
        let mut state = before_close(1_500);
        state.milestone_mask = previous;
        state.acc_upkeep = 30_000; // 本月净额 −1 分。
        let mut city = SimEngine::from_state(state).unwrap();
        city.step_ticks(1);
        assert_eq!(city.state().population, 1_500);
        assert_eq!(city.state().milestone_mask, previous);
        assert_eq!(city.state().treasury_cents, INITIAL_TREASURY_CENTS);

        city.step_ticks(1);
        let hud = city.hud_snapshot();
        assert_eq!(hud.milestone_mask, 0b1111);
        assert_eq!(hud.treasury_cents, INITIAL_TREASURY_CENTS - 1 + reward);
        assert_eq!(hud.monthly_records[0].net_cents, -1);
        assert_eq!(hud.last_month_net_cents, -1);
    }
}

#[test]
fn falling_below_then_regaining_a_threshold_keeps_the_reward_and_mask() {
    let mut city = SimEngine::from_state(before_close(100)).unwrap();
    city.step_ticks(2);
    assert_eq!(city.state().milestone_mask, 1);
    for population in [99, 100] {
        let mut state = city.state().clone();
        state.resident_by_building.insert(2, population - 50);
        state.population = population as i32;
        city = SimEngine::from_state(state).unwrap();
        city.step_ticks(clock::TICKS_PER_MONTH);
        let hud = city.hud_snapshot();
        assert_eq!(hud.population, population);
        assert_eq!(hud.milestone_mask, 1);
        assert_eq!(hud.treasury_cents, INITIAL_TREASURY_CENTS + 100_000);
    }
}

fn save_round_trip(city: &SimEngine) -> SimEngine {
    let metadata = save::SaveMetadata {
        city_name: city.state().city_name.clone(),
        updated_at: 1_800_000_000_000,
        display_version: "0.0.1.0".into(),
        map_preset: city.state().map_id.clone(),
    };
    let bytes = save::encode_envelope(city, 1, &metadata).unwrap();
    let loaded = save::decode_envelope(&bytes).unwrap().engine;
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
    loaded
}

#[test]
fn save_round_trip_preserves_the_mask_and_prevents_repeat_payments() {
    let mut city = SimEngine::from_state(before_close(800)).unwrap();
    city.step_ticks(2);
    let mut loaded = save_round_trip(&city);
    assert_eq!(loaded.state().milestone_mask, 0b0111);
    loaded.step_ticks(clock::TICKS_PER_MONTH);
    let hud = loaded.hud_snapshot();
    assert_eq!(hud.population, 800);
    assert_eq!(hud.milestone_mask, 0b0111);
    assert_eq!(hud.treasury_cents, INITIAL_TREASURY_CENTS + 900_000);
}

#[test]
fn loading_after_a_drop_from_ms4_to_ms2_keeps_all_tiers_without_repaying_lower_ones() {
    let mut city = SimEngine::from_state(before_close(1_500)).unwrap();
    city.step_ticks(2);
    assert_eq!(city.state().milestone_mask, 0b1111);

    // 留下前六栋住宅（300 人），在下一次月结前一个 Tick 存档。
    let (result, _) = city.apply_command(SimCommand::BulldozeRect {
        start: TileCoord { x: 6, y: 0 },
        end: TileCoord { x: 29, y: 0 },
    });
    assert!(result.ok && result.rejected_tiles.is_empty());
    city.step_ticks(clock::TICKS_PER_MONTH - 1);
    assert_eq!(city.state().population, 300);
    let balance = city.state().treasury_cents;
    let mut loaded = save_round_trip(&city);
    assert_eq!(loaded.state().milestone_mask, 0b1111);
    loaded.step_ticks(1);
    let hud = loaded.hud_snapshot();
    assert_eq!(hud.population, 300);
    assert_eq!(hud.milestone_mask, 0b1111);
    assert_eq!(hud.last_month_net_cents, 0);
    assert_eq!(hud.treasury_cents, balance);
}

#[test]
fn reaching_the_warning_threshold_only_clears_a_warning_on_nonnegative_net() {
    // 两种情形发奖后都刚好达到 ¥2,000，净亏损时仍须保留原预警（§15）。
    for (balance, upkeep, warning) in [(100_000, 0, false), (100_001, 30_000, true)] {
        let mut state = before_close(100);
        state.treasury_cents = balance;
        state.acc_upkeep = upkeep;
        let mut city = SimEngine::from_state(state).unwrap();
        assert!(city.deficit_warning());
        city.step_ticks(2);
        assert_eq!(city.state().treasury_cents, 200_000);
        assert_eq!(city.deficit_warning(), warning);
    }
}

#[test]
fn aid_uses_the_post_reward_balance_and_the_original_net() {
    for (balance, months) in [(-1_100_000, 1), (-1_099_999, 0)] {
        let mut state = before_close(100);
        state.treasury_cents = balance;
        let mut city = SimEngine::from_state(state).unwrap();
        city.step_ticks(2);
        assert_eq!(city.state().treasury_cents, balance + 100_000);
        assert_eq!(city.state().last_month_net_cents, 0);
        assert_eq!(city.state().emergency_aid_months, months);
    }
}
