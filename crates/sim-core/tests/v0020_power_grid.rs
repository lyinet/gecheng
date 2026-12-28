//! P0-11 电网连通、负荷分配、断电停产与 S6 回放。

mod common;

use common::{coal_plant as plant, water_tower};
use sha2::{Digest, Sha256};
use sim_core::{
    clock::{TICKS_PER_DAY, TICKS_PER_MONTH},
    coord_to_index, map,
    power::{self, PowerComponent, PowerGrid, TilePower},
    save, SimEngine, SimState,
};
use sim_protocol::types::{
    BendDirection::HorizontalFirst,
    SimCommand, TileCoord,
    ZoneKind::{self, Industrial, Residential},
    TILE_FLAG_ABANDONED, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_POWER, TILE_FLAG_STALLED,
};

const SEED: [u8; 32] = [42; 32];

fn fresh() -> SimEngine {
    SimEngine::new_from_seed(SEED).unwrap()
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

fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: HorizontalFirst,
    }
}

fn line(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlacePowerLinePath {
        start,
        end,
        bend: HorizontalFirst,
    }
}

fn zone(zone: ZoneKind, start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceZoneRect { zone, start, end }
}

fn bulldoze(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect { start, end }
}

// 用同一份城市快照比较不同拨款下的分配结果。
fn with_budget(engine: &SimEngine, pct: u8) -> PowerGrid {
    let mut state = engine.state().clone();
    state.budget_power = pct;
    power::evaluate(&state, engine.game_data())
}

#[test]
fn components_use_minimum_index_without_diagonals_or_row_wrap() {
    let mut e = fresh();
    let empty = e.power_grid();
    assert!(empty.components.is_empty() && !empty.has_outage);
    assert_eq!(empty.tiles, vec![TilePower::default(); map::COUNT]);

    apply(&mut e, road(at(63, 0), at(63, 0)));
    apply(&mut e, line(at(0, 1), at(0, 1)));
    apply(&mut e, plant(1, 2));
    apply(&mut e, road(at(3, 3), at(4, 3)));
    apply(&mut e, line(at(4, 2), at(4, 1)));
    apply(&mut e, line(at(63, 63), at(63, 63)));

    let grid = e.power_grid();
    assert_eq!(
        grid.components.keys().copied().collect::<Vec<_>>(),
        [63, 64, 68, 4095]
    );
    assert_eq!((grid.total_supply, grid.total_demand), (1000, 0));
    assert_eq!(grid.buildings.len(), 1);
    // BFS 从 (2, 3) 进入电站，锚点仍是左上角 (1, 2)。
    let plant_id = e.state().tiles[index(2, 3)].building_id.unwrap();
    assert_eq!(grid.buildings[&plant_id].anchor_index, 129);
    assert!(!grid.has_outage);
    for (x, y) in [
        (4, 1),
        (4, 2),
        (4, 3),
        (3, 3),
        (2, 3),
        (1, 3),
        (2, 2),
        (1, 2),
    ] {
        assert_eq!(
            grid.tiles[index(x, y)],
            TilePower {
                component_id: Some(68),
                building_id: e.state().tiles[index(x, y)].building_id,
                powered: true
            }
        );
    }
    for i in [63, 64, 4095] {
        assert!(!grid.tiles[i].powered);
    }
}

#[test]
fn inspector_returns_component_for_conductors_only_and_checks_bounds() {
    let mut e = fresh();
    apply(&mut e, plant(0, 0));
    apply(&mut e, line(at(2, 1), at(2, 1)));
    apply(&mut e, road(at(3, 1), at(3, 1)));
    apply(&mut e, zone(Residential, at(4, 1), at(4, 1)));
    apply(&mut e, road(at(63, 63), at(63, 63)));
    e.step_ticks(15 * TICKS_PER_DAY);
    let grid = e.power_grid();
    let component = PowerComponent {
        supply: 1000,
        demand: 2,
        allocated: 2,
    };
    for index in [0, 65, 66, 67, 68] {
        assert_eq!(grid.component_for_tile(index), Some((0, component)));
    }
    assert_eq!(
        grid.component_for_tile(4095),
        Some((4095, PowerComponent::default()))
    );
    for index in [69, 4096, u16::MAX] {
        assert_eq!(grid.component_for_tile(index), None);
    }
}

