//! 0.0.5.0 切片 4：§5 区划流转、日结快照和确定性。
mod common;

use sim_core::{clock::TICKS_PER_DAY, game_data::RuleOverrides, hash, save, SimEngine};
use sim_protocol::types::{
    BendDirection, SimCommand, TerrainKind, TileCoord,
    ZoneKind::{self, Commercial, Industrial, Residential},
    TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
};

const SEED: [u8; 32] = [5; 32];
// 区划在 y=1，南面是路。住宅和商业在各自的场景中共用 x=12。
const HOME: usize = 64 + 12;
const SHOP: usize = 64 + 12;
const FACTORY: usize = 64 + 18;

fn apply(city: &mut SimEngine, cmd: SimCommand) {
    let (result, _) = city.apply_command(cmd);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn district(commands: impl IntoIterator<Item = SimCommand>) -> SimEngine {
    let mut city = SimEngine::new_from_seed(SEED).unwrap();
    apply(&mut city, common::coal_plant(0, 0));
    apply(
        &mut city,
        SimCommand::PlaceRoadPath {
            start: TileCoord { x: 1, y: 2 },
            end: TileCoord { x: 31, y: 2 },
            bend: BendDirection::HorizontalFirst,
        },
    );
    apply(&mut city, common::water_tower(6, 1));
    for cmd in commands {
        apply(&mut city, cmd);
    }
    city
}

fn zone(zone: ZoneKind, first: i32, last: i32) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone,
        start: TileCoord { x: first, y: 1 },
        end: TileCoord { x: last, y: 1 },
    }
}

fn park(x: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "park_small".into(),
        anchor: TileCoord { x, y: 1 },
        rotation: 0,
    }
}

fn budget(power: u8, water: u8) -> SimCommand {
    SimCommand::SetBudget {
        power: Some(power),
        water: Some(water),
    }
}

fn taxes(r: u8, business: u8) -> SimCommand {
    SimCommand::SetTaxRates {
        r: Some(r),
        c: Some(business),
        i: Some(business),
    }
}

fn end_day(city: &mut SimEngine, day: u64) {
    city.step_ticks(day * TICKS_PER_DAY - city.state().tick);
}

fn growing_home() -> SimEngine {
    let mut city = district([park(11), park(13), zone(Residential, 12, 12), taxes(0, 9)]);
    end_day(&mut city, 15);
    city
}

#[test]
fn home_upgrades_twice_then_recovers_at_level_one() {
    let mut city = growing_home();
    let id = city.state().tiles[HOME].building_id.unwrap();
    let order = city.state().building_order.clone();
    for (day, level, residents) in [(45, 2, 25), (75, 3, 50)] {
        end_day(&mut city, day - 1);
        assert_eq!(city.state().tiles[HOME].level, level - 1);
        assert_eq!(city.residential_satisfaction(id).unwrap().total, 85);
        assert_eq!(city.building_land_value(id), Some(70));
        assert!(city.hud_snapshot().demand_r > 10);
        assert_eq!(city.state().good_days(id), 29);
        end_day(&mut city, day);
        assert_eq!(city.state().tiles[HOME].level, level);
        assert_eq!(city.state().population, residents);
        assert_eq!(city.state().good_days(id), 0);
        assert!(city.state().power_capacity_dirty && city.state().water_capacity_dirty);
    }

    end_day(&mut city, 90);
    apply(&mut city, budget(0, 100));
    end_day(&mut city, 149);
    assert_eq!(city.state().bad_days(id), 59);
    assert_eq!(city.state().population, 50);
    end_day(&mut city, 150);
    assert_ne!(city.state().tiles[HOME].flags & TILE_FLAG_ABANDONED, 0);
    assert_eq!(city.state().resident_by_building[&id], 0);
    assert_eq!(city.state().population, 0);
    assert_eq!(city.state().bad_days(id), 0);

    apply(&mut city, budget(100, 100));
    end_day(&mut city, 164);
    assert_eq!(city.state().recover_days(id), 14);
    assert_eq!(city.happiness_avg(), None);
    assert_eq!(city.state().population, 0);
    end_day(&mut city, 165);
    let tile = &city.state().tiles[HOME];
    assert_eq!(
        (tile.level, tile.flags, tile.def_id.as_deref()),
        (1, 0, Some("res_lv1"))
    );
    assert_eq!(city.state().population, 10);
    assert_eq!(city.state().recover_days(id), 0);
    assert_eq!(city.state().building_order, order);
}

