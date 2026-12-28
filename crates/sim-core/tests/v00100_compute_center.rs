//! §4、§7.2–7.4、§12 算力中心。建拆走普通指令，计税和结账走实际 Tick。

use sim_core::{clock::TICKS_PER_MONTH, hash::compute_state_hash, save, SimEngine};
use sim_protocol::types::{
    BendDirection, CommandErrorCode, CommandResult, SimCommand, TerrainKind, TileCoord,
    TileOccupancy, TileRejectReason, ZoneKind, TILE_FLAG_ABANDONED, TILE_FLAG_STALLED,
};

const CENTER: &str = "ai_compute_center";
const MS2: u8 = 1 << 1;

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn place(def_id: &str, x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: def_id.into(),
        anchor: at(x, y),
        rotation: 0,
    }
}

fn apply(city: &mut SimEngine, command: SimCommand) -> CommandResult {
    let (result, _) = city.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
    result
}

fn reject(city: &mut SimEngine, command: SimCommand) -> CommandResult {
    let before = city.state().clone();
    let (result, dirty) = city.apply_command(command);
    assert!(!result.ok && result.accepted_tiles.is_empty() && dirty.is_empty());
    assert_eq!(result.total_cost_cents, 0);
    assert_eq!(city.state().treasury_cents, before.treasury_cents);
    assert_eq!(city.state().tiles, before.tiles);
    assert_eq!(city.state().next_entity_id, before.next_entity_id);
    assert_eq!(city.state().building_order, before.building_order);
    result
}

fn fresh() -> SimEngine {
    SimEngine::new_with_seed([10; 32], "compute-center").unwrap()
}

fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: BendDirection::HorizontalFirst,
    }
}

/// y = 2 的七格道路同时连接电站、水塔和上方三个 2×2 地块。
fn supplied_city() -> SimEngine {
    let mut state = fresh().state().clone();
    state.milestone_mask = MS2;
    state.treasury_cents = 8_000_000;
    let mut city = SimEngine::from_state(state).unwrap();
    apply(&mut city, place("power_coal_s", 0, 0));
    apply(&mut city, place("water_tower_s", 0, 2));
    apply(&mut city, road(at(1, 2), at(7, 2)));
    city
}

#[test]
fn ms2_requires_month_close_and_survives_population_loss() {
    let mut city = fresh();
    let locked = reject(&mut city, place(CENTER, 8, 0));
    assert!(matches!(
        locked.error,
        Some(CommandErrorCode::InvalidArgument { .. })
    ));
    assert_eq!(locked.rejected_tiles[0].reason, TileRejectReason::Locked);
    assert_eq!(locked.rejected_tiles[0].index, Some(8));

    // 月结前已有 300 人，尚未发奖。断供住宅保留住户。
    let mut state = city.state().clone();
    state.tick = TICKS_PER_MONTH - 1;
    state.day = 30;
    state.population = 300;
    for tile in &mut state.tiles[..6] {
        let id = u64::from(tile.index) + 1;
        tile.occupancy = TileOccupancy::Building;
        tile.zone = Some(ZoneKind::Residential);
        tile.def_id = Some("res_lv3".into());
        tile.level = 3;
        tile.is_anchor = true;
        tile.building_id = Some(id);
        state.resident_by_building.insert(id, 50);
        state.building_order.by_id.insert(id, id);
        state.building_order.last_seq = id;
        state.next_entity_id = id + 1;
    }
    let mut city = SimEngine::from_state(state).unwrap();
    assert_eq!(city.state().population, 300);
    let locked = reject(&mut city, place(CENTER, 8, 0));
    assert_eq!(locked.rejected_tiles[0].reason, TileRejectReason::Locked);
    city.step_ticks(1);
    assert_ne!(city.state().milestone_mask & MS2, 0);
    let before = city.state().treasury_cents;
    let built = apply(&mut city, place(CENTER, 8, 0));
    assert_eq!(built.total_cost_cents, 1_500_000);
    assert_eq!(city.state().treasury_cents, before - 1_500_000);
    assert_eq!(built.accepted_tiles, [8, 9, 72, 73]);
    let id = city.state().tiles[8].building_id.unwrap();
    assert!(city.state().building_order.by_id.contains_key(&id));
    for index in built.accepted_tiles {
        let tile = &city.state().tiles[usize::from(index)];
        assert_eq!(tile.occupancy, TileOccupancy::Building);
        assert_eq!(tile.def_id.as_deref(), Some(CENTER));
        assert_eq!(tile.building_id, Some(id));
        assert_eq!(tile.is_anchor, index == 8);
    }

    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(0, 0),
            end: at(5, 0),
        },
    );
    assert_eq!(city.state().population, 0);
    assert_ne!(city.state().milestone_mask & MS2, 0);
    apply(&mut city, place(CENTER, 10, 0));
}

