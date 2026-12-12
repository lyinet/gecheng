//! 内存序列化往返（D-T-29）与状态恢复（D-T-03）单元测试。

use sim_protocol::types::{BendDirection, SimCommand, SimSpeed, TileCoord};

use crate::{map, SimEngine, SimState, INITIAL_TREASURY_CENTS};

fn test_seed() -> [u8; 32] {
    [7u8; 32]
}

fn road(x: i32, y: i32) -> SimCommand {
    SimCommand::PlaceRoadPath {
        start: TileCoord { x, y },
        end: TileCoord { x, y },
        bend: BendDirection::HorizontalFirst,
    }
}

#[test]
fn fresh_city_has_initial_treasury_and_start_date() {
    let engine = SimEngine::new_with_seed(test_seed(), "city-fresh").unwrap();
    let hud = engine.hud_snapshot();
    assert_eq!(hud.treasury_cents, INITIAL_TREASURY_CENTS);
    assert_eq!((hud.year, hud.month, hud.day), (1, 1, 1));
    assert_eq!(hud.tick, 0);
    assert_eq!(hud.speed, SimSpeed::Paused);
    assert_eq!(engine.state().tiles.len(), map::COUNT);
}

#[test]
fn serialization_roundtrip_preserves_state_hash() {
    let mut engine = SimEngine::new_with_seed(test_seed(), "city-roundtrip").unwrap();
    for (x, y) in [(5, 5), (6, 5), (6, 6), (40, 40), (63, 63)] {
        let (result, _) = engine.apply_command(road(x, y));
        assert!(result.ok, "合法铺路应 ok：{x},{y}");
        assert_eq!(result.accepted_tiles.len(), 1, "应接受 1 格：{x},{y}");
    }
    let original_hash = engine.compute_state_hash();

    let encoded = serde_json::to_vec(engine.state()).expect("序列化状态失败");
    let decoded: SimState = serde_json::from_slice(&encoded).expect("反序列化状态失败");
    let restored = SimEngine::from_state(decoded).expect("从状态恢复引擎失败");
    assert_eq!(restored.compute_state_hash(), original_hash);

    // 恢复后渲染纪元前进、state_seq 归零，前端据此拉全量（D-T-03）
    assert_eq!(restored.state_seq(), 0);
    assert!(restored.city_epoch() > engine.city_epoch());
}

#[test]
fn from_state_rejects_wrong_tile_count() {
    let engine = SimEngine::new_with_seed(test_seed(), "city-bad").unwrap();
    let mut broken = engine.state().clone();
    broken.tiles.pop();
    assert!(SimEngine::from_state(broken).is_err(), "地块数不合法应报错");
}

#[test]
fn from_state_restores_command_seq_and_continues_replay_log() {
    let mut engine = SimEngine::new_with_seed(test_seed(), "city-continue").unwrap();
    for (x, y) in [(1, 1), (2, 1), (3, 1)] {
        let _ = engine.apply_command(road(x, y));
    }
    assert_eq!(engine.state().command_seq, 3);
    let restored_state = engine.state().clone();
    let mut restored = SimEngine::from_state(restored_state).unwrap();
    assert_eq!(restored.export_replay().len(), 3);

    // 读档后继续操作：command_seq 从 3 续到 4，回放流不丢条
    let (result, _) = restored.apply_command(road(4, 1));
    assert_eq!(result.command_id, 4);
    assert_eq!(restored.export_replay().len(), 4);
}

#[test]
fn step_ticks_advances_calendar_via_clock_module() {
    let mut engine = SimEngine::new_with_seed(test_seed(), "city-clock").unwrap();
    engine.step_ticks(300);
    let hud = engine.hud_snapshot();
    assert_eq!(hud.tick, 300);
    assert_eq!((hud.year, hud.month, hud.day), (1, 2, 1));
}
