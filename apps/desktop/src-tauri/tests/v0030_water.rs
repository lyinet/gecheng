//! P0-13：指令、Tick、读档后，所有只读接口共用一次供水分配。
use gecheng_desktop_lib::service::SimService;
use sim_core::save::encode_state_payload;
use sim_protocol::{
    BendDirection::HorizontalFirst, OverlayLayer, SimCommand, StateFrame, TileCoord,
    WaterInspection, ZoneKind, TILE_FLAG_CONSTRUCTING, TILE_FLAG_NO_WATER,
};

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn dispatch(service: &mut SimService, command: SimCommand) -> StateFrame {
    let seq = service.engine().state_seq();
    let rev = service.engine().overlay_rev();
    let out = service.dispatch(command).unwrap();
    assert!(
        out.result.ok && out.result.rejected_tiles.is_empty(),
        "{:?}",
        out.result
    );
    let frame = out.frame.unwrap();
    assert_eq!(frame.state_seq, seq + 1);
    assert_eq!(frame.overlay_rev, rev);
    frame
}

fn utilities() -> SimService {
    let mut service = SimService::new([42; 32], "water").unwrap();
    dispatch(
        &mut service,
        SimCommand::PlaceRoadPath {
            start: at(2, 1),
            end: at(9, 1),
            bend: HorizontalFirst,
        },
    );
    for (def, x) in [("power_coal_s", 0), ("water_tower_s", 2)] {
        dispatch(
            &mut service,
            SimCommand::PlaceBuilding {
                def_id: def.into(),
                anchor: at(x, 0),
                rotation: 0,
            },
        );
    }
    service
}

fn homes() -> SimService {
    let mut service = utilities();
    for x in [3, 5, 9] {
        dispatch(
            &mut service,
            SimCommand::PlaceZoneRect {
                zone: ZoneKind::Residential,
                start: at(x, 0),
                end: at(x, 0),
            },
        );
    }
    // 首日开工名额只有两栋，等第三栋次日落成并完成供水分配。
    service.advance_ticks(162).unwrap();
    service
}

fn water(service: &SimService, index: i32) -> WaterInspection {
    let result = service.inspect_tile(index).unwrap();
    assert_eq!(result.city_epoch, service.engine().city_epoch());
    assert_eq!(result.state_seq, service.engine().state_seq());
    result.water.unwrap()
}

fn overlay(service: &SimService) -> Vec<u8> {
    let bytes = service.get_overlay(OverlayLayer::Water).unwrap();
    assert_eq!(bytes.len(), 4108);
    assert_eq!(&bytes[..4], &service.engine().city_epoch().to_le_bytes());
    assert_eq!(&bytes[4..12], &service.engine().state_seq().to_le_bytes());
    bytes[12..].to_vec()
}

#[test]
fn roads_sources_zero_demand_and_unfinished_zones_are_distinct() {
    let mut service = utilities();
    let command = dispatch(
        &mut service,
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: at(3, 0),
            end: at(3, 0),
        },
    );
    assert_eq!(command.hud.water_supply, 0);
    assert!(service.inspect_tile(2).unwrap().water.is_none());
    assert!(overlay(&service).iter().all(|&b| b == 0));

    let frame = service.advance_ticks(50).unwrap().unwrap();
    let full = service.full_snapshot("test").unwrap();
    assert_eq!(frame.hud, full.hud);
    assert_eq!((frame.hud.water_supply, frame.hud.water_demand), (600, 0));
    assert!(!frame.hud.water_outage);
    assert_eq!(frame.hud.alerts_count, 0);
    assert_ne!(full.tiles[3].flags & TILE_FLAG_CONSTRUCTING, 0);
    let cells = overlay(&service);
    for i in [0, 1, 64, 65, 3, 4095] {
        assert!(service.inspect_tile(i as i32).unwrap().water.is_none());
        assert_eq!(cells[i], 0);
        assert_eq!(full.tiles[i].flags & TILE_FLAG_NO_WATER, 0);
    }
    let road = water(&service, 66);
    assert_eq!(road.component_id, 2);
    assert_eq!((road.supply, road.demand, road.allocated), (600, 0, 0));
    assert!(!road.has_outage && !road.is_island_outage && road.building.is_none());
    assert_eq!(cells[66], 0);
    let mut tower = water(&service, 2);
    let source = tower.building.take().unwrap();
    assert_eq!(tower, road);
    assert_eq!(source.anchor_index, 2);
    assert_eq!(Some(source.building_id), full.tiles[2].building_id);
    assert!(source.is_source && source.watered && !source.is_unwatered_load);
    assert_eq!(cells[2], 255);
}