#[test]
fn an_interruption_restarts_both_abandonment_and_recovery() {
    let mut city = district([zone(Residential, 12, 12)]);
    end_day(&mut city, 90);
    let id = city.state().tiles[HOME].building_id.unwrap();
    apply(&mut city, budget(0, 100));
    end_day(&mut city, 149);
    assert_eq!(city.state().bad_days(id), 59);
    apply(&mut city, budget(100, 100));
    end_day(&mut city, 150);
    assert_eq!(city.state().bad_days(id), 0);
    assert_eq!(city.state().population, 10);

    apply(&mut city, budget(0, 100));
    end_day(&mut city, 210);
    assert_eq!(city.state().population, 0);
    apply(&mut city, budget(100, 100));
    end_day(&mut city, 224);
    assert_eq!(city.state().recover_days(id), 14);
    apply(&mut city, budget(100, 0));
    end_day(&mut city, 225);
    assert_eq!(city.state().recover_days(id), 0);
    assert_eq!(
        city.state().tiles[HOME].flags,
        TILE_FLAG_ABANDONED | TILE_FLAG_NO_WATER
    );
    apply(&mut city, budget(100, 100));
    end_day(&mut city, 239);
    assert_eq!(city.state().recover_days(id), 14);
    assert_eq!(city.state().population, 0);
    end_day(&mut city, 240);
    assert_eq!(city.state().population, 10);
}

#[test]
fn recovery_requires_a_cardinal_road_even_when_water_is_waived() {
    // E3 仅在此用例豁免供水，西侧公园仍导电。拆掉南边的道路后只剩对角道路。
    let mut state = growing_home().state().clone();
    state.tiles[HOME].flags |= TILE_FLAG_ABANDONED;
    let id = state.tiles[HOME].building_id.unwrap();
    let mut city =
        SimEngine::from_state_with_rules(state, RuleOverrides { e3: Some(true) }).unwrap();
    end_day(&mut city, 16);
    assert_eq!(city.state().recover_days(id), 1);
    let road = TileCoord { x: 12, y: 2 };
    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: road,
            end: road,
        },
    );
    end_day(&mut city, 17);
    let score = city.residential_satisfaction(id).unwrap();
    assert_eq!(score.utilities, 10);
    assert!(score.total >= 40 && city.hud_snapshot().demand_r > 0);
    assert_eq!(city.state().recover_days(id), 0);
}

#[test]
fn each_level_requires_both_land_value_and_satisfaction() {
    // 先缺地价，再用滨水地形补足地价但调税扣 3 分，最后恰好达到满意度门槛。
    for (x, level, day, score, value) in [(5, 1, 16, 65, 45), (9, 2, 46, 80, 75)] {
        let mut city = district([zone(Residential, x, x), park(x - 2), taxes(5, 9)]);
        if level == 2 {
            apply(&mut city, park(x + 2));
        }
        end_day(&mut city, day);
        let index = 64 + x as usize;
        let id = city.state().tiles[index].building_id.unwrap();
        assert_eq!(city.state().tiles[index].level, level);
        assert_eq!(city.residential_satisfaction(id).unwrap().total, score);
        assert_eq!(city.building_land_value(id), Some(value - 16));
        assert_eq!(city.state().good_days(id), 0);

        let mut state = city.state().clone();
        state.tiles[x as usize].terrain = TerrainKind::Water;
        let mut city = SimEngine::from_state(state).unwrap();
        apply(&mut city, taxes(6, 9));
        end_day(&mut city, day + 1);
        assert_eq!(city.building_land_value(id), Some(value));
        assert_eq!(city.residential_satisfaction(id).unwrap().total, score - 3);
        assert_eq!(city.state().good_days(id), 0);
        apply(&mut city, taxes(5, 9));
        end_day(&mut city, day + 31);
        assert_eq!(city.state().tiles[index].level, level + 1);
    }
}