#[test]
fn zero_budget_only_flags_unserved_loads_not_the_plant() {
    let mut e = fresh();
    apply(&mut e, plant(0, 0));
    assert!(!with_budget(&e, 0).has_outage);
    apply(&mut e, road(at(2, 1), at(4, 1)));
    for (x, kind) in [(2, Residential), (3, ZoneKind::Commercial), (4, Industrial)] {
        apply(&mut e, zone(kind, at(x, 0), at(x, 0)));
    }
    e.step_ticks(15 * TICKS_PER_DAY);
    let grid = with_budget(&e, 0);
    assert_eq!((grid.total_supply, grid.total_demand), (0, 9));
    assert!(grid.has_outage);
    let plant = grid.buildings[&e.state().tiles[0].building_id.unwrap()];
    assert_eq!((plant.supply, plant.demand), (0, 0));
    assert!(!plant.powered && !plant.is_unpowered_load());
    for tile in &e.state().tiles[2..=4] {
        assert!(grid.buildings[&tile.building_id.unwrap()].is_unpowered_load());
    }
}

#[test]
fn zone_connects_two_sides_only_when_completed_and_keeps_conducting_when_stalled() {
    let mut e = fresh();
    apply(&mut e, plant(0, 0));
    apply(&mut e, road(at(2, 1), at(3, 1)));
    apply(&mut e, zone(Residential, at(4, 1), at(4, 1)));
    apply(&mut e, line(at(5, 1), at(6, 1)));
    let gap = index(4, 1);
    let before = e.power_grid();
    assert_eq!(before.components.len(), 2);
    assert_eq!(before.tiles[gap], TilePower::default());
    assert_eq!(before.tiles[gap + 1].component_id, Some(69));
    assert!(!before.tiles[gap + 1].powered);

    e.step_ticks(5 * TICKS_PER_DAY);
    assert_ne!(e.state().tiles[gap].flags & TILE_FLAG_CONSTRUCTING, 0);
    assert_eq!(e.power_grid(), before);
    e.step_ticks(10 * TICKS_PER_DAY);
    let after = e.power_grid();
    assert_eq!(after.components.len(), 1);
    assert_eq!(
        after.components[&0],
        PowerComponent {
            supply: 1000,
            demand: 2,
            allocated: 2
        }
    );
    assert!(after.tiles[gap + 1].powered);

    for flags in [TILE_FLAG_STALLED | TILE_FLAG_NO_POWER, TILE_FLAG_ABANDONED] {
        let mut state = e.state().clone();
        state.tiles[gap].flags = flags;
        assert_eq!(power::evaluate(&state, e.game_data()), after);
    }
}

#[test]
fn multiple_sources_round_down_individually_and_never_share_across_components() {
    let mut e = fresh();
    apply(&mut e, plant(0, 0));
    apply(&mut e, line(at(2, 1), at(4, 1)));
    apply(&mut e, plant(5, 1));
    apply(&mut e, plant(20, 0));
    let grid = e.power_grid();
    assert_eq!(grid.buildings.len(), 3);
    assert_eq!(grid.total_supply, 3000);
    assert_eq!(grid.components[&0].supply, 2000);
    assert_eq!(grid.components[&20].supply, 1000);

    // 1001 × 60% 的两座电站逐座取整得 1200，合并后取整会误得 1201。
    let mut data = e.game_data().clone();
    data.catalog
        .buildings
        .iter_mut()
        .find(|d| d.def_id == "power_coal_s")
        .unwrap()
        .power_delta = 1001;
    let mut state = e.state().clone();
    state.budget_power = 60;
    let grid = power::evaluate(&state, &data);
    assert_eq!(grid.components[&0].supply, 1200);
    assert_eq!(grid.total_supply, 1800);
}