#[test]
fn paused_replacement_hides_stale_inspection_but_preserves_the_published_overlay() {
    let mut service = homes();
    let site = at(2, 0);
    let before = water(&service, 2).building.unwrap();
    let published = overlay(&service);
    assert_eq!(published[2], 255);
    let cut = dispatch(
        &mut service,
        SimCommand::BulldozeRect {
            start: site,
            end: site,
        },
    );
    assert!(service.inspect_tile(2).unwrap().water.is_none());
    assert!(overlay(&service) == published);
    assert_eq!(cut.hud.water_supply, 600);
    assert_eq!(overlay(&service)[5], 192);

    dispatch(
        &mut service,
        SimCommand::PlaceBuilding {
            def_id: "water_tower_s".into(),
            anchor: site,
            rotation: 0,
        },
    );
    assert!(service.inspect_tile(2).unwrap().water.is_none());
    assert!(overlay(&service) == published);
    let frame = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!(frame.overlay_rev, cut.overlay_rev + 1);
    let after = water(&service, 2).building.unwrap();
    assert_ne!(after.building_id, before.building_id);
    assert!(after.is_source);
    assert_eq!(overlay(&service)[2], 255);
}

#[test]
fn tower_and_road_changes_publish_once_per_tick() {
    let mut service = homes();
    let tower = at(2, 0);
    let road = at(4, 1);
    for (command, supply, outage) in [
        (
            SimCommand::BulldozeRect {
                start: tower,
                end: tower,
            },
            0,
            true,
        ),
        (
            SimCommand::PlaceBuilding {
                def_id: "water_tower_s".into(),
                anchor: tower,
                rotation: 0,
            },
            600,
            false,
        ),
        (
            SimCommand::BulldozeRect {
                start: road,
                end: road,
            },
            600,
            true,
        ),
        (
            SimCommand::PlaceRoadPath {
                start: road,
                end: road,
                bend: HorizontalFirst,
            },
            600,
            false,
        ),
    ] {
        let before = service.full_snapshot("test").unwrap();
        let cells = overlay(&service);
        let pending = dispatch(&mut service, command);
        assert_eq!(pending.hud.water_supply, before.hud.water_supply);
        assert_eq!(pending.hud.water_outage, before.hud.water_outage);
        assert_eq!(overlay(&service)[2], cells[2], "同一图层版本不能提前变色");
        assert_eq!(overlay(&service)[5], cells[5]);
        let frame = service.advance_ticks(1).unwrap().unwrap();
        assert_eq!(frame.state_seq, pending.state_seq + 1);
        assert_eq!(frame.overlay_rev, pending.overlay_rev + 1);
        assert_eq!(frame.hud.water_supply, supply);
        assert_eq!(frame.hud.water_outage, outage);
        let full = service.full_snapshot("test").unwrap();
        assert_eq!(full.hud, frame.hud);
        assert_eq!(full.tiles[5].flags & TILE_FLAG_NO_WATER != 0, outage);
        assert_eq!(
            water(&service, 5).building.unwrap().is_unwatered_load,
            outage
        );
        let cells = overlay(&service);
        assert_eq!(cells[2], if supply == 0 { 0 } else { 255 });
        assert_eq!(cells[5], if outage { 64 } else { 192 });
    }
}

