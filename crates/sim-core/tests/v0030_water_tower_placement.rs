//! P0-13 切片 1：水塔的放置、拆除与回放。
mod common;

use sim_core::{
    clock::{TICKS_PER_DAY, TICKS_PER_MONTH},
    coord_to_index, map, save, SimEngine, INITIAL_TREASURY_CENTS,
};
use sim_protocol::types::{
    BendDirection::HorizontalFirst, CommandErrorCode, CommandResult, RejectedTile, ReplayEntry,
    SimCommand, TerrainKind, TileCoord, TileOccupancy, TileRejectReason, ZoneKind, ROAD_MASK_E,
    ROAD_MASK_W, TILE_FLAG_NO_POWER,
};

const SEED: [u8; 32] = [42; 32];
const CITY: &str = "water-tower-placement";

fn fresh() -> SimEngine {
    SimEngine::new_with_seed(SEED, CITY).unwrap()
}

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn tower(anchor: TileCoord, rotation: u8) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "water_tower_s".into(),
        anchor,
        rotation,
    }
}

fn bulldoze(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::BulldozeRect { start, end }
}

// 拒绝或全跳过时仍记录指令流水，其他状态（包括下一个实体 ID）必须完全不变。
fn unchanged(engine: &mut SimEngine, command: SimCommand) -> CommandResult {
    let mut expected = engine.state().clone();
    expected.command_seq += 1;
    expected.replay_log.push(ReplayEntry {
        tick: expected.tick,
        command_seq: expected.command_seq,
        command: command.clone(),
    });
    let seq = engine.state_seq();
    let (result, dirty) = engine.apply_command(command);
    assert_eq!(engine.state(), &expected);
    assert_eq!(engine.state_seq(), seq);
    assert_eq!(result.state_seq, seq);
    assert_eq!(result.total_cost_cents, 0);
    assert_eq!(result.ok, result.error.is_none());
    assert!(result.accepted_tiles.is_empty() && dirty.is_empty());
    result
}

#[test]
fn towers_use_one_tile_and_share_the_plant_id_sequence_for_all_rotations() {
    let mut engine = fresh();
    assert!(!engine.state().power_topology_dirty);
    for (rotation, anchor) in [
        (0, at(63, 0)),
        (1, at(0, 63)),
        (2, at(63, 63)),
        (3, at(62, 63)),
    ] {
        let idx = coord_to_index(anchor).unwrap();
        let (result, dirty) = engine.apply_command(tower(anchor, rotation));
        assert!(result.ok && result.rejected_tiles.is_empty());
        assert_eq!(result.accepted_tiles, [idx]);
        assert_eq!(result.total_cost_cents, 200_000);
        let state = engine.state();
        let n = u64::from(rotation) + 1;
        let id = 4096 + n;
        assert_eq!(
            state.treasury_cents,
            INITIAL_TREASURY_CENTS - 200_000 * n as i64
        );
        assert_eq!(state.next_entity_id, id + 1);
        assert_eq!(state.built_seq, n);
        assert_eq!(state.building_order.by_id[&id], n);
        assert!(state.power_topology_dirty);
        let tile = &state.tiles[idx as usize];
        assert_eq!(dirty, std::slice::from_ref(tile));
        assert_eq!(tile.occupancy, TileOccupancy::Building);
        assert_eq!(tile.def_id.as_deref(), Some("water_tower_s"));
        assert_eq!(tile.level, 1);
        assert_eq!(tile.building_id, Some(id));
        assert!(tile.is_anchor);
        assert_eq!(tile.rotation, rotation);
    }
    assert!(engine.apply_command(common::coal_plant(0, 0)).0.ok);
    assert_eq!(engine.state().tiles[0].building_id, Some(4101));
    assert_eq!(engine.state().building_order.by_id.len(), 5);
}