#[test]
fn saturated_totals_do_not_hide_an_unserved_load() {
    let mut e = fresh();
    for x in [0, 2, 10] {
        apply(&mut e, plant(x, 0));
    }
    apply(&mut e, road(at(4, 1), at(6, 1)));
    apply(&mut e, road(at(12, 1), at(12, 1)));
    for (x, kind) in [
        (4, Residential),
        (5, ZoneKind::Commercial),
        (6, Industrial),
        (12, Residential),
    ] {
        apply(&mut e, zone(kind, at(x, 0), at(x, 0)));
    }
    e.step_ticks(15 * TICKS_PER_DAY);
    let mut state = e.state().clone();
    state.budget_power = u8::MAX;
    let mut data = e.game_data().clone();
    for def in &mut data.catalog.buildings {
        match def.def_id.as_str() {
            "power_coal_s" => def.power_delta = i32::MAX,
            "res_lv1" => def.power_delta = i32::MIN,
            "com_lv1" => def.power_delta = -i32::MAX,
            _ => {}
        }
    }
    let grid = power::evaluate(&state, &data);
    // 住宅与商业正好用完 u32::MAX，工业仍未获电。另一分量也有供需。
    let max = u32::MAX;
    assert_eq!(
        grid.components[&0],
        PowerComponent {
            supply: max,
            demand: max,
            allocated: max
        }
    );
    assert_eq!(grid.components[&10].supply, max);
    assert_eq!((grid.total_supply, grid.total_demand), (max, max));
    assert!(grid.has_outage && !grid.tiles[6].powered);
}

#[test]
fn roadmap_overload_sheds_only_the_new_industry_then_all_industry_at_sixty_percent() {
    let mut e = fresh();
    apply(&mut e, plant(0, 11));
    apply(&mut e, road(at(0, 0), at(0, 0)));
    // 纵路接通四排区划，两塔覆盖 800 单位用水及后续新增工业。
    apply(&mut e, road(at(1, 1), at(1, 10)));
    apply(&mut e, water_tower(0, 1));
    apply(&mut e, water_tower(0, 10));
    for y in [1, 4, 7, 10] {
        apply(&mut e, road(at(2, y), at(51, y)));
        if y == 10 {
            // 开局资金先建水电和 300 格区划，第四排的区划费由前四个月的税收支付。
            e.step_ticks(4 * TICKS_PER_MONTH);
        }
        let kind = if y == 1 { Industrial } else { Residential };
        for row in [y - 1, y + 1] {
            apply(&mut e, zone(kind, at(2, row), at(51, row)));
        }
    }
    e.step_ticks(12 * TICKS_PER_MONTH - e.state().tick);
    let water = e.water_grid();
    assert_eq!((water.water_supply, water.water_demand), (1200, 800));
    assert!(!water.water_outage);
    let full = e.power_grid();
    assert_eq!(full.buildings.len(), 403); // 电站、两座水塔、400 栋用电建筑
    assert_eq!(e.state().population, 3000);
    assert_eq!(full.components.len(), 1);
    assert_eq!((full.total_supply, full.total_demand), (1000, 1000));
    assert!(!full.has_outage);
    assert!(full.buildings.values().all(|b| b.powered));

    // 最后落成的工业坐标最小，若错用 building_id 表示先后，会切错用户。
    apply(&mut e, zone(Industrial, at(1, 0), at(1, 0)));
    e.step_ticks(15 * TICKS_PER_DAY);
    let newest = e.state().tiles[1].building_id.unwrap();
    assert!(!e.water_grid().water_outage);
    let over = e.power_grid();
    assert_eq!((over.total_supply, over.total_demand), (1000, 1004));
    assert_eq!(over.components[&0].allocated, 1000);
    assert!(over.has_outage);
    assert!(!over.tiles[1].powered);
    for (&id, b) in &over.buildings {
        assert_eq!(b.powered, id != newest);
    }

    let reduced = with_budget(&e, 60);
    assert_eq!((reduced.total_supply, reduced.total_demand), (600, 1004));
    assert_eq!(reduced.components[&0].allocated, 600);
    assert!(reduced.has_outage);
    let mut counts = (0, 0);
    for tile in &e.state().tiles {
        let Some(kind) = tile.zone else { continue };
        match kind {
            Residential => counts.0 += 1,
            Industrial => counts.1 += 1,
            _ => unreachable!(),
        }
        let powered = kind == Residential;
        assert_eq!(reduced.tiles[usize::from(tile.index)].powered, powered);
        assert_eq!(
            reduced.buildings[&tile.building_id.unwrap()].powered,
            powered
        );
    }
    assert_eq!(counts, (300, 101));
}

