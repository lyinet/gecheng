//! 0.0.5.0 切片 2：地价场、K1 采样与存档恢复。
mod common;

use common::{coal_plant, water_tower};
use sim_core::{clock::TICKS_PER_DAY, coord_to_index, map, save, SimEngine};
use sim_protocol::types::{BendDirection, SimCommand, TerrainKind, TileCoord, ZoneKind};

const SEED: [u8; 32] = [5; 32];
const CITY: &str = "land-value";

fn fresh() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).unwrap()
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn park(anchor: TileCoord) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "park_small".into(),
        anchor,
        rotation: 0,
    }
}

fn apply(city: &mut SimEngine, command: SimCommand) {
    let (result, _) = city.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
}

fn value(city: &SimEngine, x: i32, y: i32) -> u8 {
    city.land_value_at(coord_to_index(at(x, y)).unwrap())
        .unwrap()
}

fn roundtrip(city: &SimEngine) -> SimEngine {
    let bytes = save::encode_state_payload(city.state()).unwrap();
    let loaded = SimEngine::from_state(save::decode_state_payload(&bytes).unwrap()).unwrap();
    assert!(save::encode_state_payload(loaded.state()).unwrap() == bytes);
    assert_eq!(loaded.compute_state_hash(), city.compute_state_hash());
    for index in 0..map::COUNT as u16 {
        assert_eq!(
            loaded.land_value_at(index),
            city.land_value_at(index),
            "格 {index}"
        );
    }
    loaded
}

#[test]
fn water_uses_max_manhattan_bonus_even_before_the_first_k1() {
    let mut state = fresh().state().clone();
    state.tiles[0].terrain = TerrainKind::Water;
    state.tiles[2].terrain = TerrainKind::Water;
    state.tiles[63].terrain = TerrainKind::Mountain;
    let mut city = SimEngine::from_state(state).unwrap();
    for ticks in [0, TICKS_PER_DAY] {
        city.step_ticks(ticks);
        assert_eq!(value(&city, 0, 0), 60); // d = 0
        assert_eq!(value(&city, 1, 0), 56); // 两个 d = 1 只取一次
        assert_eq!(value(&city, 2, 1), 56); // 较近的水格排在后面
        assert_eq!(value(&city, 3, 3), 44); // d = 4
        assert_eq!(value(&city, 3, 4), 40); // d = 5
        assert_eq!(value(&city, 63, 0), 40); // 山地不提供加成，水体不跨行绕回
    }
    roundtrip(&city);
}

#[test]
fn a_water_tile_with_two_adjacent_parks_reaches_the_real_maximum() {
    let mut state = fresh().state().clone();
    state.tiles[0].terrain = TerrainKind::Water;
    let mut city = SimEngine::from_state(state).unwrap();
    apply(&mut city, park(at(1, 0)));
    apply(&mut city, park(at(0, 1)));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(city.pollution_at(0), Some(0));
    assert_eq!(city.land_value_at(0), Some(90)); // 40 + 20 + min(30, 16 + 16)
}

#[test]
fn parks_sum_to_thirty_independently_of_the_pollution_cap() {
    let mut state = fresh().state().clone();
    state.tiles[usize::from(coord_to_index(at(4, 3)).unwrap())].terrain = TerrainKind::Water;
    let mut city = SimEngine::from_state(state).unwrap();
    apply(&mut city, coal_plant(2, 3));
    apply(&mut city, park(at(5, 4)));
    apply(&mut city, park(at(4, 5)));
    let index = coord_to_index(at(4, 4)).unwrap();
    assert_eq!(city.pollution_at(index), Some(0));
    assert_eq!(city.land_value_at(index), Some(56));
    city = roundtrip(&city);
    city.step_ticks(TICKS_PER_DAY);
    // 两座公园贡献 16 + 16。P = 63 - 20 / 4 = 58，V = 40 + 16 + 30 - 34 = 52。
    assert_eq!(city.pollution_at(index), Some(58));
    assert_eq!(city.land_value_at(index), Some(52));
    roundtrip(&city);
}

#[test]
fn empty_source_snapshot_preserves_land_value_without_changing_the_hash() {
    let mut city = fresh();
    city.step_ticks(TICKS_PER_DAY);
    apply(&mut city, park(at(0, 0)));
    // 上次 K1 没有任何源，日内新建的公园也不能提前加分。
    assert!(matches!(
        city.state().pollution_sources.as_deref(),
        Some([])
    ));
    city = roundtrip(&city);
    assert_eq!(value(&city, 0, 0), 40);

    let mut state = city.state().clone();
    state.pollution_sources = None;
    let rebuilt = SimEngine::from_state(state).unwrap();
    assert_eq!(value(&rebuilt, 0, 0), 60);
    assert_eq!(city.compute_state_hash(), rebuilt.compute_state_hash());

    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(value(&city, 0, 0), 60);
    assert_eq!(value(&city, 2, 2), 44);
    assert_eq!(value(&city, 2, 3), 40);
}