#[test]
fn non_plain_and_out_of_bounds_sites_report_the_exact_tile() {
    let mut state = fresh().state().clone();
    state.tiles[1].terrain = TerrainKind::Water;
    state.tiles[2].terrain = TerrainKind::Mountain;
    let mut engine = SimEngine::from_state(state).unwrap();
    for (coord, index, reason) in [
        (at(1, 0), Some(1), TileRejectReason::InvalidTerrain),
        (at(2, 0), Some(2), TileRejectReason::InvalidTerrain),
        (at(-1, 0), None, TileRejectReason::OutOfBounds),
        (at(0, -1), None, TileRejectReason::OutOfBounds),
        (at(64, 0), None, TileRejectReason::OutOfBounds),
        (at(0, 64), None, TileRejectReason::OutOfBounds),
        (
            at(i32::MAX, i32::MAX - 1),
            None,
            TileRejectReason::OutOfBounds,
        ),
        (at(i32::MIN, i32::MAX), None, TileRejectReason::OutOfBounds),
    ] {
        let result = unchanged(&mut engine, tower(coord, 1));
        assert!(matches!(
            result.error,
            Some(CommandErrorCode::InvalidArgument { .. })
        ));
        assert_eq!(
            result.rejected_tiles,
            [RejectedTile {
                index,
                coord,
                reason,
            }]
        );
    }
}

#[test]
fn invalid_rotations_unknown_and_locked_definitions_preserve_error_codes() {
    let mut engine = fresh();
    for command in [
        tower(at(0, 0), 4),
        tower(at(0, 0), u8::MAX),
        SimCommand::PlaceBuilding {
            def_id: "unknown".into(),
            anchor: at(0, 0),
            rotation: 0,
        },
    ] {
        assert!(matches!(
            unchanged(&mut engine, command).error,
            Some(CommandErrorCode::InvalidArgument { .. })
        ));
    }
    let factory = SimCommand::PlaceBuilding {
        def_id: "ai_auto_factory".into(),
        anchor: at(0, 0),
        rotation: 0,
    };
    let locked = unchanged(&mut engine, factory);
    assert!(matches!(
        locked.error,
        Some(CommandErrorCode::InvalidArgument { .. })
    ));
    assert_eq!(locked.rejected_tiles[0].reason, TileRejectReason::Locked);
}

#[test]
fn insufficient_funds_and_bankruptcy_leave_the_city_unchanged() {
    for balance in [199_999, 0, -1] {
        let mut state = fresh().state().clone();
        state.treasury_cents = balance;
        let mut engine = SimEngine::from_state(state).unwrap();
        let expected = if balance > 0 {
            CommandErrorCode::InsufficientFunds {
                needed_cents: 200_000,
                available_cents: balance,
            }
        } else {
            CommandErrorCode::Bankrupt
        };
        assert_eq!(
            unchanged(&mut engine, tower(at(0, 0), 0)).error,
            Some(expected)
        );
        // 两种单体建筑都先校验占地，再检查国库。
        for command in [tower(at(-1, 0), 0), common::coal_plant(-1, 0)] {
            let result = unchanged(&mut engine, command);
            assert!(matches!(
                result.error,
                Some(CommandErrorCode::InvalidArgument { .. })
            ));
            assert_eq!(
                result.rejected_tiles[0].reason,
                TileRejectReason::OutOfBounds
            );
        }
    }
}

#[test]
fn demolition_refunds_once_and_invalidates_topology_even_when_bankrupt() {
    let mut state = fresh().state().clone();
    state.treasury_cents = 200_000;
    let mut built = SimEngine::from_state(state).unwrap();
    let site = at(0, 0);
    assert!(built.apply_command(tower(site, 3)).0.ok);
    assert_eq!(built.state().treasury_cents, 0);
    built.step_ticks(1);
    for balance in [0, -1] {
        let mut state = built.state().clone();
        state.treasury_cents = balance;
        let mut engine = SimEngine::from_state(state).unwrap();
        assert!(!engine.state().power_topology_dirty);
        let (result, dirty) = engine.apply_command(bulldoze(site, site));
        assert!(result.ok && result.rejected_tiles.is_empty());
        assert_eq!(result.accepted_tiles, [0]);
        assert_eq!(result.total_cost_cents, -60_000);
        assert_eq!(engine.state().treasury_cents, balance + 60_000);
        assert_eq!(dirty, [map::empty_tile(0)]);
        assert_eq!(engine.state().tiles[0], map::empty_tile(0));
        assert!(engine.state().building_order.by_id.is_empty());
        assert!(engine.state().power_topology_dirty);
        let again = unchanged(&mut engine, bulldoze(site, site));
        assert!(again.ok);
        assert_eq!(
            again.rejected_tiles[0].reason,
            TileRejectReason::NothingToBulldoze
        );
    }
}

