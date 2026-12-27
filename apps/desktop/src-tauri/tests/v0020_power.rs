//! P0-11：全量、指令帧、Tick 帧、检查器和原始图层共用一次电网发布。
use gecheng_desktop_lib::service::SimService;
use sim_core::save::encode_state_payload;
use sim_protocol::{
    BendDirection::HorizontalFirst, IpcErrorCode, OverlayLayer, SimCommand, StateFrame, TileCoord,
    TileOccupancy, ZoneKind, TILE_FLAG_NO_POWER,
};

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn dispatch(service: &mut SimService, cmd: SimCommand) -> StateFrame {
    let outcome = service.dispatch(cmd).unwrap();
    assert!(outcome.result.ok && outcome.result.rejected_tiles.is_empty());
    outcome.frame.unwrap()
}

fn bridge(line: bool) -> SimCommand {
    let start = at(3, 1);
    if line {
        SimCommand::PlacePowerLinePath {
            start,
            end: start,
            bend: HorizontalFirst,
        }
    } else {
        SimCommand::PlaceRoadPath {
            start,
            end: start,
            bend: HorizontalFirst,
        }
    }
}

fn powered_city(line: bool) -> SimService {
    let mut service = SimService::new([42; 32], "power").unwrap();
    dispatch(
        &mut service,
        SimCommand::PlaceBuilding {
            def_id: "power_coal_s".into(),
            anchor: at(0, 0),
            rotation: 0,
        },
    );
    for (start, end) in [(2, 2), (4, 6)] {
        dispatch(
            &mut service,
            SimCommand::PlaceRoadPath {
                start: at(start, 1),
                end: at(end, 1),
                bend: HorizontalFirst,
            },
        );
    }
    dispatch(&mut service, bridge(line));
    // 水塔与住宅位于桥的同一侧，断桥只触发停电告警。
    dispatch(
        &mut service,
        SimCommand::PlaceBuilding {
            def_id: "water_tower_s".into(),
            anchor: at(6, 2),
            rotation: 0,
        },
    );
    dispatch(
        &mut service,
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: at(5, 0),
            end: at(6, 0),
        },
    );
    assert_eq!(service.engine().hud_snapshot().power_supply, 0);
    assert!(service.inspect_tile(0).unwrap().power.is_none());
    assert!(service.get_overlay(OverlayLayer::Power).unwrap()[12..]
        .iter()
        .all(|&b| b == 0));
    service.advance_ticks(152).unwrap();
    service
}

fn assert_published(service: &SimService, frame: &StateFrame, supply: u32, island: bool) {
    let outage = island || supply == 0;
    let full = service.full_snapshot("test").unwrap();
    assert_eq!(frame.hud, full.hud);
    assert_eq!(frame.overlay_rev, full.overlay_rev);
    assert_eq!((full.hud.power_supply, full.hud.power_demand), (supply, 4));
    assert_eq!(full.hud.power_outage, outage);
    assert!(!full.hud.water_outage);
    // 两栋同时断电也只有一类告警。
    assert_eq!(full.hud.alerts_count, u16::from(outage));
    let bytes = service.get_overlay(OverlayLayer::Power).unwrap();
    assert_eq!(bytes.len(), 4108);
    assert_eq!(&bytes[..4], &frame.city_epoch.to_le_bytes());
    assert_eq!(&bytes[4..12], &frame.state_seq.to_le_bytes());
    let tiles = &bytes[12..];
    for i in [0, 1, 64, 65] {
        assert_eq!(tiles[i], 255);
        let plant = service
            .inspect_tile(i as i32)
            .unwrap()
            .power
            .unwrap()
            .building
            .unwrap();
        assert!(plant.is_source && !plant.is_unpowered_load);
        assert_eq!(plant.anchor_index, 0);
    }
    assert_eq!(&tiles[66..71], &[0; 5]);
    let road = service.inspect_tile(68).unwrap().power.unwrap();
    assert!(road.building.is_none());
    for i in [5, 6] {
        assert_eq!(full.tiles[i].flags & TILE_FLAG_NO_POWER != 0, outage);
        assert_eq!(tiles[i], if outage { 64 } else { 192 });
        let result = service.inspect_tile(i as i32).unwrap();
        assert_eq!(result.city_epoch, frame.city_epoch);
        assert_eq!(result.state_seq, frame.state_seq);
        let power = result.power.unwrap();
        assert_eq!(power.component_id, if island { 5 } else { 0 });
        assert_eq!(road.component_id, power.component_id);
        assert_eq!(power.supply, if island { 0 } else { supply });
        assert_eq!(power.demand, 4);
        assert_eq!(power.allocated, if outage { 0 } else { 4 });
        assert_eq!(power.has_outage, outage);
        assert_eq!(power.is_island_outage, island);
        let building = power.building.unwrap();
        assert_eq!(Some(building.building_id), full.tiles[i].building_id);
        assert_eq!(building.powered, !outage);
        assert_eq!(building.is_unpowered_load, outage);
    }
    assert_eq!(service.engine().state_seq(), frame.state_seq);
}

