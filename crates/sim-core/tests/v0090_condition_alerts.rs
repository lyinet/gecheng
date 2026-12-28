//! 0.0.9.0 切片 3：条件预警的独立查询。
mod common;

use common::{coal_plant, water_tower};
use sim_core::{
    clock::{TICKS_PER_DAY, TICKS_PER_MONTH},
    save, ConditionAlert,
    ConditionAlertKind::{self, *},
    SimEngine,
};
use sim_protocol::types::{
    BendDirection, SimCommand, TileCoord,
    ZoneKind::{self, Commercial, Industrial, Residential},
    TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_NO_WATER,
};

fn fresh() -> SimEngine {
    SimEngine::new_with_seed([9; 32], "alerts").unwrap()
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn apply(city: &mut SimEngine, command: SimCommand) {
    let (result, _) = city.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: BendDirection::HorizontalFirst,
    }
}

fn zone(zone: ZoneKind, first: i32, last: i32) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone,
        start: at(first, 0),
        end: at(last, 0),
    }
}

fn remove(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect { start, end }
}

fn budget(power: u8, water: u8) -> SimCommand {
    SimCommand::SetBudget {
        power: Some(power),
        water: Some(water),
    }
}

fn district() -> SimEngine {
    let mut city = fresh();
    apply(&mut city, coal_plant(0, 0));
    apply(&mut city, road(at(2, 1), at(14, 1)));
    apply(&mut city, water_tower(14, 0));
    city
}

fn industrial_pair() -> SimEngine {
    let mut city = district();
    apply(&mut city, zone(Industrial, 12, 13));
    // 初始工业每天只有一个开工名额。等第 16 天两栋都落成，再执行一次 K3。
    city.step_ticks(16 * TICKS_PER_DAY + 1);
    for tile in &city.state().tiles[12..=13] {
        assert!(tile.is_anchor && tile.level == 1, "{tile:?}");
    }
    city
}

fn buildings(kind: ConditionAlertKind, count: u32, target: u16) -> ConditionAlert {
    ConditionAlert {
        kind,
        affected_count: count,
        target_index: Some(target),
    }
}

fn citywide(kind: ConditionAlertKind) -> ConditionAlert {
    ConditionAlert {
        kind,
        affected_count: 0,
        target_index: None,
    }
}

fn assert_alerts(city: &SimEngine, expected: &[ConditionAlert]) {
    let alerts = city.condition_alerts();
    assert_eq!(alerts, expected, "tick {}", city.state().tick);
    let hud = city.hud_snapshot();
    assert_eq!(hud.alerts, expected);
    let has = |kind| alerts.iter().any(|alert| alert.kind == kind);
    assert_eq!(hud.power_outage, has(PowerOutage), "{alerts:?}");
    assert_eq!(hud.water_outage, has(WaterShortage), "{alerts:?}");
    assert_eq!(hud.deficit_warning, has(FiscalDeficit), "{alerts:?}");
    assert_eq!(
        hud.alerts_count,
        u16::from(has(PowerOutage)) + u16::from(has(WaterShortage)),
        "{alerts:?}"
    );
}

#[test]
fn new_city_has_no_labor_force_or_alerts() {
    let city = fresh();
    assert_eq!(city.hud_snapshot().unemployment_bp, 0);
    assert_alerts(&city, &[]);
}

#[test]
fn power_outage_merges_buildings_and_clears_when_supply_returns() {
    let mut city = industrial_pair();
    apply(&mut city, budget(0, 100));
    assert_alerts(&city, &[]);
    city.step_ticks(1);
    let seq = city.state_seq();
    let hash = city.compute_state_hash();
    assert_alerts(&city, &[buildings(PowerOutage, 2, 12)]);
    assert_eq!(city.state_seq(), seq);
    assert_eq!(city.compute_state_hash(), hash);

    apply(&mut city, budget(100, 100));
    city.step_ticks(1);
    assert_alerts(&city, &[]);

    // 道路断开后水塔仍在工业侧，电站虽有余量却无法供电。
    let bridge = at(7, 1);
    apply(&mut city, remove(bridge, bridge));
    city.step_ticks(1);
    let hud = city.hud_snapshot();
    assert!(hud.power_supply > hud.power_demand);
    assert_alerts(&city, &[buildings(PowerOutage, 2, 12)]);
    apply(&mut city, road(bridge, bridge));
    city.step_ticks(1);
    assert_alerts(&city, &[]);
}

