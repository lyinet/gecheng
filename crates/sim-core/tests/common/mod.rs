use sim_protocol::types::{SimCommand, TileCoord};

pub fn coal_plant(x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: "power_coal_s".into(),
        anchor: TileCoord { x, y },
        rotation: 0,
    }
}