fn mixed_city() -> SimEngine {
    let mut engine = fresh();
    for command in [
        common::coal_plant(0, 0),
        tower(at(2, 0), 1),
        tower(at(2, 1), 2),
        SimCommand::PlacePowerLinePath {
            start: at(3, 0),
            end: at(3, 1),
            bend: HorizontalFirst,
        },
        SimCommand::PlaceRoadPath {
            start: at(4, 0),
            end: at(5, 0),
            bend: HorizontalFirst,
        },
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: at(4, 1),
            end: at(4, 1),
        },
    ] {
        let (result, _) = engine.apply_command(command);
        assert!(result.ok && result.rejected_tiles.is_empty());
    }
    engine
}

#[test]
fn tower_rejects_plant_anchor_and_other_tiles_towers_lines_roads_and_zones() {
    let mut engine = mixed_city();
    for coord in [at(0, 0), at(1, 1), at(2, 0), at(3, 0), at(4, 0), at(4, 1)] {
        let result = unchanged(&mut engine, tower(coord, 1));
        assert!(matches!(
            result.error,
            Some(CommandErrorCode::InvalidArgument { .. })
        ));
        assert_eq!(
            result.rejected_tiles,
            [RejectedTile {
                index: coord_to_index(coord),
                coord,
                reason: TileRejectReason::Occupied,
            }]
        );
    }
}

#[test]
fn empty_and_off_map_demolition_leave_the_initial_entity_sequence_untouched() {
    let mut engine = fresh();
    assert_eq!(engine.state().next_entity_id, 1);
    for (start, end, reason) in [
        (at(1, 1), at(0, 0), TileRejectReason::NothingToBulldoze),
        (at(-2, 0), at(-1, 1), TileRejectReason::OutOfBounds),
    ] {
        let result = unchanged(&mut engine, bulldoze(start, end));
        assert!(result.ok);
        assert_eq!(result.rejected_tiles.len(), 4);
        assert!(result
            .rejected_tiles
            .iter()
            .all(|tile| tile.reason == reason));
    }
}

#[test]
fn mixed_demolition_counts_buildings_once_and_keeps_neighbor_road_masks() {
    let mut engine = mixed_city();
    assert_eq!(engine.state().tiles[5].road_mask, ROAD_MASK_W);
    let before = engine.state().treasury_cents;
    let (result, _) = engine.apply_command(bulldoze(at(4, 1), at(0, 0)));
    assert!(result.ok && result.rejected_tiles.is_empty());
    assert_eq!(result.accepted_tiles, [0, 1, 2, 3, 4, 64, 65, 66, 67, 68]);
    let refund = 240_000 + 2 * 60_000 + 2 * 1_500 + 3_000;
    assert_eq!(result.total_cost_cents, -refund);
    assert_eq!(engine.state().treasury_cents, before + refund);
    assert!(engine.state().building_order.by_id.is_empty());
    assert_eq!(engine.state().tiles[5].road_mask, 0);
    for idx in result.accepted_tiles {
        let mut expected = map::empty_tile(idx);
        if idx == 4 {
            expected.road_mask = ROAD_MASK_E;
        }
        assert_eq!(engine.state().tiles[idx as usize], expected);
    }
}

#[test]
fn rebuilding_uses_a_new_id_and_replay_and_save_roundtrip_preserve_hashes() {
    let mut engine = fresh();
    let site = at(2, 0);
    assert!(engine.apply_command(common::coal_plant(0, 0)).0.ok);
    assert!(engine.apply_command(tower(site, 1)).0.ok);
    let first = engine.state().tiles[2].building_id.unwrap();
    assert_ne!(engine.state().tiles[0].building_id, Some(first));
    engine.step_ticks(1);
    assert!(!unchanged(&mut engine, tower(site, 2)).ok);
    assert!(engine.apply_command(bulldoze(site, site)).0.ok);
    assert!(engine.apply_command(tower(site, 3)).0.ok);
    assert_eq!(engine.state().tiles[2].building_id, Some(first + 1));
    assert!(!engine.state().building_order.by_id.contains_key(&first));
    assert_eq!(engine.state().building_order.by_id[&(first + 1)], 3);

    let replay = SimEngine::replay_from_seed(SEED, CITY, engine.export_replay()).unwrap();
    let payload = save::encode_state_payload(engine.state()).unwrap();
    let loaded = SimEngine::from_state(save::decode_state_payload(&payload).unwrap()).unwrap();
    let copies = [replay, loaded];
    for other in &copies {
        assert_eq!(other.compute_state_hash(), engine.compute_state_hash());
        assert_eq!(other.state(), engine.state());
    }
    // 拆建后尚未刷新电网，读档与回放在下一 Tick 也应收敛到相同状态。
    engine.step_ticks(1);
    for mut other in copies {
        other.step_ticks(1);
        assert_eq!(other.compute_state_hash(), engine.compute_state_hash());
        assert_eq!(other.state(), engine.state());
    }
}