#[test]
fn removing_the_only_road_or_line_stops_tax_despite_city_surplus() {
    for bridge in [road, line] {
        let mut e = fresh();
        apply(&mut e, plant(0, 0));
        apply(&mut e, bridge(at(2, 1), at(4, 1)));
        apply(&mut e, road(at(5, 1), at(5, 1)));
        apply(&mut e, water_tower(5, 2));
        apply(&mut e, zone(Residential, at(6, 1), at(6, 1)));
        e.step_ticks(15 * TICKS_PER_DAY + 1);
        assert!(!e.power_grid().has_outage);
        assert_eq!(e.state().population, 10);
        let tax_per_tick = 10 * 2_000 * 9 * 100;
        let tax_before = e.state().acc_tax_r;
        assert_eq!(tax_before, tax_per_tick);
        apply(&mut e, bulldoze(at(3, 1), at(3, 1)));
        assert_eq!(e.state().tiles[index(6, 1)].flags & TILE_FLAG_NO_POWER, 0);
        e.step_ticks(1);

        let state = e.state().clone();
        let seq = e.state_seq();
        let grid = e.power_grid();
        assert_eq!(grid.components.len(), 2);
        assert_eq!(grid.components[&0].supply, 1000);
        assert_eq!(
            grid.components[&68],
            PowerComponent {
                supply: 0,
                demand: 2,
                allocated: 0
            }
        );
        assert_eq!(grid.tiles[index(3, 1)], TilePower::default());
        assert!(!grid.tiles[index(6, 1)].powered);
        assert!(grid.has_outage && grid.total_supply >= grid.total_demand);
        assert_eq!(e.state(), &state);
        assert_eq!(e.state_seq(), seq);
        assert_ne!(state.tiles[index(6, 1)].flags & TILE_FLAG_NO_POWER, 0);
        assert_eq!(state.population, 10);
        assert!(!e.water_grid().water_outage);
        assert_eq!(state.acc_tax_r, tax_before, "断电保留常住人口，暂停住宅税");
        apply(&mut e, bridge(at(3, 1), at(3, 1)));
        assert!(!e.power_grid().has_outage);
        assert_ne!(e.state().tiles[index(6, 1)].flags & TILE_FLAG_NO_POWER, 0);
        e.step_ticks(1);
        assert_eq!(e.state().tiles[index(6, 1)].flags & TILE_FLAG_NO_POWER, 0);
        assert_eq!(e.state().population, 10);
        assert_eq!(e.state().acc_tax_r, tax_before + tax_per_tick);
    }
}

#[test]
fn restoring_between_disconnection_and_next_tick_preserves_dirty_state() {
    let mut engine = fresh();
    apply(&mut engine, plant(0, 0));
    apply(&mut engine, road(at(2, 1), at(5, 1)));
    apply(&mut engine, water_tower(5, 2));
    apply(&mut engine, zone(Residential, at(6, 1), at(6, 1)));
    engine.step_ticks(15 * TICKS_PER_DAY + 2);
    apply(&mut engine, bulldoze(at(3, 1), at(3, 1)));
    assert!(engine.state().power_topology_dirty);
    assert!(!engine.state().power_capacity_dirty);
    let payload = save::encode_state_payload(engine.state()).unwrap();
    let mut restored =
        SimEngine::from_state(save::decode_state_payload(&payload).unwrap()).unwrap();
    assert_eq!(restored.compute_state_hash(), engine.compute_state_hash());
    assert_eq!(restored.step_ticks(1), engine.step_ticks(1));
    assert_ne!(
        restored.state().tiles[index(6, 1)].flags & TILE_FLAG_NO_POWER,
        0
    );
    assert_eq!(restored.compute_state_hash(), engine.compute_state_hash());
}

