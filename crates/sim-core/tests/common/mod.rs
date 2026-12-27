use sim_protocol::types::{SimCommand, TileCoord};

pub fn coal_plant(x: i32, y: i32) -> SimCommand {
    facility("power_coal_s", x, y)
}

#[allow(dead_code, reason = "各集成测试独立编译，部分用例仅复用电站指令")]
pub fn water_tower(x: i32, y: i32) -> SimCommand {
    facility("water_tower_s", x, y)
}

fn facility(def_id: &str, x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceBuilding {
        def_id: def_id.into(),
        anchor: TileCoord { x, y },
        rotation: 0,
    }
}
