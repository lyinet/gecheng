use serde_json::json;
use sim_protocol::{
    encode_overlay, IpcErrorCode, OverlayLayer, TileInspection, MAX_SAFE_INT, TILE_COUNT,
    WATER_OVERLAY_NONE, WATER_OVERLAY_SOURCE, WATER_OVERLAY_UNWATERED, WATER_OVERLAY_WATERED,
};

#[test]
fn water_layer_roundtrips_with_the_shared_little_endian_header() {
    assert_eq!(serde_json::to_value(OverlayLayer::Water).unwrap(), "water");
    assert_eq!(
        serde_json::from_value::<OverlayLayer>(json!("water")).unwrap(),
        OverlayLayer::Water
    );
    let mut cells = [WATER_OVERLAY_NONE; TILE_COUNT];
    cells[1] = WATER_OVERLAY_UNWATERED;
    cells[64] = WATER_OVERLAY_WATERED;
    cells[4095] = WATER_OVERLAY_SOURCE;
    let bytes = encode_overlay(0x04030201, 0x0c0b0a0908070605, &cells);
    assert_eq!(bytes.len(), 4108);
    assert_eq!(&bytes[..12], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert_eq!(
        [bytes[12], bytes[13], bytes[76], bytes[4107]],
        [0, 64, 192, 255]
    );
}

#[test]
fn water_inspection_roundtrips_and_rejects_unsafe_building_ids() {
    let mut wire = json!({
        "city_epoch": 7, "state_seq": MAX_SAFE_INT, "index": 65, "power": null,
        "water": {
            "component_id": 64, "supply": 0, "demand": 2, "allocated": 0,
            "has_outage": true, "is_island_outage": true,
            "building": {
                "building_id": MAX_SAFE_INT, "anchor_index": 65, "is_source": false,
                "watered": false, "is_unwatered_load": true
            }
        }
    });
    let tile: TileInspection = serde_json::from_value(wire.clone()).unwrap();
    tile.validate_safe_integers().unwrap();
    assert_eq!(serde_json::to_value(tile).unwrap(), wire);
    wire["water"]["building"]["building_id"] = json!(MAX_SAFE_INT + 1);
    let invalid: TileInspection = serde_json::from_value(wire).unwrap();
    assert_eq!(
        invalid.validate_safe_integers().unwrap_err().code,
        IpcErrorCode::UnsafeIntegerRange
    );
}
