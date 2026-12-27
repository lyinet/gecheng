use serde_json::json;
use sim_protocol::{
    encode_overlay, IpcErrorCode, OverlayLayer, TileInspection, MAX_SAFE_INT, TILE_COUNT,
};

#[test]
fn power_overlay_is_a_little_endian_header_and_one_byte_per_tile() {
    assert_eq!(serde_json::to_value(OverlayLayer::Power).unwrap(), "power");
    let mut tiles = [0; TILE_COUNT];
    tiles[0] = 255;
    tiles[4095] = 64;
    let bytes = encode_overlay(0x04030201, 0x0c0b0a0908070605, &tiles);
    assert_eq!(bytes.len(), 4108);
    assert_eq!(&bytes[..12], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert_eq!(&bytes[12..], &tiles);
}

#[test]
fn inspection_roundtrips_nulls_and_checks_both_js_integers() {
    let mut wire = json!({
        "city_epoch": 1, "state_seq": MAX_SAFE_INT, "index": 65, "power": null, "water": null
    });
    let empty: TileInspection = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(empty.power, None);
    assert_eq!(serde_json::to_value(&empty).unwrap(), wire);
    wire["power"] = json!({
        "component_id": 64, "supply": 0, "demand": 2, "allocated": 0,
        "has_outage": true, "is_island_outage": true,
        "building": {
            "building_id": MAX_SAFE_INT, "anchor_index": 65, "is_source": false,
            "powered": false, "is_unpowered_load": true
        }
    });
    let mut inspection: TileInspection = serde_json::from_value(wire.clone()).unwrap();
    inspection.validate_safe_integers().unwrap();
    assert_eq!(serde_json::to_value(&inspection).unwrap(), wire);
    inspection.state_seq += 1;
    assert_eq!(
        inspection.validate_safe_integers().unwrap_err().code,
        IpcErrorCode::UnsafeIntegerRange
    );
    inspection.state_seq = 1;
    inspection
        .power
        .as_mut()
        .unwrap()
        .building
        .as_mut()
        .unwrap()
        .building_id += 1;
    assert_eq!(
        inspection.validate_safe_integers().unwrap_err().code,
        IpcErrorCode::UnsafeIntegerRange
    );
}