#[test]
fn building_averages_four_clamped_tile_values_and_floors() {
    let mut city = fresh();
    apply(&mut city, coal_plant(2, 2));
    apply(&mut city, park(at(0, 2)));
    let index = coord_to_index(at(2, 2)).unwrap();
    let id = city.state().tiles[usize::from(index)].building_id.unwrap();
    assert_eq!(city.building_land_value(id), Some(40));
    assert_eq!(city.land_value_at(map::COUNT as u16), None);
    city.step_ticks(TICKS_PER_DAY);
    // 公园距离 2、3、3、4。逐格算完再求均值，floor(31 / 4) = 7。
    assert_eq!(value(&city, 2, 2), 12);
    assert_eq!(value(&city, 3, 2), 8);
    assert_eq!(value(&city, 2, 3), 8);
    assert_eq!(value(&city, 3, 3), 3);
    assert_eq!(city.building_land_value(id), Some(7));
    apply(
        &mut city,
        SimCommand::BulldozeRect {
            start: at(2, 2),
            end: at(2, 2),
        },
    );
    assert_eq!(city.building_land_value(id), None);
    assert_eq!(city.land_value_at(index), Some(12));
    city.step_ticks(TICKS_PER_DAY);
    assert_eq!(city.land_value_at(index), Some(52));
}

#[test]
fn building_clamps_each_tile_before_averaging() {
    let mut city = fresh();
    apply(&mut city, coal_plant(3, 2));
    apply(&mut city, park(at(0, 2)));
    apply(&mut city, park(at(1, 1)));
    city.step_ticks(TICKS_PER_DAY);
    let anchor = coord_to_index(at(3, 2)).unwrap();
    let id = city.state().tiles[usize::from(anchor)].building_id.unwrap();
    // 右下角原始值为 -2。逐格夹取后为 33 / 4 = 8，先平均则误得 31 / 4 = 7。
    assert_eq!(value(&city, 3, 2), 17);
    assert_eq!(value(&city, 4, 2), 8);
    assert_eq!(value(&city, 3, 3), 8);
    assert_eq!(value(&city, 4, 3), 0);
    assert_eq!(city.building_land_value(id), Some(8));
}

#[test]
fn home_beside_coal_gains_eighteen_at_k1_and_loses_it_after_demolition() {
    let mut city = fresh();
    apply(&mut city, coal_plant(0, 0));
    apply(
        &mut city,
        SimCommand::PlaceRoadPath {
            start: at(2, 1),
            end: at(4, 1),
            bend: BendDirection::HorizontalFirst,
        },
    );
    apply(&mut city, water_tower(4, 0));
    apply(
        &mut city,
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: at(2, 0),
            end: at(2, 0),
        },
    );
    city.step_ticks(16 * TICKS_PER_DAY);
    let home = city.state().tiles[2].building_id.unwrap();
    assert_eq!(city.state().tiles[2].def_id.as_deref(), Some("res_lv1"));
    let check = |city: &SimEngine, p, v| {
        assert_eq!(city.pollution_at(2), Some(p));
        assert_eq!(city.land_value_at(2), Some(v));
        assert_eq!(city.building_land_value(home), Some(v));
    };
    // P = 63 时 V = 40 - 37 = 3。建公园后 P = 63 - 4 = 59，V = 40 + 16 - 35 = 21。
    check(&city, 63, 3);
    let site = at(3, 0);
    let remove = SimCommand::BulldozeRect {
        start: site,
        end: site,
    };
    for (command, before, after) in [(park(site), (63, 3), (59, 21)), (remove, (59, 21), (63, 3))] {
        apply(&mut city, command);
        assert!(city.state().pollution_sources.is_some());
        check(&city, before.0, before.1);
        city = roundtrip(&city);
        city.step_ticks(TICKS_PER_DAY - 1);
        check(&city, before.0, before.1);
        city.step_ticks(1);
        check(&city, after.0, after.1);
        assert!(city.state().pollution_sources.is_none());
    }

    // 日志止于第 17 次日结后拆园的指令，后续无指令的第 18 天需另行推进。
    let last = city.export_replay().last().unwrap();
    assert_eq!(last.tick, 17 * TICKS_PER_DAY);
    assert_eq!(
        last.command,
        SimCommand::BulldozeRect {
            start: site,
            end: site
        }
    );
    for _ in 0..2 {
        let mut replay = SimEngine::replay_from_seed(SEED, CITY, city.export_replay()).unwrap();
        assert_eq!(replay.state().tick, last.tick);
        assert_eq!(city.state().tick - replay.state().tick, TICKS_PER_DAY);
        assert!(replay.state().tiles[3].building_id.is_none());
        check(&replay, 59, 21);
        replay.step_ticks(city.state().tick - replay.state().tick);
        check(&replay, 63, 3);
        assert_eq!(replay.compute_state_hash(), city.compute_state_hash());
    }
}
