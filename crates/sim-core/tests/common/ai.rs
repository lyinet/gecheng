//! AI 建筑集成测试共用的指令与存档断言。

use sim_core::{save, SimEngine};
use sim_protocol::types::{BendDirection, CommandResult, SimCommand, TileCoord};

pub fn at(x: i32, y: i32) -> TileCoord {
    TileCoord { x, y }
}

pub fn place(def_id: &str, x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: def_id.into(),
        anchor: at(x, y),
        rotation: 0,
    }
}

pub fn apply(city: &mut SimEngine, command: SimCommand) -> CommandResult {
    let (result, _) = city.apply_command(command);
    assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
    result
}

pub fn reject(city: &mut SimEngine, command: SimCommand) -> CommandResult {
    let before = city.state().clone();
    let (result, dirty) = city.apply_command(command);
    assert!(!result.ok && result.accepted_tiles.is_empty() && dirty.is_empty());
    assert_eq!(result.total_cost_cents, 0);
    assert_eq!(city.state().treasury_cents, before.treasury_cents);
    assert_eq!(city.state().tiles, before.tiles);
    assert_eq!(city.state().next_entity_id, before.next_entity_id);
    assert_eq!(city.state().built_seq, before.built_seq);
    assert_eq!(city.state().building_order, before.building_order);
    result
}

pub fn road(start: TileCoord, end: TileCoord) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start,
        end,
        bend: BendDirection::HorizontalFirst,
    }
}

pub fn save_bytes(city: &SimEngine) -> Vec<u8> {
    let metadata = save::SaveMetadata {
        city_name: city.state().city_name.clone(),
        updated_at: 1_800_000_000_000,
        display_version: "0.0.1.0".into(),
        map_preset: city.state().map_id.clone(),
    };
    save::encode_envelope(city, 1, &metadata).unwrap()
}