#[test]
fn footprint_and_cost_are_atomic_and_factory_stays_unsupported() {
    let mut state = fresh().state().clone();
    state.milestone_mask = 0b1111;
    state.treasury_cents = 1_499_999;
    state.tiles[65].terrain = TerrainKind::Water;
    let mut city = SimEngine::from_state(state).unwrap();
    let bad = reject(&mut city, place(CENTER, 0, 0));
    assert_eq!(
        bad.rejected_tiles[0].reason,
        TileRejectReason::InvalidTerrain
    );
    let short = reject(&mut city, place(CENTER, 2, 0));
    assert!(matches!(
        short.error,
        Some(CommandErrorCode::InsufficientFunds { .. })
    ));
    let factory = reject(&mut city, place("ai_auto_factory", 2, 0));
    assert!(matches!(
        factory.error,
        Some(CommandErrorCode::UnsupportedInVersion { .. })
    ));
}

#[test]
fn full_month_tax_uses_each_rank_once_and_credits_the_treasury() {
    let mut city = supplied_city();
    apply(&mut city, place("power_coal_s", 2, 3));
    for (x, n, tax) in [(2, 1u32, 150_000i64), (4, 2, 255_000), (6, 3, 330_000)] {
        apply(&mut city, place(CENTER, x, 0));
        let before = city.state().treasury_cents;
        city.step_ticks(TICKS_PER_MONTH);
        let hud = city.hud_snapshot();
        assert_eq!(hud.power_supply, 2_000);
        assert_eq!(hud.power_demand, 450 * n);
        assert_eq!(hud.water_demand, 20 * n);
        assert!(!hud.power_outage && !hud.water_outage);
        assert_eq!(city.inspect_building(67).unwrap().jobs, 20);
        assert_eq!(hud.demand_r, 40 + 20 * n as i8);
        let record = hud.monthly_records.last().unwrap();
        let upkeep = 2 * 40_000 + 10_000 + 7 * 200 + i64::from(n) * 50_000;
        assert_eq!(record.industrial_tax_cents, 0);
        assert_eq!(record.ai_tax_cents, tax);
        assert_eq!(record.road_upkeep_cents, upkeep);
        assert_eq!(record.net_cents, tax - upkeep);
        assert_eq!(hud.last_month_net_cents, record.net_cents);
        assert_eq!(hud.treasury_cents, before + record.net_cents);
    }
}

#[test]
fn mid_month_demolition_reranks_only_the_remaining_ticks() {
    let mut city = supplied_city();
    apply(&mut city, place("power_coal_s", 2, 3));
    for x in [6, 2, 4] {
        apply(&mut city, place(CENTER, x, 0));
    }
    city.step_ticks(TICKS_PER_MONTH / 2);
    let accrued = city.state().acc_tax_ai;
    assert_eq!(accrued, 165_000i64 * 3_000_000);

    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(7, 1),
            end: at(7, 1),
        },
    );
    assert_eq!(city.state().acc_tax_ai, accrued);
    city.step_ticks(TICKS_PER_MONTH / 2);

    // 前半月三座合计 330,000 / 2，后半月剩余两座按 100% 和 70% 合计 255,000 / 2。
    let record = &city.state().monthly_records[0];
    let upkeep = 2 * 40_000 + 10_000 + 7 * 200 + (3 + 2) * 50_000 / 2;
    assert_eq!(record.ai_tax_cents, 292_500);
    assert_eq!(record.road_upkeep_cents, upkeep);
    assert_eq!(city.state().acc_tax_ai, 0);
}