#[test]
fn demand_of_ten_resets_good_days_even_with_high_scores() {
    let mut city = growing_home();
    apply(&mut city, zone(Residential, 24, 31));
    end_day(&mut city, 44);
    let id = city.state().tiles[HOME].building_id.unwrap();
    assert_eq!(city.state().good_days(id), 29);
    // 90 人、54 劳动力、0 岗位。住宅税 0% → 1% 使 D_R 从 13 降至 10，T 仍封顶。
    assert_eq!(city.hud_snapshot().demand_r, 13);
    apply(&mut city, taxes(1, 9));
    end_day(&mut city, 45);
    assert_eq!(city.hud_snapshot().demand_r, 10);
    assert_eq!(city.residential_satisfaction(id).unwrap().total, 85);
    assert_eq!(city.state().good_days(id), 0);
    assert_eq!(city.state().tiles[HOME].level, 1);
    apply(&mut city, taxes(0, 9));
    end_day(&mut city, 46);
    assert_eq!(city.state().good_days(id), 1);
}

#[test]
fn grace_waives_only_shortages_and_ends_after_day_ninety() {
    let mut city = district([
        zone(Residential, 2, 2),
        zone(Residential, 12, 12),
        budget(0, 0),
    ]);
    end_day(&mut city, 16);
    let near = city.state().tiles[64 + 2].building_id.unwrap();
    let far = city.state().tiles[HOME].building_id.unwrap();
    assert_eq!(
        city.state().tiles[HOME].flags,
        TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER
    );
    assert_eq!(city.residential_satisfaction(near).unwrap().total, 25);
    assert_eq!(city.state().bad_days(near), 0);
    apply(&mut city, taxes(10, 9));
    end_day(&mut city, 75);
    assert_eq!(city.residential_satisfaction(near).unwrap().total, 22);
    assert_eq!(city.state().bad_days(near), 59);
    end_day(&mut city, 76);
    assert_ne!(city.state().tiles[64 + 2].flags & TILE_FLAG_ABANDONED, 0);
    end_day(&mut city, 90);
    assert_eq!(city.residential_satisfaction(far).unwrap().total, 37);
    assert_eq!(city.state().bad_days(far), 0);
    end_day(&mut city, 91);
    assert_eq!(city.state().bad_days(far), 1);

    // 复电后远端住宅入住，就业项变为 −20。近端住宅仍需公园才能达到复苏线。
    apply(&mut city, budget(100, 100));
    end_day(&mut city, 92);
    assert_eq!(city.residential_satisfaction(near).unwrap().total, 32);
    assert_eq!(city.state().recover_days(near), 0);
    apply(&mut city, park(5));
    end_day(&mut city, 93);
    assert_eq!(city.residential_satisfaction(near).unwrap().total, 40);
    assert_eq!(city.state().recover_days(near), 1);
}

#[test]
fn one_commercial_slot_follows_the_park_regardless_of_index_or_random_draw() {
    let (west, east) = (64 + 12, 64 + 18);
    for (park_x, winner, loser) in [(11, west, east), (19, east, west)] {
        let mut city = district([zone(Commercial, 12, 12), zone(Commercial, 18, 18)]);
        apply(&mut city, park(park_x));
        end_day(&mut city, 5);
        assert_eq!(city.hud_snapshot().demand_c, 20);
        assert_eq!(city.land_value_at(winner as u16), Some(56));
        assert_eq!(city.land_value_at(loser as u16), Some(40));
        assert_eq!(city.state().tiles[winner].flags, TILE_FLAG_CONSTRUCTING);
        assert_eq!(city.state().tiles[loser].flags, 0);
        assert_eq!(city.state().rng.word_pos, 2);
        end_day(&mut city, 6);
        assert_eq!(city.state().tiles[loser].flags, TILE_FLAG_CONSTRUCTING);
        assert_eq!(city.state().rng.word_pos, 3);
    }
}