#[test]
fn a_positive_tick_batch_always_publishes_exactly_one_successor_frame() {
    let mut service = SimService::new([42; 32], "frames").unwrap();
    assert!(service.advance_ticks(0).unwrap().is_none());
    let first = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!((first.state_seq, first.overlay_rev), (1, 0));
    let daily = service.advance_ticks(9).unwrap().unwrap();
    assert_eq!((daily.state_seq, daily.overlay_rev), (2, 1));
    let command = dispatch(&mut service, bridge(true));
    assert_eq!(command.state_seq, 3);
    let batch = service.advance_ticks(30).unwrap().unwrap();
    assert_eq!(batch.state_seq, 4);
    assert_eq!(batch.hud.tick, 40);
    assert_eq!(service.inspect_tile(67).unwrap().state_seq, batch.state_seq);
    assert_eq!(
        &service.get_overlay(OverlayLayer::Power).unwrap()[4..12],
        &4u64.to_le_bytes()
    );
    let rev = batch.overlay_rev;
    let budget = dispatch(
        &mut service,
        SimCommand::SetBudget {
            power: Some(60),
            water: None,
        },
    );
    let unchanged = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!(unchanged.state_seq, budget.state_seq + 1);
    assert_eq!(unchanged.overlay_rev, rev, "无电站，拨款变化没有改变电网");
    let before = service.advance_ticks(8).unwrap().unwrap();
    let cut = dispatch(
        &mut service,
        SimCommand::BulldozeRect {
            start: at(3, 1),
            end: at(3, 1),
        },
    );
    let daily_cut = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!(daily_cut.state_seq, cut.state_seq + 1);
    assert_eq!(
        daily_cut.overlay_rev,
        before.overlay_rev + 1,
        "日结与电网变化同 Tick"
    );
}

#[test]
fn only_road_or_line_cut_and_repair_are_published_on_the_next_tick() {
    for line in [false, true] {
        let mut service = powered_city(line);
        let rev = service.engine().overlay_rev();
        let cut = dispatch(
            &mut service,
            SimCommand::BulldozeRect {
                start: at(3, 1),
                end: at(3, 1),
            },
        );
        assert_eq!(cut.overlay_rev, rev);
        assert!(service.inspect_tile(67).unwrap().power.is_none());
        assert_published(&service, &cut, 1000, false);
        let offline = service.advance_ticks(1).unwrap().unwrap();
        assert_eq!(offline.overlay_rev, rev + 1);
        assert_published(&service, &offline, 1000, true);
        let repaired = dispatch(&mut service, bridge(line));
        assert_eq!(repaired.overlay_rev, offline.overlay_rev);
        assert_published(&service, &repaired, 1000, true);
        let online = service.advance_ticks(1).unwrap().unwrap();
        assert_eq!(online.overlay_rev, rev + 2);
        assert_published(&service, &online, 1000, false);
        for (frame, outage) in [(offline, true), (online, false)] {
            for i in [5, 6] {
                let tile = frame.dirty_tiles.iter().find(|t| t.index == i).unwrap();
                assert_eq!(tile.flags & TILE_FLAG_NO_POWER != 0, outage);
            }
        }
    }
}

#[test]
fn reload_with_a_pending_cut_publishes_one_consistent_new_epoch_without_mutating_the_save() {
    let mut service = powered_city(false);
    let cut = dispatch(
        &mut service,
        SimCommand::BulldozeRect {
            start: at(3, 1),
            end: at(3, 1),
        },
    );
    let hash = service.engine().compute_state_hash();
    let payload = service.encode_payload().unwrap();
    let mut control = service.engine().clone();
    let expected_dirty = control.step_ticks(1);
    assert_eq!(service.load_payload(&payload).unwrap(), hash);
    let engine = service.engine();
    assert_ne!(engine.city_epoch(), cut.city_epoch);
    assert_eq!(engine.state_seq(), 0);
    let saved = engine.state().tiles[5].clone();
    assert_eq!(saved.flags & TILE_FLAG_NO_POWER, 0);
    let frame = engine.build_state_frame(vec![saved]);
    assert_published(&service, &frame, 1000, true);
    assert_ne!(frame.dirty_tiles[0].flags & TILE_FLAG_NO_POWER, 0);
    assert_eq!(service.encode_payload().unwrap(), payload);
    assert_eq!(service.engine().compute_state_hash(), hash);
    let next = service.advance_ticks(1).unwrap().unwrap();
    assert_published(&service, &next, 1000, true);
    assert_eq!(next.dirty_tiles, expected_dirty);
    assert_eq!(
        service.engine().compute_state_hash(),
        control.compute_state_hash()
    );
}