#[test]
fn tower_connects_a_home_without_adding_demand_and_removal_cuts_power_next_tick() {
    let mut engine = fresh();
    // 电站最右列为 x=1，水塔是电站与住宅旁道路间唯一的导体。
    let bridge = at(2, 0);
    let road = at(3, 0);
    let home = at(4, 0);
    for command in [
        common::coal_plant(0, 0),
        tower(bridge, 0),
        SimCommand::PlaceRoadPath {
            start: road,
            end: road,
            bend: HorizontalFirst,
        },
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: home,
            end: home,
        },
    ] {
        let (result, _) = engine.apply_command(command);
        assert!(result.ok && result.rejected_tiles.is_empty());
    }
    engine.step_ticks(15 * TICKS_PER_DAY + 1);
    let hud = engine.hud_snapshot();
    assert_eq!((hud.power_supply, hud.power_demand), (1_000, 2));
    assert!(!hud.power_outage);
    let building = engine
        .inspect_tile(2)
        .unwrap()
        .power
        .unwrap()
        .building
        .unwrap();
    assert!(building.powered && !building.is_source && !building.is_unpowered_load);
    assert_eq!(engine.state().tiles[2].flags & TILE_FLAG_NO_POWER, 0);
    assert!(!engine.state().power_topology_dirty);

    assert!(engine.apply_command(bulldoze(bridge, bridge)).0.ok);
    assert!(engine.state().power_topology_dirty);
    assert!(!engine.hud_snapshot().power_outage);
    assert_eq!(engine.state().tiles[2].road_mask, ROAD_MASK_E);
    engine.step_ticks(1);
    assert!(engine.hud_snapshot().power_outage);
    assert_ne!(engine.state().tiles[4].flags & TILE_FLAG_NO_POWER, 0);
    assert!(!engine.state().power_topology_dirty);

    assert!(engine.apply_command(tower(bridge, 3)).0.ok);
    assert!(engine.state().power_topology_dirty);
    assert!(engine.hud_snapshot().power_outage);
    engine.step_ticks(1);
    assert!(!engine.state().power_topology_dirty);
    assert!(!engine.hud_snapshot().power_outage);
    assert_eq!(engine.hud_snapshot().power_demand, 2);
    assert_eq!(engine.state().tiles[4].flags & TILE_FLAG_NO_POWER, 0);
}

#[test]
fn isolated_tower_never_reports_an_outage_and_charges_water_upkeep_once_per_month() {
    let mut engine = fresh();
    let site = at(0, 0);
    assert!(engine.apply_command(tower(site, 0)).0.ok);
    for (water, upkeep) in [(100, 10_000), (70, 7_000), (0, 0)] {
        let budget = SimCommand::SetBudget {
            power: Some(25),
            water: Some(water),
        };
        assert!(engine.apply_command(budget).0.ok);
        let before = engine.state().treasury_cents;
        engine.step_ticks(TICKS_PER_MONTH);
        let hud = engine.hud_snapshot();
        assert_eq!((hud.power_supply, hud.power_demand), (0, 0));
        assert!(!hud.power_outage);
        assert_eq!(hud.alerts_count, 0);
        assert_eq!(engine.state().tiles[0].flags & TILE_FLAG_NO_POWER, 0);
        assert_eq!(
            hud.monthly_records.last().unwrap().road_upkeep_cents,
            upkeep
        );
        assert_eq!(hud.treasury_cents, before - upkeep);
    }
}