#[test]
fn whole_buildings_are_skipped_and_smaller_loads_still_receive_power() {
    let mut e = fresh();
    apply(&mut e, plant(0, 0));
    apply(&mut e, road(at(2, 1), at(6, 1)));
    apply(&mut e, zone(Industrial, at(2, 0), at(3, 0)));
    apply(&mut e, zone(ZoneKind::Commercial, at(4, 0), at(4, 0)));
    apply(&mut e, zone(Residential, at(5, 0), at(6, 0)));
    e.step_ticks(16 * TICKS_PER_DAY);
    let mut state = e.state().clone();
    state.budget_power = 1;
    // 预置升级后的等级。先供住宅 2，余 8 跳过住宅 10，再供商业 3、工业 4。
    state.tiles[6].def_id = Some("res_lv3".into());
    state.tiles[6].level = 3;
    let grid = power::evaluate(&state, e.game_data());
    assert_eq!(
        grid.components[&0],
        PowerComponent {
            supply: 10,
            demand: 23,
            allocated: 9
        }
    );
    assert!(grid.tiles[5].powered && !grid.tiles[6].powered);
    assert!(grid.tiles[4].powered);
    assert_ne!(grid.tiles[2].powered, grid.tiles[3].powered);
    assert!(grid.has_outage);

    // 商业落成早于住宅，余量只够其中一栋时仍优先住宅。
    state.tiles[5].def_id = Some("res_lv3".into());
    state.tiles[5].level = 3;
    let grid = power::evaluate(&state, e.game_data());
    assert!(grid.tiles[5].powered);
    assert!(!grid.tiles[4].powered && !grid.tiles[6].powered);
}

#[test]
fn one_component_sheds_ai_then_industry_then_commerce_then_housing() {
    let mut e = fresh();
    apply(&mut e, plant(0, 0));
    apply(&mut e, plant(2, 0));
    apply(&mut e, road(at(4, 1), at(6, 1)));
    for (x, kind) in [(4, Industrial), (5, ZoneKind::Commercial), (6, Residential)] {
        apply(&mut e, zone(kind, at(x, 0), at(x, 0)));
    }
    e.step_ticks(15 * TICKS_PER_DAY);
    let mut state = e.state().clone();
    // 按优先级的反序落成。用同占地的 AI 工厂和升级等级构造四档需求。
    let factory = state.tiles[2].building_id.unwrap();
    for tile in state
        .tiles
        .iter_mut()
        .filter(|t| t.building_id == Some(factory))
    {
        tile.def_id = Some("ai_auto_factory".into());
    }
    for (x, id, level) in [(4, "ind_lv2", 2), (5, "com_lv2", 2), (6, "res_lv3", 3)] {
        state.tiles[x].def_id = Some(id.into());
        state.tiles[x].level = level;
    }
    // 依次需要住宅 10、商业 6、工业 8、AI 250。
    for (pct, served, allocated) in [(28, 4, 274), (27, 3, 24), (2, 2, 16), (1, 1, 10), (0, 0, 0)] {
        state.budget_power = pct;
        let grid = power::evaluate(&state, e.game_data());
        assert_eq!(grid.components.len(), 1);
        assert_eq!(grid.total_demand, 274);
        assert_eq!(grid.components[&0].allocated, allocated);
        assert_eq!(grid.has_outage, served < 4);
        for (priority, x) in [6, 5, 4, 2].into_iter().enumerate() {
            let id = state.tiles[x].building_id.unwrap();
            assert_eq!(
                grid.buildings[&id].is_unpowered_load(),
                priority >= served,
                "拨款 {pct}%，优先级 {priority}"
            );
        }
    }
}