#[test]
fn completed_home_adds_demand_on_the_tick_after_day_end() {
    let mut service = utilities();
    let site = at(3, 0);
    dispatch(
        &mut service,
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: site,
            end: site,
        },
    );
    let before = service.advance_ticks(149).unwrap().unwrap();
    let completed = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!(completed.state_seq, before.state_seq + 1);
    assert_eq!(completed.overlay_rev, before.overlay_rev + 1);
    assert_eq!(completed.hud.water_demand, 0);
    assert!(service.inspect_tile(3).unwrap().water.is_none());
    assert_eq!(overlay(&service)[3], 0);
    let published = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!(published.state_seq, completed.state_seq + 1);
    assert_eq!(published.overlay_rev, completed.overlay_rev + 1);
    assert_eq!(published.hud.water_demand, 2);
    assert_eq!(water(&service, 3).allocated, 2);
    assert_eq!(overlay(&service)[3], 192);
    let unchanged = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!(unchanged.state_seq, published.state_seq + 1);
    assert_eq!(unchanged.overlay_rev, published.overlay_rev);
}

#[test]
fn repeated_loads_publish_pending_budgets_in_distinct_epochs() {
    let mut service = homes();
    let mut epoch = service.engine().city_epoch();
    for pct in [0, 100] {
        dispatch(
            &mut service,
            SimCommand::SetBudget {
                power: None,
                water: Some(pct),
            },
        );
        let payload = service.encode_payload().unwrap();
        service.load_payload(&payload).unwrap();
        epoch += 1;
        let full = service.full_snapshot("test").unwrap();
        assert_eq!(
            (full.city_epoch, full.state_seq, full.overlay_rev),
            (epoch, 0, 0)
        );
        let dry = pct == 0;
        assert_eq!(full.hud.water_supply, if dry { 0 } else { 600 });
        assert_eq!(full.hud.water_outage, dry);
        assert_eq!(full.tiles[5].flags & TILE_FLAG_NO_WATER != 0, dry);
        let home = water(&service, 5);
        assert_eq!(home.has_outage, dry);
        assert!(!home.is_island_outage);
        assert_eq!(overlay(&service)[5], if dry { 64 } else { 192 });
        assert_eq!(service.encode_payload().unwrap(), payload);
        service.advance_ticks(1).unwrap();
    }
    service.reset([42; 32], "next").unwrap();
    assert_eq!(service.engine().city_epoch(), epoch + 1);
    assert_eq!(service.engine().state_seq(), 0);
}

#[test]
fn budgets_publish_one_alert_per_category_and_only_invalidate_on_tick() {
    let mut service = homes();
    for (power, water_pct, alerts) in [(0, 100, 1), (0, 0, 2), (100, 0, 1), (100, 100, 0)] {
        let before = service.full_snapshot("test").unwrap();
        let command = dispatch(
            &mut service,
            SimCommand::SetBudget {
                power: Some(power),
                water: Some(water_pct),
            },
        );
        assert_eq!(command.state_seq, before.state_seq + 1);
        assert_eq!(command.overlay_rev, before.overlay_rev);
        // 拨款比例立即发布，水电产能、告警和图层仍等下一 Tick。
        let mut expected_hud = before.hud.clone();
        expected_hud.budget_power = power;
        expected_hud.budget_water = water_pct;
        assert_eq!(command.hud, expected_hud);
        assert_eq!(water(&service, 5).supply, before.hud.water_supply);
        assert_eq!(
            overlay(&service)[5],
            if before.hud.water_outage { 64 } else { 192 }
        );

        let frame = service.advance_ticks(1).unwrap().unwrap();
        assert_eq!(frame.state_seq, command.state_seq + 1);
        assert_eq!(frame.overlay_rev, command.overlay_rev + 1);
        let dry = water_pct == 0;
        let supply = if dry { 0 } else { 600 };
        assert_eq!(
            (frame.hud.water_supply, frame.hud.water_demand),
            (supply, 6)
        );
        assert_eq!(frame.hud.power_outage, power == 0);
        assert_eq!(frame.hud.water_outage, dry);
        assert_eq!(frame.hud.alerts_count, alerts);
        let tower = water(&service, 2).building.unwrap();
        assert!(tower.is_source && !tower.is_unwatered_load);
        assert_eq!(tower.watered, !dry);
        let cells = overlay(&service);
        assert_eq!(cells[2], 255);
        let home = water(&service, 5);
        assert_eq!(
            (home.supply, home.demand, home.allocated),
            (supply, 6, if dry { 0 } else { 6 })
        );
        assert_eq!(home.has_outage, dry);
        assert!(!home.is_island_outage);
        assert_eq!(home.building.unwrap().is_unwatered_load, dry);
        assert_eq!(cells[5], if dry { 64 } else { 192 });
        if dry != before.hud.water_outage {
            let tile = frame
                .dirty_tiles
                .iter()
                .find(|tile| tile.index == 5)
                .unwrap();
            assert_eq!(tile.flags & TILE_FLAG_NO_WATER != 0, dry);
        }
    }
}