#[test]
fn water_shortage_survives_save_until_the_next_supply_publication() {
    let mut city = industrial_pair();
    apply(&mut city, budget(100, 0));
    city.step_ticks(1);
    let shortage = [buildings(WaterShortage, 2, 12)];
    assert_alerts(&city, &shortage);

    // 暂停时已恢复拨款，存档须保留上次 K3 的断供结果。
    apply(&mut city, budget(100, 100));
    assert_alerts(&city, &shortage);
    let metadata = save::SaveMetadata {
        city_name: city.state().city_name.clone(),
        updated_at: 1_800_000_000_000,
        display_version: "0.0.1.0".into(),
        map_preset: city.state().map_id.clone(),
    };
    let bytes = save::encode_envelope(&city, 1, &metadata).unwrap();
    let mut loaded = save::decode_envelope(&bytes).unwrap().engine;
    assert_alerts(&loaded, &shortage);
    for engine in [&mut city, &mut loaded] {
        engine.step_ticks(1);
        assert_alerts(engine, &[]);
    }
}

#[test]
fn only_completed_anchors_count_even_with_four_unserved_tiles() {
    let mut city = fresh();
    apply(&mut city, road(at(2, 1), at(3, 1)));
    apply(&mut city, zone(Residential, 2, 3));
    city.step_ticks(1);
    assert_alerts(&city, &[]);
    city.step_ticks(5 * TICKS_PER_DAY);
    for tile in &city.state().tiles[2..=3] {
        assert_ne!(tile.flags & TILE_FLAG_CONSTRUCTING, 0);
    }
    assert_alerts(&city, &[]);

    // 借用电站的 2×2 占格和序号，预置一栋缺水缺电的工厂。
    apply(&mut city, coal_plant(8, 0));
    let mut state = city.state().clone();
    let id = state.tiles[8].building_id.unwrap();
    for tile in &mut state.tiles {
        if tile.building_id == Some(id) {
            tile.def_id = Some("ai_auto_factory".into());
        }
    }
    let mut city = SimEngine::from_state(state).unwrap();
    let power = buildings(PowerOutage, 1, 8);
    let water = buildings(WaterShortage, 1, 8);
    let outages = TILE_FLAG_NO_POWER | TILE_FLAG_NO_WATER;
    // 原始格仍保留旧标记，查询应立即看到读档时重建的两网分配。
    assert_eq!(city.state().tiles[8].flags & outages, 0);
    assert_alerts(&city, &[power, water]);
    city.step_ticks(1);
    for index in [8, 9, 72, 73] {
        assert_eq!(city.state().tiles[index].flags & outages, outages);
    }
    assert_alerts(&city, &[power, water]);
}

fn with_treasury(cents: i64) -> SimEngine {
    let mut state = fresh().state().clone();
    state.treasury_cents = cents;
    SimEngine::from_state(state).unwrap()
}

#[test]
fn deficit_threshold_is_strict_and_refund_waits_for_a_break_even_month() {
    let deficit = [citywide(FiscalDeficit)];
    assert_alerts(&with_treasury(199_999), &deficit);
    assert_alerts(&with_treasury(200_000), &[]);

    let mut city = with_treasury(218_200);
    let first = at(0, 0);
    let second = at(1, 0);
    apply(&mut city, road(first, first));
    city.step_ticks(TICKS_PER_MONTH);
    assert_eq!(city.state().last_month_net_cents, -200);
    assert_alerts(&city, &[]);

    apply(&mut city, road(second, second));
    assert_eq!(city.state().treasury_cents, 198_000);
    assert_alerts(&city, &deficit);
    apply(&mut city, remove(second, second));
    assert_eq!(city.state().treasury_cents, 201_000);
    assert!(city.state().deficit_warning_held);
    assert_alerts(&city, &deficit);
    apply(&mut city, remove(first, first));
    city.step_ticks(TICKS_PER_MONTH);
    assert_eq!(city.state().last_month_net_cents, 0);
    assert!(!city.state().deficit_warning_held);
    assert_alerts(&city, &[]);
}

#[test]
fn two_consecutive_losses_trigger_deficit_even_with_sufficient_cash() {
    let mut city = fresh();
    apply(&mut city, road(at(0, 0), at(0, 0)));
    city.step_ticks(2 * TICKS_PER_MONTH - 1);
    assert!(city.state().last_month_net_cents < 0);
    assert_alerts(&city, &[]);
    city.step_ticks(1);
    assert!(city.state().treasury_cents >= 200_000);
    assert!(city.state().last_month_net_cents < 0);
    assert_alerts(&city, &[citywide(FiscalDeficit)]);
    apply(&mut city, remove(at(0, 0), at(0, 0)));
    city.step_ticks(TICKS_PER_MONTH);
    assert_alerts(&city, &[]);
}