#[test]
fn ai_loads_are_fixed_lower_priority_and_counted_once_per_footprint() {
    let mut e = fresh();
    for x in [0, 2, 4] {
        apply(&mut e, plant(x, 0));
    }
    apply(&mut e, road(at(6, 1), at(6, 1)));
    apply(&mut e, zone(Industrial, at(6, 0), at(6, 0)));
    e.step_ticks(15 * TICKS_PER_DAY);
    let mut state = e.state().clone();
    // 借用两座已落成的 2×2 设施占格与序号，工业比两座 AI 都晚落成。
    for (x, def_id) in [(2, "ai_compute_center"), (4, "ai_auto_factory")] {
        let id = state.tiles[x].building_id;
        for tile in state.tiles.iter_mut().filter(|t| t.building_id == id) {
            tile.def_id = Some(def_id.into());
            tile.flags = TILE_FLAG_NO_POWER | TILE_FLAG_STALLED;
        }
    }
    for (pct, allocated, center, factory) in [
        (0, 0, false, false),
        (45, 254, false, true),
        (70, 454, true, false),
        (100, 704, true, true),
    ] {
        state.budget_power = pct;
        let grid = power::evaluate(&state, e.game_data());
        assert_eq!(grid.buildings.len(), 4);
        assert_eq!(grid.total_demand, 704);
        assert_eq!(grid.components[&0].allocated, allocated);
        assert_eq!(grid.has_outage, allocated != 704);
        assert_eq!(grid.tiles[6].powered, pct > 0);
        for y in 0..2 {
            for x in 2..6 {
                assert_eq!(
                    grid.tiles[index(x, y)].powered,
                    if x < 4 { center } else { factory }
                );
            }
        }
    }
}

fn six_homes() -> SimEngine {
    let mut e = fresh();
    apply(&mut e, plant(0, 0));
    apply(&mut e, road(at(2, 1), at(7, 1)));
    apply(&mut e, water_tower(2, 2));
    apply(&mut e, zone(Residential, at(2, 0), at(7, 0)));
    e.step_ticks(14 * TICKS_PER_DAY);
    e
}

#[test]
fn surplus_cannot_cross_between_two_live_grids_until_connected() {
    let mut e = six_homes();
    apply(&mut e, plant(10, 0));
    apply(&mut e, road(at(12, 1), at(12, 1)));
    apply(&mut e, water_tower(12, 2));
    apply(&mut e, zone(Residential, at(12, 0), at(12, 0)));
    e.step_ticks(15 * TICKS_PER_DAY);
    let split = with_budget(&e, 1);
    assert_eq!((split.total_supply, split.total_demand), (20, 14));
    assert_eq!(split.components[&0].allocated, 10);
    assert_eq!(split.components[&10].allocated, 2);
    assert!(split.has_outage && split.tiles[12].powered);

    apply(&mut e, line(at(8, 1), at(9, 1)));
    let joined = with_budget(&e, 1);
    assert_eq!(joined.components.len(), 1);
    assert_eq!(joined.components[&0].allocated, 14);
    assert!(!joined.has_outage);
}

#[test]
fn a_shared_terminal_binds_once_to_the_lowest_component_even_when_it_has_no_supply() {
    let mut e = fresh();
    apply(&mut e, plant(10, 0));
    for x in [0, 9] {
        apply(&mut e, road(at(x, 1), at(x, 1)));
        apply(&mut e, zone(Residential, at(x, 0), at(x, 0)));
    }
    e.step_ticks(15 * TICKS_PER_DAY);
    // 模拟同一用户在两个独立分量各有一个接点，带电一侧不能再领一次配额。
    let mut state = e.state().clone();
    let id = state.tiles[0].building_id.unwrap();
    state.tiles[9].building_id = Some(id);
    state.tiles[9].is_anchor = false;
    let grid = power::evaluate(&state, e.game_data());
    assert_eq!(grid.buildings[&id].component_id, 0);
    assert_eq!(grid.total_demand, 2);
    assert_eq!(grid.components[&9].demand, 0);
    assert!(grid.has_outage);
    assert!(!grid.tiles[0].powered && !grid.tiles[9].powered);
}