#[test]
fn insufficient_power_or_water_stops_tax_and_jobs_but_keeps_upkeep() {
    let mut city = supplied_city();
    apply(&mut city, place(CENTER, 2, 0));
    let budget = |power, water| SimCommand::SetBudget {
        power: Some(power),
        water: Some(water),
    };
    apply(&mut city, budget(44, 100));
    city.step_ticks(TICKS_PER_MONTH);
    let hud = city.hud_snapshot();
    assert_eq!((hud.power_supply, hud.power_demand), (440, 450));
    assert!(hud.power_outage && !hud.water_outage);
    assert_eq!(city.inspect_building(2).unwrap().jobs, 0);
    assert_eq!(hud.demand_r, 40);
    let record = &hud.monthly_records[0];
    assert_eq!(record.ai_tax_cents, 0);
    assert_eq!(record.road_upkeep_cents, 17_600 + 10_000 + 7 * 200 + 50_000);
    assert_eq!(record.net_cents, -record.road_upkeep_cents);

    // 供电正好 450 时恢复运转，后半月断水。
    apply(&mut city, budget(45, 100));
    city.step_ticks(TICKS_PER_MONTH / 2);
    assert_eq!(city.inspect_building(2).unwrap().jobs, 20);
    assert_eq!(city.hud_snapshot().demand_r, 60);
    apply(&mut city, budget(45, 0));
    city.step_ticks(TICKS_PER_MONTH / 2);
    let b = city.inspect_building(2).unwrap();
    assert_eq!((b.powered, b.watered, b.jobs), (Some(true), Some(false), 0));
    assert_eq!(city.hud_snapshot().demand_r, 40);
    let record = &city.state().monthly_records[1];
    assert_eq!(record.industrial_tax_cents, 0);
    assert_eq!(record.ai_tax_cents, 75_000);
    assert_eq!(record.road_upkeep_cents, 18_000 + 5_000 + 7 * 200 + 50_000);
}

#[test]
fn stalled_or_abandoned_centers_with_both_utilities_still_hold_their_rank() {
    let mut city = supplied_city();
    apply(&mut city, place(CENTER, 2, 0));
    apply(&mut city, place(CENTER, 4, 0));
    for flag in [TILE_FLAG_STALLED, TILE_FLAG_ABANDONED] {
        let mut state = city.state().clone();
        for index in [2, 3, 66, 67] {
            state.tiles[index].flags |= flag;
        }
        let mut stopped = SimEngine::from_state(state).unwrap();
        stopped.step_ticks(1);
        let b = stopped.inspect_building(2).unwrap();
        assert_eq!((b.powered, b.watered, b.jobs), (Some(true), Some(true), 0));
        assert_eq!(stopped.hud_snapshot().demand_r, 60);
        assert_eq!(stopped.state().acc_tax_ai, 150_000 * 70 * 100);
    }
}

#[test]
fn offline_first_center_keeps_its_rank_until_demolished() {
    let mut city = supplied_city();
    // 右侧孤岛只有水，先建的中心在行主序中反而靠后。
    apply(&mut city, road(at(10, 2), at(10, 2)));
    apply(&mut city, place("water_tower_s", 11, 2));
    let first = apply(&mut city, place(CENTER, 10, 0));
    let id = city.state().tiles[10].building_id.unwrap();
    apply(&mut city, place(CENTER, 2, 0));
    city.step_ticks(TICKS_PER_MONTH);
    let b = city.inspect_building(10).unwrap();
    assert_eq!((b.powered, b.watered), (Some(false), Some(true)));
    assert_eq!(city.state().monthly_records[0].ai_tax_cents, 105_000);

    let before = city.state().treasury_cents;
    let removed = apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(10, 1),
            end: at(11, 1),
        },
    );
    assert_eq!(removed.accepted_tiles, first.accepted_tiles);
    assert_eq!(removed.total_cost_cents, -450_000);
    assert_eq!(city.state().treasury_cents, before + 450_000);
    assert!(!city.state().building_order.by_id.contains_key(&id));
    for index in removed.accepted_tiles {
        let tile = &city.state().tiles[usize::from(index)];
        assert_eq!(tile.occupancy, TileOccupancy::Empty);
        assert_eq!(tile.building_id, None);
    }
    city.step_ticks(TICKS_PER_MONTH);
    assert_eq!(city.state().monthly_records[1].ai_tax_cents, 150_000);
}