#[test]
fn capacity_shortage_is_not_a_disconnected_island() {
    let mut service = powered_city(true);
    let command = dispatch(
        &mut service,
        SimCommand::SetBudget {
            power: Some(0),
            water: None,
        },
    );
    assert_published(&service, &command, 1000, false);
    let offline = service.advance_ticks(1).unwrap().unwrap();
    assert_published(&service, &offline, 0, false);
}

#[test]
fn two_roadless_islands_share_one_alert_per_utility_and_zero_demand_facilities_stay_neutral() {
    let mut service = SimService::new([42; 32], "islands").unwrap();
    let mut state = service.engine().state().clone();
    for (i, def) in [
        (0, "water_tower_s"),
        (1, "res_lv1"),
        (5, "park_small"),
        (6, "res_lv1"),
    ] {
        let tile = &mut state.tiles[i];
        tile.occupancy = TileOccupancy::Building;
        tile.def_id = Some(def.into());
        tile.level = 1;
        tile.building_id = Some(i as u64 + 1);
        tile.is_anchor = true;
    }
    service
        .load_payload(&encode_state_payload(&state).unwrap())
        .unwrap();
    let frame = service.advance_ticks(1).unwrap().unwrap();
    assert!(frame.hud.power_outage);
    assert!(frame.hud.water_outage);
    assert_eq!((frame.hud.alerts_count, frame.hud.power_demand), (2, 4));
    let bytes = service.get_overlay(OverlayLayer::Power).unwrap();
    let full = service.full_snapshot("test").unwrap();
    for (i, id, load) in [(0, 0, false), (1, 0, true), (5, 5, false), (6, 5, true)] {
        let power = service.inspect_tile(i as i32).unwrap().power.unwrap();
        assert_eq!(power.component_id, id);
        assert!(power.is_island_outage && power.has_outage);
        assert_eq!((power.supply, power.demand, power.allocated), (0, 2, 0));
        assert_eq!(power.building.unwrap().is_unpowered_load, load);
        assert_eq!(full.tiles[i].flags & TILE_FLAG_NO_POWER != 0, load);
        assert_eq!(bytes[12 + i], if load { 64 } else { 0 });
    }
    for i in [1, 6] {
        dispatch(
            &mut service,
            SimCommand::BulldozeRect {
                start: at(i, 0),
                end: at(i, 0),
            },
        );
    }
    let neutral = service.advance_ticks(1).unwrap().unwrap();
    assert!(!neutral.hud.power_outage);
    assert_eq!(neutral.hud.alerts_count, 0);
}

#[test]
fn no_load_no_alert_and_empty_results_are_distinct_from_invalid_indices() {
    let mut service = SimService::new([42; 32], "empty").unwrap();
    let mut state = service.engine().state().clone();
    for (i, def) in [(0, "water_tower_s"), (2, "park_small")] {
        let tile = &mut state.tiles[i];
        tile.occupancy = TileOccupancy::Building;
        tile.def_id = Some(def.into());
        tile.level = 1;
        tile.building_id = Some(i as u64 + 1);
        tile.is_anchor = true;
    }
    state.tiles[3].occupancy = TileOccupancy::Zone;
    state.tiles[3].zone = Some(ZoneKind::Residential);
    service
        .load_payload(&encode_state_payload(&state).unwrap())
        .unwrap();
    let full = service.full_snapshot("test").unwrap();
    assert!(!full.hud.power_outage);
    assert_eq!(full.hud.alerts_count, 0);
    for i in [0, 2] {
        let power = service.inspect_tile(i).unwrap().power.unwrap();
        assert_eq!((power.supply, power.demand, power.allocated), (0, 0, 0));
        assert!(!power.has_outage && !power.is_island_outage);
        let building = power.building.unwrap();
        assert!(!building.powered && !building.is_unpowered_load);
        assert_eq!(full.tiles[i as usize].flags & TILE_FLAG_NO_POWER, 0);
    }
    assert!(service.get_overlay(OverlayLayer::Power).unwrap()[12..]
        .iter()
        .all(|&b| b == 0));
    for i in [3, 4095] {
        assert_eq!(service.inspect_tile(i).unwrap().power, None);
    }
    for i in [-1, 4096, 65536] {
        assert_eq!(
            service.inspect_tile(i).unwrap_err().code,
            IpcErrorCode::InvalidArgument
        );
    }
}