#[test]
fn same_day_completions_are_row_major_and_rebuilding_a_low_id_sheds_it_first() {
    let mut e = six_homes();
    assert_eq!(e.state().building_order.last_seq, 2);
    let legacy_seq = e.state().built_seq;
    for first_seq in [3, 5, 7] {
        let completed = e.step_ticks(TICKS_PER_DAY);
        assert_eq!(completed.len(), 2);
        assert!(completed[0].index < completed[1].index);
        for (offset, tile) in completed.iter().enumerate() {
            let id = tile.building_id.unwrap();
            assert_eq!(
                e.state().building_order.by_id[&id],
                first_seq + offset as u64
            );
        }
    }
    assert_eq!(e.state().built_seq, legacy_seq);
    let before = with_budget(&e, 1);
    let rebuilt_id = e.state().tiles[2].building_id.unwrap();
    assert!(before.buildings[&rebuilt_id].powered);
    for (&id, b) in &before.buildings {
        assert_eq!(b.powered, e.state().building_order.by_id[&id] != 8);
    }

    apply(&mut e, bulldoze(at(2, 0), at(2, 0)));
    assert!(!e.state().building_order.by_id.contains_key(&rebuilt_id));
    apply(&mut e, zone(Residential, at(2, 0), at(2, 0)));
    e.step_ticks(15 * TICKS_PER_DAY);
    assert_eq!(e.state().tiles[2].building_id, Some(rebuilt_id));
    assert_eq!(e.state().building_order.by_id[&rebuilt_id], 9);
    let after = with_budget(&e, 1);
    for (&id, b) in &after.buildings {
        assert_eq!(b.powered, id != rebuilt_id);
    }
}

#[test]
fn rebuilding_all_homes_preserves_sequence_and_shedding_after_json_roundtrip() {
    let mut e = six_homes();
    e.step_ticks(3 * TICKS_PER_DAY);
    let old_last = e.state().building_order.last_seq;
    apply(&mut e, bulldoze(at(2, 0), at(7, 0)));
    assert_eq!(e.state().building_order.last_seq, old_last);
    assert_eq!(e.state().building_order.by_id.len(), 2); // 仅保留电站与水塔

    // 先重建五栋，再补回 ID 最小的一栋。全部住宅都复用原坐标 ID。
    apply(&mut e, zone(Residential, at(3, 0), at(7, 0)));
    e.step_ticks(17 * TICKS_PER_DAY);
    assert_eq!(e.state().building_order.last_seq, old_last + 5);
    apply(&mut e, zone(Residential, at(2, 0), at(2, 0)));
    e.step_ticks(15 * TICKS_PER_DAY);
    let order = &e.state().building_order;
    let newest = e.state().tiles[2].building_id.unwrap();
    assert_eq!(order.last_seq, old_last + 6);
    assert_eq!(order.by_id[&newest], order.last_seq);
    let mut sequences: Vec<_> = e.state().tiles[2..=7]
        .iter()
        .map(|tile| order.by_id[&tile.building_id.unwrap()])
        .collect();
    sequences.sort_unstable();
    assert_eq!(
        sequences,
        (old_last + 1..=order.last_seq).collect::<Vec<_>>()
    );

    let mut state = e.state().clone();
    state.budget_power = 1;
    let city = SimEngine::from_state(state).unwrap();
    let grid = city.power_grid();
    for (&id, building) in &grid.buildings {
        assert_eq!(building.is_unpowered_load(), id == newest);
    }
    let json = save::encode_state_payload(city.state()).unwrap();
    let loaded = SimEngine::from_state(save::decode_state_payload(&json).unwrap()).unwrap();
    assert_eq!(&loaded.state().building_order, order);
    assert_eq!(loaded.power_grid(), grid);
}

#[test]
fn save_after_demolition_keeps_the_counter_and_replay_matches_after_rebuilding() {
    let mut e = six_homes();
    e.step_ticks(3 * TICKS_PER_DAY);
    // 拆除水塔，命中电站非锚点及全部住宅，保留路。即使没有在册建筑也要保留计数器。
    apply(&mut e, bulldoze(at(2, 2), at(2, 2)));
    apply(&mut e, bulldoze(at(1, 0), at(7, 0)));
    assert!(e.state().building_order.by_id.is_empty());
    assert_eq!(e.state().building_order.last_seq, 8);
    let payload = save::encode_state_payload(e.state()).unwrap();
    let decoded: SimState = save::decode_state_payload(&payload).unwrap();
    let mut loaded = SimEngine::from_state(decoded).unwrap();
    for city in [&mut e, &mut loaded] {
        apply(city, plant(0, 0));
        apply(city, water_tower(2, 2));
        apply(city, zone(Residential, at(2, 0), at(7, 0)));
        city.step_ticks(17 * TICKS_PER_DAY);
    }

    let mut replay =
        SimEngine::replay_from_seed(SEED, &e.state().city_id, e.export_replay()).unwrap();
    replay.step_ticks(e.state().tick - replay.state().tick);
    let payload = save::encode_state_payload(e.state()).unwrap();
    let restored = SimEngine::from_state(save::decode_state_payload(&payload).unwrap()).unwrap();
    assert_eq!(e.state().building_order.last_seq, 16);
    for city in [&loaded, &restored, &replay] {
        assert_eq!(city.state(), e.state());
        assert_eq!(city.compute_state_hash(), e.compute_state_hash());
        assert_eq!(with_budget(city, 1), with_budget(&e, 1));
    }
}

