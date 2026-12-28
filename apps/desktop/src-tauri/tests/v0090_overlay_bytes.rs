//! v0.0.9.0-1：四张热力图均通过固定长度的原始字节包传输。

use gecheng_desktop_lib::service::{SimService, DEFAULT_CITY_SEED};
use sim_protocol::{
    BendDirection::HorizontalFirst, OverlayLayer, SimCommand, TileCoord, ZoneKind, TILE_COUNT,
};

const OVERLAY_BYTES: usize = 12 + TILE_COUNT;

fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

fn dispatch(service: &mut SimService, command: SimCommand) {
    let outcome = service.dispatch(command).unwrap();
    assert!(
        outcome.result.ok && outcome.result.rejected_tiles.is_empty(),
        "{:?}",
        outcome.result
    );
}

fn powered_and_watered_city() -> SimService {
    let mut service = SimService::new(DEFAULT_CITY_SEED, "overlay-bytes").unwrap();
    dispatch(
        &mut service,
        SimCommand::PlaceBuilding {
            def_id: "power_coal_s".into(),
            anchor: at(0, 0),
            rotation: 0,
        },
    );
    for (start, end) in [(at(2, 1), at(2, 1)), (at(4, 1), at(6, 1))] {
        dispatch(
            &mut service,
            SimCommand::PlaceRoadPath {
                start,
                end,
                bend: HorizontalFirst,
            },
        );
    }
    dispatch(
        &mut service,
        SimCommand::PlacePowerLinePath {
            start: at(3, 1),
            end: at(3, 1),
            bend: HorizontalFirst,
        },
    );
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
    service.advance_ticks(152).unwrap();
    service
}

fn assert_header(bytes: &[u8], service: &SimService) {
    assert_eq!(bytes.len(), OVERLAY_BYTES);
    assert_eq!(&bytes[..4], &service.engine().city_epoch().to_le_bytes());
    assert_eq!(&bytes[4..12], &service.engine().state_seq().to_le_bytes());
}

#[test]
fn all_overlay_layers_are_raw_4108_byte_packets_with_stable_headers() {
    let empty = SimService::new(DEFAULT_CITY_SEED, "empty-overlay").unwrap();
    for layer in [OverlayLayer::Power, OverlayLayer::Water] {
        let bytes = empty.get_overlay(layer).unwrap();
        assert_header(&bytes, &empty);
        assert!(bytes[12..].iter().all(|&value| value == 0));
    }

    let service = powered_and_watered_city();
    let snapshot = service.full_snapshot("test").unwrap();
    let state_seq = service.engine().state_seq();
    let overlay_rev = service.engine().overlay_rev();
    let state_hash = service.engine().compute_state_hash();

    for layer in [
        OverlayLayer::Power,
        OverlayLayer::Water,
        OverlayLayer::Pollution,
        OverlayLayer::LandValue,
    ] {
        let bytes = service.get_overlay(layer).unwrap();
        assert_header(&bytes, &service);
        assert_eq!(
            u32::from_le_bytes(bytes[..4].try_into().unwrap()),
            snapshot.city_epoch
        );
        assert_eq!(
            u64::from_le_bytes(bytes[4..12].try_into().unwrap()),
            snapshot.state_seq
        );
        assert_eq!(bytes, service.get_overlay(layer).unwrap());
    }

    let power = service.get_overlay(OverlayLayer::Power).unwrap();
    let water = service.get_overlay(OverlayLayer::Water).unwrap();
    assert_eq!(&power[12..][..4], &[255, 255, 0, 0]);
    assert_eq!(power[12 + 5], 192);
    assert_eq!(power[12 + 6], 192);
    assert_eq!(water[12 + 2 * 64 + 6], 255);
    assert_eq!(water[12 + 5], 192);
    assert_eq!(water[12 + 6], 192);

    for (layer, values) in [
        (
            OverlayLayer::Pollution,
            (0..TILE_COUNT)
                .map(|index| service.engine().pollution_at(index as u16).unwrap())
                .collect::<Vec<_>>(),
        ),
        (
            OverlayLayer::LandValue,
            (0..TILE_COUNT)
                .map(|index| service.engine().land_value_at(index as u16).unwrap())
                .collect::<Vec<_>>(),
        ),
    ] {
        let bytes = service.get_overlay(layer).unwrap();
        let cells = &bytes[12..];
        for (index, &value) in values.iter().enumerate() {
            let expected = (u16::from(value.min(100)) * 255 / 100) as u8;
            assert_eq!(cells[index], expected, "layer {layer:?}, index {index}");
        }
        assert_eq!(cells[0], (u16::from(values[0].min(100)) * 255 / 100) as u8);
        assert_eq!(
            cells[TILE_COUNT - 1],
            (u16::from(values[TILE_COUNT - 1].min(100)) * 255 / 100) as u8
        );
        let nonzero = values
            .iter()
            .position(|&value| value > 0)
            .expect("prepared city should contain a non-zero environment value");
        assert!(cells[nonzero] > 0);
    }

    assert_eq!(service.engine().state_seq(), state_seq);
    assert_eq!(service.engine().overlay_rev(), overlay_rev);
    assert_eq!(service.engine().compute_state_hash(), state_hash);
}

#[test]
fn connected_users_without_capacity_are_encoded_as_64() {
    let mut service = powered_and_watered_city();
    dispatch(
        &mut service,
        SimCommand::SetBudget {
            power: Some(0),
            water: None,
        },
    );
    service.advance_ticks(1).unwrap().unwrap();

    let power = service.get_overlay(OverlayLayer::Power).unwrap();
    assert_eq!(power[12 + 5], 64);
    assert_eq!(power[12 + 6], 64);
    assert!(power[12..].contains(&0));
    assert!(power[12..].contains(&64));
    assert!(power[12..].contains(&255));

    let water = service.get_overlay(OverlayLayer::Water).unwrap();
    assert_eq!(water[12 + 5], 192);
    assert_eq!(water[12 + 6], 192);
    assert!(water[12..].contains(&255));
}

#[test]
fn preset_city_replacement_updates_all_overlay_epochs() {
    let mut service = SimService::new(DEFAULT_CITY_SEED, "preset-overlay").unwrap();
    dispatch(
        &mut service,
        SimCommand::SetTaxRates {
            r: Some(10),
            c: None,
            i: None,
        },
    );
    let old_epoch = service.engine().city_epoch();
    let outcome = service
        .new_city("滨海热力城", "coastal_plain", "0.0.1.0")
        .unwrap();
    let snapshot = &outcome.response.snapshot;
    assert_eq!(snapshot.map_id, "coastal_plain");
    assert_eq!(snapshot.city_epoch, old_epoch.wrapping_add(1));
    assert_eq!(snapshot.state_seq, 0);

    for layer in [
        OverlayLayer::Power,
        OverlayLayer::Water,
        OverlayLayer::Pollution,
        OverlayLayer::LandValue,
    ] {
        let bytes = service.get_overlay(layer).unwrap();
        assert_header(&bytes, &service);
        assert_eq!(
            u32::from_le_bytes(bytes[..4].try_into().unwrap()),
            snapshot.city_epoch
        );
        assert_eq!(
            u64::from_le_bytes(bytes[4..12].try_into().unwrap()),
            snapshot.state_seq
        );
    }
}
