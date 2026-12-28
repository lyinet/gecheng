use serde_json::{json, Value};
use sim_protocol::{
    BuildingInspection, IpcErrorCode, OverlayLayer, SatisfactionBreakdown, SimCommand, TileCoord,
    TileSnapshot, ENGINE_RULES_VERSION, MAX_SAFE_INT, SAVE_SCHEMA_VERSION, TILE_FLAG_ABANDONED,
    TILE_FLAG_NO_POWER,
};

#[test]
fn environment_layers_and_park_keep_their_wire_names() {
    assert_eq!((ENGINE_RULES_VERSION, SAVE_SCHEMA_VERSION), (5, 2));
    for (name, layer) in [
        ("pollution", OverlayLayer::Pollution),
        ("land_value", OverlayLayer::LandValue),
    ] {
        assert_eq!(
            serde_json::from_value::<OverlayLayer>(json!(name)).unwrap(),
            layer
        );
        assert_eq!(serde_json::to_value(layer).unwrap(), name);
    }
    assert!(serde_json::from_value::<OverlayLayer>(json!("landValue")).is_err());
    let park = json!({
        "type": "PlaceBuilding", "def_id": "park_small", "anchor": {"x": 3, "y": 0}, "rotation": 2
    });
    let command: SimCommand = serde_json::from_value(park.clone()).unwrap();
    assert_eq!(
        command,
        SimCommand::PlaceBuilding {
            def_id: "park_small".into(),
            anchor: TileCoord { x: 3, y: 0 },
            rotation: 2
        }
    );
    assert_eq!(serde_json::to_value(command).unwrap(), park);
}

#[test]
fn abandoned_bit_round_trips_alongside_a_power_outage_and_the_original_level() {
    let wire = json!({
        "index": 12, "terrain": "plain", "occupancy": "building", "zone": "residential",
        "def_id": "res_lv2", "level": 2, "building_id": 13, "is_anchor": true,
        "road_mask": 0, "flags": 18, "rotation": 0
    });
    let tile: TileSnapshot = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(TILE_FLAG_ABANDONED, 16);
    assert_eq!(tile.flags, TILE_FLAG_ABANDONED | TILE_FLAG_NO_POWER);
    assert_eq!(tile.level, 2);
    assert_eq!(serde_json::to_value(tile).unwrap(), wire);
}

fn inspection_wire() -> Value {
    json!({
        "city_epoch": 4, "state_seq": MAX_SAFE_INT, "index": 12, "building_id": MAX_SAFE_INT,
        "anchor_index": 12, "def_id": "res_lv2", "level": 2, "abandoned": false,
        "residents": 25, "resident_capacity": 25, "jobs": 0, "job_capacity": 0,
        "powered": true, "watered": false, "land_value": 21, "pollution": 59,
        "good_days": 0, "bad_days": 7, "recover_days": 0,
        "satisfaction": {
            "tax": -21, "utilities": -10, "pollution": -14, "employment": 10,
            "park": 16, "policy": 0, "total": 41
        }
    })
}

#[test]
fn inspection_keeps_six_signed_scores_and_explicit_nulls() {
    let mut wire = inspection_wire();
    let building: BuildingInspection = serde_json::from_value(wire.clone()).unwrap();
    building.validate_safe_integers().unwrap();
    assert_eq!(
        building.satisfaction,
        Some(SatisfactionBreakdown {
            tax: -21,
            utilities: -10,
            pollution: -14,
            employment: 10,
            park: 16,
            policy: 0,
            total: 41,
        })
    );
    assert_eq!(serde_json::to_value(building).unwrap(), wire);
    for key in ["powered", "watered", "satisfaction"] {
        wire[key] = Value::Null;
    }
    let pending: BuildingInspection = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(
        (pending.powered, pending.watered, pending.satisfaction),
        (None, None, None)
    );
    assert_eq!(serde_json::to_value(pending).unwrap(), wire);
    assert_eq!(
        serde_json::to_value(None::<BuildingInspection>).unwrap(),
        Value::Null
    );
}

#[test]
fn inspection_checks_both_js_integer_boundaries() {
    for key in ["state_seq", "building_id"] {
        let mut wire = inspection_wire();
        wire[key] = json!(MAX_SAFE_INT + 1);
        let building: BuildingInspection = serde_json::from_value(wire).unwrap();
        assert_eq!(
            building.validate_safe_integers().unwrap_err().code,
            IpcErrorCode::UnsafeIntegerRange
        );
    }
}
