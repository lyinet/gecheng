//! P0-13 供水拓扑、整栋分配和只读查询。
mod common;

use sim_core::{
    clock::TICKS_PER_DAY,
    coord_to_index, map, save,
    water::{self, WaterComponent},
    SimEngine, SimState,
};
use sim_protocol::types::{
    BendDirection::HorizontalFirst,
    SimCommand, TileCoord,
    ZoneKind::{self, Commercial, Industrial, Residential},
    TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_STALLED,
};

fn fresh() -> SimEngine {
    SimEngine::new_from_seed([42; 32]).unwrap()
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn index(x: i32, y: i32) -> usize {
    usize::from(coord_to_index(at(x, y)).unwrap())
}

fn apply(engine: &mut SimEngine, command: SimCommand) {
    let (result, _) = engine.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn tower(x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "water_tower_s".into(),
        anchor: at(x, y),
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

fn zone(zone: ZoneKind, pos: TileCoord) -> SimCommand {
    SimCommand::PlaceZoneRect {
        zone,
        start: pos,
        end: pos,
    }
}

fn remove(pos: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect {
        start: pos,
        end: pos,
    }
}

fn town() -> SimEngine {
    let mut e = fresh();
    apply(&mut e, tower(0, 0));
    apply(&mut e, road(at(0, 1), at(7, 1)));
    for (x, kind) in [(1, Residential), (4, Commercial), (7, Industrial)] {
        apply(&mut e, zone(kind, at(x, 0)));
    }
    e.step_ticks(15 * TICKS_PER_DAY);
    e
}

#[test]
fn water_grid_serves_all_roadside_loads_without_changing_state() {
    let e = town();
    let before = e.state().clone();
    let hash = e.compute_state_hash();
    let seq = e.state_seq();
    let grid = e.water_grid();
    assert_eq!(grid, e.water_grid());
    assert_eq!(e.state(), &before);
    assert_eq!(e.compute_state_hash(), hash);
    assert_eq!(e.state_seq(), seq);

    assert_eq!((grid.water_supply, grid.water_demand), (600, 5));
    assert!(!grid.water_outage);
    assert_eq!(grid.components.len(), 1);
    let component = WaterComponent {
        has_source: true,
        supply: 600,
        demand: 5,
        allocated: 5,
    };
    for i in [0, 1, 4, 7, 64, 71] {
        assert_eq!(grid.component_for_tile(i), Some((0, component)));
        assert!(grid.tiles[usize::from(i)].watered);
    }
    assert_eq!(grid.component_for_tile(2), None);
    assert_eq!(grid.component_for_tile(map::COUNT as u16), None);
    assert_eq!(grid.component_for_tile(u16::MAX), None);
}

#[test]
fn removing_a_road_cuts_supply_despite_city_surplus_and_rebuilding_restores_it() {
    let mut e = town();
    let before = e.water_grid();
    apply(&mut e, remove(at(3, 1)));
    let grid = e.water_grid();
    assert_eq!((grid.water_supply, grid.water_demand), (600, 5));
    assert!(grid.water_outage);
    assert_eq!(grid.components.len(), 2);
    assert_eq!(grid.components[&0].allocated, 2);
    assert_eq!(
        grid.components[&68],
        WaterComponent {
            demand: 3,
            ..Default::default()
        }
    );
    assert!(grid.tiles[1].watered);
    assert!(!grid.tiles[4].watered && !grid.tiles[7].watered);
    apply(&mut e, road(at(3, 1), at(3, 1)));
    assert_eq!(e.water_grid(), before);
}

#[test]
fn tower_contact_alone_cannot_supply_a_building_without_a_road() {
    let mut e = town();
    // 住宅只剩西侧的水塔。水塔自身仍与南侧道路相连。
    apply(&mut e, remove(at(1, 1)));
    apply(&mut e, tower(3, 0));
    let grid = e.water_grid();
    let id = e.state().tiles[1].building_id.unwrap();
    // 两条有水道路均只与住宅对角接触，不能绕过直接邻路要求。
    assert!(grid.tiles[64].watered && grid.tiles[66].watered);
    assert_eq!(grid.component_for_tile(1), None);
    assert!(grid.buildings[&id].is_unwatered_load());
    assert_eq!(grid.water_demand, 5);
    assert_eq!(grid.components[&0].demand, 0);
    assert_eq!(grid.components[&3].allocated, 3);
    assert!(grid.water_outage);
}

#[test]
fn diagonal_row_boundary_and_power_line_do_not_connect_and_isolated_tower_has_no_output() {
    let mut e = fresh();
    for pos in [at(63, 0), at(0, 1), at(1, 2), at(4, 2)] {
        apply(&mut e, road(pos, pos));
    }
    apply(&mut e, tower(2, 2));
    apply(
        &mut e,
        SimCommand::PlacePowerLinePath {
            start: at(3, 2),
            end: at(3, 2),
            bend: HorizontalFirst,
        },
    );
    apply(&mut e, tower(1, 0));
    let grid = e.water_grid();
    assert_eq!(
        grid.components.keys().copied().collect::<Vec<_>>(),
        [1, 63, 64, 129, 132]
    );
    assert_eq!(grid.component_for_tile(131), None);
    assert_eq!(grid.components[&1], WaterComponent::default());
    assert_eq!(grid.water_supply, 600);
    assert!(!grid.water_outage);
    assert!(grid.tiles[129].watered);
    for i in [1, 63, 64, 132] {
        assert!(!grid.tiles[i].watered);
    }
}

#[test]
fn isolated_tower_and_roadless_home_keep_only_the_city_demand() {
    let mut e = fresh();
    apply(&mut e, tower(0, 0));
    apply(&mut e, road(at(0, 1), at(1, 1)));
    apply(&mut e, zone(Residential, at(1, 0)));
    e.step_ticks(15 * TICKS_PER_DAY);
    assert!(e.water_grid().tiles[1].watered);
    apply(
        &mut e,
        SimCommand::BulldozeRect {
            start: at(0, 1),
            end: at(1, 1),
        },
    );

    let grid = e.water_grid();
    let tower = &grid.buildings[&e.state().tiles[0].building_id.unwrap()];
    let home = &grid.buildings[&e.state().tiles[1].building_id.unwrap()];
    assert!(!tower.is_source && !tower.is_unwatered_load());
    assert_eq!(grid.components[&0], WaterComponent::default());
    assert_eq!(home.component_id, None);
    assert!(home.is_unwatered_load() && grid.water_outage);
    assert_eq!((grid.water_supply, grid.water_demand), (0, 2));
    // Lv1 住宅水电各需 2，未接路仍计入两项全城需求。
    assert_eq!(e.power_grid().total_demand, grid.water_demand);
}

#[test]
fn one_tower_bridges_roads_and_retains_source_status_at_zero_budget() {
    let mut e = fresh();
    apply(&mut e, tower(1, 1));
    for x in [0, 2] {
        apply(&mut e, road(at(x, 1), at(x, 1)));
        apply(&mut e, zone(Residential, at(x, 0)));
    }
    apply(&mut e, road(at(4, 1), at(4, 1)));
    e.step_ticks(16 * TICKS_PER_DAY);
    let mut state = e.state().clone();
    let id = state.tiles[65].building_id.unwrap();
    for (pct, supply) in [(100, 600), (70, 420), (0, 0)] {
        state.budget_water = pct;
        let grid = water::evaluate(&state, e.game_data());
        assert_eq!(grid.components.len(), 2);
        assert_eq!(grid.components[&68], WaterComponent::default());
        assert!(grid.buildings[&id].is_source);
        assert_eq!(grid.buildings[&id].supply, supply);
        assert_eq!(
            grid.components[&64],
            WaterComponent {
                has_source: true,
                supply,
                demand: 4,
                allocated: if pct == 0 { 0 } else { 4 }
            }
        );
        assert_eq!(grid.water_outage, pct == 0);
        for i in [0, 2] {
            let home = &grid.buildings[&state.tiles[i].building_id.unwrap()];
            assert_eq!(home.component_id, Some(64));
            assert_eq!(home.is_unwatered_load(), pct == 0);
        }
    }
}

#[test]
fn towers_bridge_roads_but_only_directly_adjacent_sources_count_and_round_individually() {
    let mut e = fresh();
    apply(&mut e, road(at(0, 1), at(0, 1)));
    apply(&mut e, tower(1, 1));
    apply(&mut e, tower(2, 1));
    apply(&mut e, road(at(3, 1), at(3, 1)));
    apply(&mut e, tower(1, 0)); // 连着另一座塔，自己不邻路。
    let mut state = e.state().clone();
    state.budget_power = 0;
    for (pct, expected) in [(100, 1200), (70, 840), (0, 0)] {
        state.budget_water = pct;
        let grid = water::evaluate(&state, e.game_data());
        assert_eq!(grid.components.len(), 1);
        assert_eq!(grid.water_supply, expected);
        assert_eq!(grid.components[&1].supply, expected);
        assert!(grid.components[&1].has_source);
        assert!(!grid.water_outage);
        for i in [64, 67] {
            assert_eq!(grid.tiles[i].component_id, Some(1));
            assert_eq!(grid.tiles[i].watered, pct > 0);
        }
    }

    // 600 的整百分比没有余数，用 601 区分逐座取整的 840 和合计取整的 841。
    let mut data = e.game_data().clone();
    data.catalog
        .buildings
        .iter_mut()
        .find(|d| d.def_id == "water_tower_s")
        .unwrap()
        .water_delta = 601;
    state.budget_water = 70;
    assert_eq!(water::evaluate(&state, &data).water_supply, 840);
}

#[test]
fn zero_demand_facilities_never_raise_an_outage() {
    let mut e = fresh();
    apply(&mut e, common::coal_plant(0, 0));
    apply(&mut e, road(at(2, 1), at(2, 1)));
    apply(&mut e, tower(3, 1));
    apply(&mut e, tower(2, 0));
    let mut state = e.state().clone();
    // 用 1×1 占格预置尚未开放的公园，它和电站都直接邻路。
    state.tiles[2].def_id = Some("park_small".into());
    for pct in [0, 100] {
        state.budget_water = pct;
        let grid = water::evaluate(&state, e.game_data());
        assert_eq!(grid.water_demand, 0);
        assert!(!grid.water_outage);
        assert_eq!(grid.buildings.len(), 3);
        assert!(grid.buildings.values().all(|b| !b.is_unwatered_load()));
        assert_eq!(grid.tiles[67].watered, pct > 0);
        for i in [0, 1, 64, 65, 2] {
            let id = state.tiles[usize::from(i)].building_id.unwrap();
            assert_eq!(grid.component_for_tile(i), None, "非水网格 {i}");
            assert_eq!(grid.buildings[&id].component_id, None);
            assert!(!grid.tiles[usize::from(i)].watered);
        }
    }
}

#[test]
fn only_completed_loads_count_including_stalled_and_abandoned_buildings() {
    let mut e = fresh();
    apply(&mut e, tower(0, 0));
    apply(&mut e, road(at(1, 0), at(1, 0)));
    apply(&mut e, zone(Residential, at(2, 0)));
    apply(&mut e, road(at(3, 0), at(3, 0)));
    let empty = e.water_grid();
    assert_eq!(empty.components.len(), 2);
    assert_eq!(empty.component_for_tile(2), None);
    assert_eq!(empty.water_demand, 0);
    e.step_ticks(5 * TICKS_PER_DAY);
    assert_ne!(e.state().tiles[2].flags & TILE_FLAG_CONSTRUCTING, 0);
    assert_eq!(e.water_grid(), empty);
    e.step_ticks(10 * TICKS_PER_DAY);
    let completed = e.water_grid();
    assert_eq!(completed.components.len(), 2);
    assert_eq!(completed.components[&0].allocated, 2);
    assert_eq!(completed.components[&3].demand, 0);

    let mut state = e.state().clone();
    for flags in [TILE_FLAG_STALLED | TILE_FLAG_NO_POWER, TILE_FLAG_ABANDONED] {
        state.tiles[2].flags = flags;
        assert_eq!(water::evaluate(&state, e.game_data()), completed);
    }
    state.tiles[2].flags = TILE_FLAG_CONSTRUCTING;
    assert_eq!(water::evaluate(&state, e.game_data()), empty);
    state.tiles[2].flags = 0;
    state.tiles[2].level = 0;
    assert_eq!(water::evaluate(&state, e.game_data()), empty);
}

// 预置尚未开放的 AI 工厂，复用电站的 2×2 占格、建筑 ID 和落成序号。
fn as_factory(state: &mut SimState, anchor: usize) -> u64 {
    let id = state.tiles[anchor].building_id.unwrap();
    for tile in state.tiles.iter_mut().filter(|t| t.building_id == Some(id)) {
        tile.def_id = Some("ai_auto_factory".into());
        tile.flags = TILE_FLAG_STALLED | TILE_FLAG_NO_POWER;
    }
    id
}

#[test]
fn whole_footprint_binds_once_to_the_lowest_component_even_if_dry() {
    let mut e = fresh();
    apply(&mut e, common::coal_plant(2, 2));
    apply(&mut e, road(at(1, 2), at(1, 2)));
    apply(&mut e, tower(1, 3));
    // 锚点先接触有水分量 129，右上占格才接触编号更小的无水分量 67。
    apply(&mut e, road(at(3, 1), at(3, 1)));
    let mut state = e.state().clone();
    let id = as_factory(&mut state, index(2, 2));
    let grid = water::evaluate(&state, e.game_data());
    assert_eq!(grid.components.len(), 2);
    assert_eq!((grid.water_supply, grid.water_demand), (600, 30));
    assert_eq!(grid.components[&129].demand, 0);
    assert_eq!(grid.components[&67].demand, 30);
    assert_eq!(grid.buildings[&id].anchor_index, 130);
    assert!(grid.water_outage && grid.buildings[&id].is_unwatered_load());
    for i in [130, 131, 194, 195] {
        assert_eq!(grid.component_for_tile(i), Some((67, grid.components[&67])));
        assert!(!grid.tiles[usize::from(i)].watered);
    }
}

#[test]
fn priority_is_housing_then_commerce_then_industry_then_ai() {
    let mut e = fresh();
    apply(&mut e, common::coal_plant(0, 0));
    apply(&mut e, road(at(0, 2), at(6, 2)));
    apply(&mut e, tower(7, 2));
    for (x, kind) in [(2, Industrial), (3, Commercial), (4, Residential)] {
        apply(&mut e, zone(kind, at(x, 1)));
    }
    e.step_ticks(15 * TICKS_PER_DAY);
    let mut state = e.state().clone();
    as_factory(&mut state, 0);
    for (x, def_id) in [(2, "ind_lv3"), (3, "com_lv3"), (4, "res_lv3")] {
        let tile = &mut state.tiles[index(x, 1)];
        tile.def_id = Some(def_id.into());
        tile.level = 3;
    }
    // 依次需水 10、6、8、30。AI 工厂最早落成，且只有下侧占格接触道路。
    for (pct, served, allocated) in [(9, 4, 54), (8, 3, 24), (3, 2, 16), (2, 1, 10), (0, 0, 0)] {
        state.budget_water = pct;
        let grid = water::evaluate(&state, e.game_data());
        assert_eq!(grid.water_demand, 54);
        assert_eq!(grid.components[&128].allocated, allocated);
        assert_eq!(grid.water_outage, served < 4);
        for (priority, i) in [68, 67, 66, 0].into_iter().enumerate() {
            assert_eq!(
                grid.tiles[i].watered,
                priority < served,
                "拨款 {pct}%，优先级 {priority}"
            );
        }
        for i in [1, 64, 65] {
            assert_eq!(grid.tiles[i].watered, grid.tiles[0].watered);
        }
    }
}

#[test]
fn older_load_wins_then_smaller_load_fits_and_legacy_ties_use_id() {
    let mut e = fresh();
    apply(&mut e, tower(0, 0));
    apply(&mut e, road(at(0, 1), at(3, 1)));
    for (x, kind) in [(1, Residential), (2, Residential), (3, Commercial)] {
        apply(&mut e, zone(kind, at(x, 0)));
    }
    e.step_ticks(16 * TICKS_PER_DAY);
    let mut state = e.state().clone();
    state.budget_water = 1;
    // 供水 6。商业最早落成，住宅中 ID 大的先落成。
    for (x, seq) in [(1, 4), (2, 3), (3, 2)] {
        let tile = &mut state.tiles[x];
        state
            .building_order
            .by_id
            .insert(tile.building_id.unwrap(), seq);
        if x != 3 {
            tile.level = 2;
            tile.def_id = Some("res_lv2".into());
        }
    }
    let grid = water::evaluate(&state, e.game_data());
    assert_eq!(grid, water::evaluate(&state, e.game_data()));
    assert_eq!((grid.water_supply, grid.water_demand), (6, 11));
    assert_eq!(grid.components[&0].allocated, 6);
    assert_eq!(grid.components[&0].demand, 11);
    assert!(grid.water_outage);
    assert!(grid.tiles[2].watered && !grid.tiles[1].watered && grid.tiles[3].watered);

    let mut old = serde_json::to_value(&state).unwrap();
    old.as_object_mut()
        .unwrap()
        .remove("building_order")
        .unwrap();
    let legacy = save::decode_state_payload(&serde_json::to_vec(&old).unwrap()).unwrap();
    assert!(legacy.building_order.by_id.is_empty());
    let grid = water::evaluate(&legacy, e.game_data());
    assert!(grid.tiles[1].watered && !grid.tiles[2].watered && grid.tiles[3].watered);
}