#[test]
fn residential_pollution_excludes_abandoned_homes_and_clears_at_fifty() {
    let mut city = district();
    let park = |anchor| SimCommand::PlaceBuilding {
        def_id: "park_small".into(),
        anchor,
        rotation: 0,
    };
    apply(&mut city, zone(Residential, 2, 2));
    apply(&mut city, zone(Residential, 4, 4));
    apply(&mut city, zone(Industrial, 9, 9));
    apply(&mut city, park(at(8, 0)));
    city.step_ticks(16 * TICKS_PER_DAY);
    // 下标 4 距电站 3 格、工业 5 格、公园 4 格，K1 污染为 49 + 3 - 1。
    assert_eq!(city.pollution_at(2), Some(63));
    assert_eq!(city.pollution_at(4), Some(51));
    assert_alerts(&city, &[buildings(ResidentialPollution, 2, 2)]);

    let mut state = city.state().clone();
    state.tiles[2].flags |= TILE_FLAG_ABANDONED;
    let mut city = SimEngine::from_state(state).unwrap();
    let abandoned = buildings(Abandoned, 1, 2);
    let active = [buildings(ResidentialPollution, 1, 4), abandoned];
    assert_alerts(&city, &active);

    apply(&mut city, park(at(6, 2)));
    assert_alerts(&city, &active);
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(city.pollution_at(2), Some(63));
    assert_eq!(city.pollution_at(4), Some(50));
    assert_alerts(&city, &[abandoned]);
}

#[test]
fn high_unemployment_clears_at_exactly_eighteen_percent() {
    let mut city = district();
    apply(&mut city, road(at(15, 1), at(18, 1)));
    apply(&mut city, zone(Residential, 5, 9));
    apply(&mut city, zone(Industrial, 16, 18));
    city.step_ticks(18 * TICKS_PER_DAY);

    // 预置等级，沿用真实落成的锚点、序号和路网。250 人对应 150 劳动力，
    // 两栋三级工业和一栋二级工业提供 45 + 45 + 25 = 115 个岗位。
    let mut state = city.state().clone();
    for tile in &mut state.tiles[5..=9] {
        let id = tile.building_id.unwrap();
        tile.level = 3;
        tile.def_id = Some("res_lv3".into());
        state.resident_by_building.insert(id, 50);
    }
    state.population = 250;
    for (index, level, name) in [(16, 3, "ind_lv3"), (17, 3, "ind_lv3"), (18, 2, "ind_lv2")] {
        let tile = &mut state.tiles[index];
        tile.level = level;
        tile.def_id = Some(name.into());
    }
    let mut city = SimEngine::from_state(state).unwrap();
    assert_eq!(city.hud_snapshot().unemployment_bp, 2_333);
    assert_alerts(&city, &[citywide(HighUnemployment)]);

    // 新增一级商业的 8 个岗位，失业率降到 27 / 150。
    apply(&mut city, zone(Commercial, 12, 12));
    city.step_ticks(15 * TICKS_PER_DAY + 1);
    assert_eq!(city.hud_snapshot().unemployment_bp, 1_800);
    assert_alerts(&city, &[]);
}

#[test]
fn six_alerts_stay_in_order_and_demolition_clears_abandoned_island() {
    let mut city = district();
    apply(&mut city, zone(Residential, 2, 3));
    apply(&mut city, road(at(20, 1), at(21, 1)));
    apply(&mut city, zone(Residential, 20, 21));
    // 近端住宅有水电但污染高、没有岗位。孤岛在宽容期后连续断供 60 天。
    city.step_ticks(150 * TICKS_PER_DAY + 1);
    let deficit = citywide(FiscalDeficit);
    let pollution = buildings(ResidentialPollution, 2, 2);
    let unemployment = citywide(HighUnemployment);
    assert_alerts(
        &city,
        &[
            buildings(PowerOutage, 2, 20),
            buildings(WaterShortage, 2, 20),
            deficit,
            pollution,
            unemployment,
            buildings(Abandoned, 2, 20),
        ],
    );

    apply(&mut city, remove(at(20, 0), at(21, 0)));
    city.step_ticks(1);
    assert_alerts(&city, &[deficit, pollution, unemployment]);
}