#[test]
fn legacy_payload_without_building_order_changes_hash_and_breaks_ties_by_id() {
    let mut e = six_homes();
    e.step_ticks(3 * TICKS_PER_DAY);
    let mut old = serde_json::to_value(e.state()).unwrap();
    old.as_object_mut()
        .unwrap()
        .remove("building_order")
        .unwrap();
    let state = save::decode_state_payload(&serde_json::to_vec(&old).unwrap()).unwrap();
    let mut loaded = SimEngine::from_state(state).unwrap();
    assert_ne!(loaded.compute_state_hash(), e.compute_state_hash());
    let grid = with_budget(&loaded, 1);
    assert!(grid.tiles[2..7].iter().all(|t| t.powered));
    assert!(!grid.tiles[7].powered);
    apply(&mut loaded, bulldoze(at(2, 0), at(2, 0)));
    apply(&mut loaded, zone(Residential, at(2, 0), at(2, 0)));
    loaded.step_ticks(15 * TICKS_PER_DAY);
    let after = with_budget(&loaded, 1);
    assert!(!after.tiles[2].powered);
    assert!(after.tiles[3..8].iter().all(|t| t.powered));
}

#[test]
fn powered_opening_standard_matches_all_s6_checkpoints() {
    let golden: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/golden/s6.json")).unwrap();
    let source = include_bytes!("../../../tools/sim-cli/scripts/opening_standard.json");
    let script: serde_json::Value = serde_json::from_slice(source).unwrap();
    assert_eq!(golden["script"], "opening_standard");
    assert_eq!(
        golden["scriptSha256"],
        format!("{:x}", Sha256::digest(source))
    );
    let mut seed = [0; 32];
    seed[..8].copy_from_slice(&golden["seed"].as_u64().unwrap().to_le_bytes());
    let mut e = SimEngine::new_from_seed(seed).unwrap();
    assert!(e
        .game_data()
        .rules_profile
        .iter()
        .any(|r| r.id == "E2" && !r.enabled));
    assert!(!e.game_data().e3_enabled());
    assert!(e
        .game_data()
        .rules_profile
        .iter()
        .any(|r| r.id == "E4" && !r.enabled));
    assert_eq!(golden["gameDataHash"], e.game_data().game_data_hash);
    assert_eq!(golden["engineRulesVersion"], save::ENGINE_RULES_VERSION);
    for entry in script["commands"].as_array().unwrap() {
        e.step_ticks(entry["tick"].as_u64().unwrap() - e.state().tick);
        apply(
            &mut e,
            serde_json::from_value(entry["command"].clone()).unwrap(),
        );
    }
    for month in [12, 60, 120] {
        e.step_ticks(month * TICKS_PER_MONTH - e.state().tick);
        let grid = e.power_grid();
        assert_eq!((grid.total_supply, grid.total_demand), (1_000, 300));
        assert!(!grid.has_outage, "第 {month} 月应全城供电");
        let water = e.water_grid();
        assert_eq!((water.water_supply, water.water_demand), (600, 220));
        assert!(!water.water_outage, "第 {month} 月应全城供水");
        assert_eq!(
            e.compute_state_hash(),
            golden["hash_by_month"][month.to_string()],
            "第 {month} 月"
        );
    }
}
