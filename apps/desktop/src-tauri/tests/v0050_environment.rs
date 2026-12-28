use gecheng_desktop_lib::service::{SimService, DEFAULT_CITY_SEED};
use sim_core::clock::TICKS_PER_DAY;
use sim_protocol::{
    BendDirection, BuildingInspection, IpcErrorCode, SimCommand, StateFrame, TileCoord, ZoneKind,
    TILE_FLAG_ABANDONED,
};

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn place(def_id: &str, x: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: def_id.into(),
        anchor: at(x, 0),
        rotation: 0,
    }
}

fn dispatch(service: &mut SimService, command: SimCommand) {
    let outcome = service.dispatch(command).unwrap();
    assert!(
        outcome.result.ok && outcome.result.rejected_tiles.is_empty(),
        "{:?}",
        outcome.result
    );
    assert!(outcome.frame.is_some());
}

fn district(zones: &[(i32, ZoneKind)]) -> SimService {
    let mut service = SimService::new(DEFAULT_CITY_SEED, "inspect").unwrap();
    dispatch(
        &mut service,
        SimCommand::PlaceRoadPath {
            start: at(2, 1),
            end: at(16, 1),
            bend: BendDirection::HorizontalFirst,
        },
    );
    dispatch(&mut service, place("power_coal_s", 0));
    dispatch(&mut service, place("water_tower_s", 6));
    for &(x, zone) in zones {
        dispatch(
            &mut service,
            SimCommand::PlaceZoneRect {
                zone,
                start: at(x, 0),
                end: at(x, 0),
            },
        );
    }
    service
}

fn end_day(service: &mut SimService, day: u64) -> StateFrame {
    let ticks = day * TICKS_PER_DAY - service.engine().state().tick;
    service.advance_ticks(ticks).unwrap().unwrap()
}

fn inspect(service: &SimService, index: i32) -> BuildingInspection {
    let b = service.inspect_building(index).unwrap().unwrap();
    assert_eq!(
        (b.city_epoch, b.state_seq),
        (service.engine().city_epoch(), service.engine().state_seq())
    );
    assert_eq!(i32::from(b.index), index);
    b
}

#[test]
fn inspection_uses_current_footprints_and_rejects_invalid_indices() {
    let mut service = district(&[]);
    assert_eq!(service.inspect_building(2).unwrap(), None);
    assert_eq!(service.inspect_building(66).unwrap(), None); // 道路
    for index in [-1, 4096, 65536, i32::MAX] {
        assert_eq!(
            service.inspect_building(index).unwrap_err().code,
            IpcErrorCode::InvalidArgument
        );
    }
    dispatch(&mut service, place("park_small", 5));
    let park = inspect(&service, 5);
    assert_eq!(
        (park.powered, park.watered, park.satisfaction),
        (None, None, None)
    );
    end_day(&mut service, 1);
    let plant = inspect(&service, 0);
    assert_eq!(
        (plant.anchor_index, plant.pollution, plant.satisfaction),
        (0, 69, None)
    );
    for index in [1, 64, 65] {
        assert_eq!(
            inspect(&service, index),
            BuildingInspection {
                index: index as u16,
                ..plant.clone()
            }
        );
    }
    dispatch(
        &mut service,
        SimCommand::BulldozeRect {
            start: at(1, 1),
            end: at(1, 1),
        },
    );
    assert_eq!(service.inspect_building(0).unwrap(), None);
}

#[test]
fn hud_and_inspection_track_upgrades_abandonment_and_recovery() {
    let mut service = district(&[(12, ZoneKind::Residential)]);
    for x in [11, 13] {
        dispatch(&mut service, place("park_small", x));
    }
    dispatch(
        &mut service,
        SimCommand::SetTaxRates {
            r: Some(0),
            c: None,
            i: None,
        },
    );
    assert_eq!(
        service.full_snapshot("test").unwrap().hud.happiness_avg,
        None
    );
    assert_eq!(end_day(&mut service, 14).hud.happiness_avg, None);
    assert_eq!(service.inspect_building(12).unwrap(), None);
    let frame = end_day(&mut service, 44);
    let home = inspect(&service, 12);
    assert_eq!(frame.hud.happiness_avg, Some(85));
    assert_eq!(home.satisfaction.unwrap().total, 85);
    assert_eq!(
        (
            home.level,
            home.residents,
            home.resident_capacity,
            home.good_days
        ),
        (1, 10, 10, 29)
    );
    let upgrade = end_day(&mut service, 45);
    let home = inspect(&service, 12);
    assert_eq!(
        (
            home.level,
            home.residents,
            home.resident_capacity,
            home.good_days
        ),
        (2, 25, 25, 0)
    );
    assert!(upgrade
        .dirty_tiles
        .iter()
        .any(|t| t.index == 12 && t.level == 2));

    end_day(&mut service, 90);
    let budget = |power| SimCommand::SetBudget {
        power: Some(power),
        water: None,
    };
    dispatch(&mut service, budget(0));
    end_day(&mut service, 149);
    let stalled = inspect(&service, 12);
    assert_eq!(
        (stalled.powered, stalled.watered),
        (Some(false), Some(true))
    );
    assert_eq!(
        (stalled.residents, stalled.abandoned, stalled.bad_days),
        (50, false, 59)
    );
    let abandoned = end_day(&mut service, 150);
    assert!(abandoned
        .dirty_tiles
        .iter()
        .any(|t| t.index == 12 && t.flags & TILE_FLAG_ABANDONED != 0));
    assert_eq!(abandoned.hud.happiness_avg, None);
    let home = inspect(&service, 12);
    assert!(home.abandoned);
    assert_eq!(
        (
            home.level,
            home.residents,
            home.resident_capacity,
            home.bad_days
        ),
        (3, 0, 50, 0)
    );
    dispatch(&mut service, budget(100));
    end_day(&mut service, 164);
    assert_eq!(inspect(&service, 12).recover_days, 14);
    let recovered = end_day(&mut service, 165);
    let home = inspect(&service, 12);
    assert_eq!(
        (
            home.abandoned,
            home.level,
            home.residents,
            home.recover_days
        ),
        (false, 1, 10, 0)
    );
    assert_eq!(
        recovered.hud.happiness_avg,
        Some(home.satisfaction.unwrap().total)
    );
}

#[test]
fn businesses_keep_capacity_but_lose_active_jobs_on_outage() {
    let mut service = district(&[(2, ZoneKind::Commercial), (4, ZoneKind::Industrial)]);
    assert_eq!(end_day(&mut service, 16).hud.happiness_avg, None);
    dispatch(
        &mut service,
        SimCommand::SetBudget {
            power: None,
            water: Some(0),
        },
    );
    for (x, jobs) in [(2, 8), (4, 12)] {
        let b = inspect(&service, x);
        assert_eq!(
            (b.jobs, b.job_capacity, b.watered),
            (jobs, jobs, Some(true))
        );
    }
    service.advance_ticks(1).unwrap();
    for (x, jobs) in [(2, 8), (4, 12)] {
        let b = inspect(&service, x);
        assert_eq!((b.jobs, b.job_capacity, b.watered), (0, jobs, Some(false)));
        assert_eq!(b.satisfaction.unwrap().utilities, -10);
    }
}