fn save_bytes(city: &SimEngine) -> Vec<u8> {
    let metadata = save::SaveMetadata {
        city_name: city.state().city_name.clone(),
        updated_at: 1_800_000_000_000,
        display_version: "0.0.1.0".into(),
        map_preset: city.state().map_id.clone(),
    };
    save::encode_envelope(city, 1, &metadata).unwrap()
}

#[test]
fn mid_month_save_preserves_sequence_outages_and_tax_remainder() {
    let mut city = supplied_city();
    apply(&mut city, place(CENTER, 2, 0));
    apply(&mut city, place(CENTER, 10, 0));
    let mut state = city.state().clone();
    // 故意让断水断电的中心序号更早，防止误用 ID 或地图顺序。
    let on = state.tiles[2].building_id.unwrap();
    let off = state.tiles[10].building_id.unwrap();
    let order = &mut state.building_order.by_id;
    let (a, b) = (order[&on], order[&off]);
    order.insert(on, b);
    order.insert(off, a);
    assert!(off > on && order[&off] < order[&on]);
    // 当前三个档次的单 Tick 增量都能整除月结分母，预置非零余数。
    state.acc_tax_ai = 1_234_567;
    let mut city = SimEngine::from_state(state).unwrap();
    city.step_ticks(137);
    let mut loaded = save::decode_envelope(&save_bytes(&city)).unwrap().engine;
    let expected = 1_234_567 + 137i64 * 150_000 * 70 * 100;
    assert_eq!(loaded.state().acc_tax_ai, expected);
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
    for engine in [&mut city, &mut loaded] {
        engine.step_ticks(TICKS_PER_MONTH - 137);
        assert_eq!(engine.state().monthly_records[0].ai_tax_cents, 105_000);
        assert_eq!(engine.state().acc_tax_ai, 1_234_567);
    }
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
    let restored = save::decode_envelope(&save_bytes(&loaded)).unwrap().engine;
    assert_eq!(restored.compute_state_hash(), city.compute_state_hash());
    assert_eq!(
        restored.state().monthly_records,
        city.state().monthly_records
    );
}

#[test]
fn both_ai_amounts_independently_affect_the_state_hash() {
    let mut city = fresh();
    city.step_ticks(TICKS_PER_MONTH);
    let baseline = city.compute_state_hash();
    let data = &city.game_data().game_data_hash;
    let mut state = city.state().clone();
    state.acc_tax_ai = 1;
    assert_ne!(compute_state_hash(&state, data), baseline);
    state.acc_tax_ai = 0;
    state.monthly_records[0].ai_tax_cents = 1;
    assert_ne!(compute_state_hash(&state, data), baseline);
}

#[test]
fn old_save_omitting_both_ai_fields_loads_and_ipc_still_sends_zero() {
    let mut city = fresh();
    city.step_ticks(TICKS_PER_MONTH);
    let bytes = save_bytes(&city);
    let payload = std::str::from_utf8(&bytes[save::SAVE_HEADER_LEN..]).unwrap();
    assert!(!payload.contains("acc_tax_ai"));
    assert!(!payload.contains("ai_tax_cents"));
    let loaded = save::decode_envelope(&bytes).unwrap().engine;
    assert_eq!(loaded.state().acc_tax_ai, 0);
    assert_eq!(loaded.state().monthly_records[0].ai_tax_cents, 0);
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
    let hud = serde_json::to_value(loaded.hud_snapshot()).unwrap();
    assert_eq!(hud["monthly_records"][0]["ai_tax_cents"], 0);
}