// §7.2 两税均为 1%，在非月结 Tick 用累加器增量核实实际营业岗位。
fn check_jobs(city: &mut SimEngine, commercial: i64, industrial: i64) {
    let (c, i) = (city.state().acc_tax_c, city.state().acc_tax_i);
    city.step_ticks(1);
    assert_eq!(city.state().acc_tax_c - c, commercial * 3_000 * 100);
    assert_eq!(city.state().acc_tax_i - i, industrial * 3_000 * 100);
}

#[test]
fn business_levels_change_jobs_and_abandoned_loads_wait_for_positive_demand() {
    let setup = district([
        park(11),
        park(13),
        park(17),
        park(19),
        zone(Commercial, 12, 12),
        zone(Industrial, 18, 18),
        zone(Residential, 24, 31),
        taxes(9, 1),
    ]);
    let mut state = setup.state().clone();
    state.tiles[18].terrain = TerrainKind::Water; // 工业北邻水体，Lv2 自身排放后地价仍有 71。
    let mut city = SimEngine::from_state(state).unwrap();
    end_day(&mut city, 15);
    let shop = city.state().tiles[SHOP].building_id.unwrap();
    let factory = city.state().tiles[FACTORY].building_id.unwrap();
    check_jobs(&mut city, 8, 12);
    for (day, level, jobs_c, jobs_i) in [(45, 2, 20, 25), (75, 3, 40, 45)] {
        end_day(&mut city, day - 1);
        for id in [shop, factory] {
            assert_eq!(city.state().good_days(id), 29);
        }
        assert_eq!(city.industrial_suitability(factory).unwrap().total, 85);
        assert_eq!(city.commercial_suitability(shop).unwrap().total, 100);
        end_day(&mut city, day);
        for index in [SHOP, FACTORY] {
            assert_eq!(city.state().tiles[index].level, level);
        }
        check_jobs(&mut city, jobs_c, jobs_i);
    }
    end_day(&mut city, 90);
    apply(&mut city, budget(0, 100));
    end_day(&mut city, 150);
    for index in [SHOP, FACTORY] {
        assert_ne!(city.state().tiles[index].flags & TILE_FLAG_ABANDONED, 0);
    }
    // 复电后空城两项需求均为负；即便经营适宜度达标，复苏也不能计时。
    apply(&mut city, taxes(9, 20));
    apply(&mut city, budget(100, 100));
    end_day(&mut city, 151);
    let hud = city.hud_snapshot();
    assert_eq!((hud.demand_c, hud.demand_i), (-13, -13));
    assert!(city.commercial_suitability(shop).unwrap().total >= 40);
    assert!(city.industrial_suitability(factory).unwrap().total >= 40);
    for id in [shop, factory] {
        assert_eq!(city.state().recover_days(id), 0);
    }
    apply(&mut city, taxes(9, 1));
    end_day(&mut city, 165);
    for id in [shop, factory] {
        assert_eq!(city.state().recover_days(id), 14);
    }
    assert_eq!(city.hud_snapshot().unemployment_bp, 10_000);
    assert_eq!(city.pollution_at(FACTORY as u16), Some(0));
    check_jobs(&mut city, 0, 0);
    end_day(&mut city, 166);
    for index in [SHOP, FACTORY] {
        let tile = &city.state().tiles[index];
        assert_eq!((tile.level, tile.flags), (1, 0));
    }
    check_jobs(&mut city, 8, 12);
}

fn save_city(city: &SimEngine) -> (save::SaveEnvelopeHeader, Vec<u8>) {
    let payload = save::encode_state_payload(city.state()).unwrap();
    let header = save::SaveEnvelopeHeader {
        magic: save::SAVE_MAGIC,
        schema_version: save::SAVE_SCHEMA_VERSION,
        engine_rules_version: save::ENGINE_RULES_VERSION,
        game_data_hash: city.game_data().game_data_hash.clone(),
        city_id: city.state().city_id.clone(),
        revision: 1,
        payload_len: payload.len() as u64,
        checksum: String::new(), // 磁盘封装层另行校验
    };
    (header, payload)
}