// 用高压线替换两段路，保持供电，留下两个无源供水分量。
fn split_roads(service: &mut SimService) {
    for x in [4, 8] {
        let start = at(x, 1);
        dispatch(service, SimCommand::BulldozeRect { start, end: start });
        assert!(service.inspect_tile(64 + x).unwrap().water.is_none());
        dispatch(
            service,
            SimCommand::PlacePowerLinePath {
                start,
                end: start,
                bend: HorizontalFirst,
            },
        );
    }
}

fn assert_islands(service: &SimService) {
    let full = service.full_snapshot("test").unwrap();
    assert_eq!((full.hud.water_supply, full.hud.water_demand), (600, 6));
    assert!(full.hud.water_outage && !full.hud.power_outage);
    assert_eq!(full.hud.alerts_count, 1);
    let cells = overlay(service);
    for (i, component, dry) in [(3, 2, false), (5, 69, true), (9, 73, true)] {
        let mut home = water(service, i);
        let b = home.building.take().unwrap();
        assert_eq!(home, water(service, 64 + i));
        assert_eq!(home.component_id, component);
        assert_eq!(home.supply, if dry { 0 } else { 600 });
        assert_eq!(home.demand, 2);
        assert_eq!(home.allocated, if dry { 0 } else { 2 });
        assert_eq!(home.has_outage, dry);
        assert_eq!(home.is_island_outage, dry);
        assert_eq!(b.anchor_index, i as u16);
        assert!(!b.is_source);
        assert_eq!(b.watered, !dry);
        assert_eq!(b.is_unwatered_load, dry);
        let tile = &full.tiles[i as usize];
        assert_eq!(Some(b.building_id), tile.building_id);
        assert_eq!(tile.flags & TILE_FLAG_NO_WATER != 0, dry);
        assert_eq!(cells[i as usize], if dry { 64 } else { 192 });
    }
    for line in [68, 72] {
        assert!(service.inspect_tile(line).unwrap().water.is_none());
        assert_eq!(cells[line as usize], 0);
    }
}

#[test]
fn two_dry_islands_share_one_alert_even_with_a_citywide_surplus() {
    let mut service = homes();
    split_roads(&mut service);
    assert!(!service.engine().hud_snapshot().water_outage);
    assert_eq!(water(&service, 5).component_id, 2);
    assert_eq!(overlay(&service)[5], 192);
    let frame = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!(frame.hud, service.full_snapshot("test").unwrap().hud);
    assert_islands(&service);
}