#[test]
fn incompatible_headers_reject_the_same_valid_payload() {
    use save::SaveError::{IncompatibleRulesOrData, LegacyBetaSave, UnsupportedFutureVersion};
    let city = growing_home();
    let (mut header, bytes) = save_city(&city);
    let decode = |h: &save::SaveEnvelopeHeader| {
        save::decode_state_payload_with_header(h, &city.game_data().game_data_hash, &bytes)
    };
    assert!(decode(&header).is_ok());
    header.schema_version -= 1;
    assert!(matches!(decode(&header), Err(LegacyBetaSave { .. })));
    header.schema_version = save::SAVE_SCHEMA_VERSION + 1;
    assert!(matches!(
        decode(&header),
        Err(UnsupportedFutureVersion { .. })
    ));
    header.schema_version = save::SAVE_SCHEMA_VERSION;
    header.engine_rules_version -= 1;
    assert_eq!(decode(&header).unwrap_err(), IncompatibleRulesOrData);
    header.engine_rules_version = save::ENGINE_RULES_VERSION;
    header.game_data_hash = "0".repeat(64);
    assert_eq!(decode(&header).unwrap_err(), IncompatibleRulesOrData);
}

// 仅有一座住宅，转换前恰有一个非零计数器。分别验证哈希覆盖、读档和两次独立回放。
fn cross_transition(city: &mut SimEngine, day: u64, expected: (u16, u16, u16)) {
    end_day(city, day - 1);
    let state = city.state();
    let id = state.tiles[HOME].building_id.unwrap();
    let streaks = (
        state.good_days(id),
        state.bad_days(id),
        state.recover_days(id),
    );
    assert_eq!(streaks, expected);
    let data_hash = &city.game_data().game_data_hash;
    let mut cleared = state.clone();
    cleared.good_days_by_building.clear();
    cleared.bad_days_by_building.clear();
    cleared.recover_days_by_building.clear();
    assert_ne!(
        hash::compute_state_hash(&cleared, data_hash),
        city.compute_state_hash()
    );

    let (header, bytes) = save_city(city);
    let decoded = save::decode_state_payload_with_header(&header, data_hash, &bytes).unwrap();
    let restored = SimEngine::from_state(decoded).unwrap();
    let replay = || {
        let mut copy =
            SimEngine::replay_from_seed(SEED, &state.city_id, city.export_replay()).unwrap();
        // 回放仅推进到末条指令，补齐至存档日。
        end_day(&mut copy, day - 1);
        copy
    };
    let mut copies = [restored, replay(), replay()];
    // 读档时、日结前一 Tick、转换当日 K1、次日 K3。
    for ticks in [0, TICKS_PER_DAY - 1, 1, 1] {
        city.step_ticks(ticks);
        let expected_hash = city.compute_state_hash();
        for copy in &mut copies {
            copy.step_ticks(ticks);
            assert_eq!(
                copy.compute_state_hash(),
                expected_hash,
                "tick {}",
                city.state().tick
            );
        }
    }
}

#[test]
fn save_and_two_replays_match_across_upgrades_abandonment_and_recovery() {
    let mut city = growing_home();
    cross_transition(&mut city, 45, (29, 0, 0));
    assert_eq!(city.state().population, 25);
    cross_transition(&mut city, 75, (29, 0, 0));
    assert_eq!(city.state().population, 50);
    end_day(&mut city, 90);
    apply(&mut city, budget(0, 100));
    cross_transition(&mut city, 150, (0, 59, 0));
    assert_eq!(city.state().population, 0);
    apply(&mut city, budget(100, 100));
    cross_transition(&mut city, 165, (0, 0, 14));
    assert_eq!(city.state().population, 10);
}