#[test]
fn a_roadless_home_counts_toward_city_demand_but_has_no_water_component() {
    let mut service = homes();
    let start = at(9, 1);
    dispatch(&mut service, SimCommand::BulldozeRect { start, end: start });
    let frame = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!((frame.hud.water_supply, frame.hud.water_demand), (600, 6));
    assert!(frame.hud.water_outage);
    assert_eq!(water(&service, 2).demand, 4);
    assert!(service.inspect_tile(9).unwrap().water.is_none());
    assert_eq!(overlay(&service)[9], 0);
    // 住宅本身导电，脱离道路后仍自成电网孤岛；供水仅靠道路接入。
    let power = service.inspect_tile(9).unwrap().power.unwrap();
    assert!(power.is_island_outage);
    assert_eq!(
        service.get_overlay(OverlayLayer::Power).unwrap()[12 + 9],
        64
    );
    let full = service.full_snapshot("test").unwrap();
    assert_ne!(full.tiles[9].flags & TILE_FLAG_NO_WATER, 0);
}

#[test]
fn loading_a_pending_cut_rebuilds_all_views_before_the_first_tick() {
    let mut service = homes();
    split_roads(&mut service);
    let epoch = service.engine().city_epoch();
    let hash = service.engine().compute_state_hash();
    let payload = service.encode_payload().unwrap();
    let mut control = service.engine().clone();
    let expected_dirty = control.step_ticks(1);
    assert_eq!(service.load_payload(&payload).unwrap(), hash);
    assert_ne!(service.engine().city_epoch(), epoch);
    assert_eq!(service.engine().state_seq(), 0);
    assert_islands(&service);
    let saved = service.engine().state().tiles[5].clone();
    assert_eq!(saved.flags & TILE_FLAG_NO_WATER, 0);
    let frame = service.engine().build_state_frame(vec![saved]);
    assert_eq!(frame.hud, service.full_snapshot("test").unwrap().hud);
    assert_ne!(frame.dirty_tiles[0].flags & TILE_FLAG_NO_WATER, 0);
    assert_eq!(service.encode_payload().unwrap(), payload);
    assert_eq!(service.engine().compute_state_hash(), hash);
    let next = service.advance_ticks(1).unwrap().unwrap();
    assert_eq!(next.dirty_tiles, expected_dirty);
    assert_islands(&service);
    assert_eq!(
        service.engine().compute_state_hash(),
        control.compute_state_hash()
    );
}

#[test]
fn a_two_by_two_load_has_one_allocation_and_four_identical_cells() {
    let mut service = utilities();
    let mut state = service.engine().state().clone();
    state.milestone_mask |= 1 << 2;
    service
        .load_payload(&encode_state_payload(&state).unwrap())
        .unwrap();
    dispatch(
        &mut service,
        SimCommand::PlaceBuilding {
            def_id: "ai_auto_factory".into(),
            anchor: at(3, 2),
            rotation: 0,
        },
    );
    service.advance_ticks(1).unwrap();
    for dry in [false, true] {
        if dry {
            dispatch(
                &mut service,
                SimCommand::SetBudget {
                    power: None,
                    water: Some(0),
                },
            );
            service.advance_ticks(1).unwrap();
        }
        let full = service.full_snapshot("test").unwrap();
        let cells = overlay(&service);
        let factory = water(&service, 131);
        let jobs = if dry { 0 } else { 10 };
        assert_eq!(full.hud.jobs_ai, jobs);
        assert_eq!(full.hud.effective_jobs, jobs);
        assert_eq!(full.hud.jobs_industrial_raw, 0);
        assert_eq!(full.hud.displaced_jobs, 0);
        let inspection = service.inspect_building(196).unwrap().unwrap();
        assert_eq!(inspection.jobs, jobs);
        assert_eq!(full.hud.water_demand, 30);
        assert_eq!(factory.demand, 30);
        assert_eq!(factory.allocated, if dry { 0 } else { 30 });
        assert_eq!(factory.building.as_ref().unwrap().anchor_index, 131);
        for i in [131, 132, 195, 196] {
            assert_eq!(water(&service, i as i32), factory);
            assert_eq!(cells[i], if dry { 64 } else { 192 });
            assert_eq!(full.tiles[i].flags & TILE_FLAG_NO_WATER != 0, dry);
        }
    }
}
