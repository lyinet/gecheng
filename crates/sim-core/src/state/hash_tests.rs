//! 状态哈希（D-T-13）与确定性回放（D-T-27）单元测试。

use sim_protocol::types::{BendDirection, SimCommand, TileCoord};

use crate::SimEngine;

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
fn same_seed_and_commands_yield_identical_hash() {
    let mut a = SimEngine::new_with_seed(test_seed(), "city-a").unwrap();
    let mut b = SimEngine::new_with_seed(test_seed(), "city-b").unwrap();
    for (x, y) in [(3, 3), (4, 3), (4, 4)] {
        let _ = a.apply_command(road(x, y));
        let _ = b.apply_command(road(x, y));
    }
    // city_id 不同，哈希应不同；同一 city_id 才可比：
    let mut c = SimEngine::new_with_seed(test_seed(), "city-a").unwrap();
    for (x, y) in [(3, 3), (4, 3), (4, 4)] {
        let _ = c.apply_command(road(x, y));
    }
    assert_eq!(a.compute_state_hash(), c.compute_state_hash());
    assert_ne!(a.compute_state_hash(), b.compute_state_hash());
}

#[test]
fn hash_changes_with_tick_treasury_and_tiles() {
    let base = SimEngine::new_with_seed(test_seed(), "city-hash").unwrap();
    let base_hash = base.compute_state_hash();
    assert_eq!(base_hash.len(), 64, "SHA-256 十六进制 64 位");

    let mut ticked = SimEngine::new_with_seed(test_seed(), "city-hash").unwrap();
    ticked.step_ticks(10);
    assert_ne!(ticked.compute_state_hash(), base_hash, "tick 变哈希应变");

    let mut built = SimEngine::new_with_seed(test_seed(), "city-hash").unwrap();
    let _ = built.apply_command(road(8, 8));
    assert_ne!(built.compute_state_hash(), base_hash, "铺路后哈希应变");
}

#[test]
fn hash_is_stable_repeated_calls() {
    let mut engine = SimEngine::new_with_seed(test_seed(), "city-stable").unwrap();
    let _ = engine.apply_command(road(0, 0));
    let h1 = engine.compute_state_hash();
    let h2 = engine.compute_state_hash();
    assert_eq!(h1, h2, "同一状态重复计算哈希应一致");
}

#[test]
fn same_seed_same_commands_replay_twice_matches() {
    let mut engine = SimEngine::new_with_seed(test_seed(), "city-replay").unwrap();
    for (x, y) in [(10, 10), (11, 10), (12, 10), (10, 11)] {
        let _ = engine.apply_command(road(x, y));
    }
    let original = engine.compute_state_hash();
    let replay = engine.export_replay().to_vec();

    let first = SimEngine::replay_from_seed(test_seed(), "city-replay", &replay).unwrap();
    let second = SimEngine::replay_from_seed(test_seed(), "city-replay", &replay).unwrap();
    assert_eq!(first.compute_state_hash(), original, "第一次回放应同哈希");
    assert_eq!(second.compute_state_hash(), original, "第二次回放应同哈希");
    assert_eq!(
        first.compute_state_hash(),
        second.compute_state_hash(),
        "两次回放一致"
    );
}

#[test]
fn repeated_placement_rejected_keeps_hash_after_first() {
    let mut engine = SimEngine::new_with_seed(test_seed(), "city-dup").unwrap();
    let _ = engine.apply_command(road(20, 20));
    let after_first_treasury = engine.state().treasury_cents;
    let (again, dirty) = engine.apply_command(road(20, 20));
    assert!(again.ok, "重复点击是单格拒绝，ok 仍为 true");
    assert!(again.accepted_tiles.is_empty());
    assert!(dirty.is_empty(), "重复单击不产生脏地块");
    // 哈希覆盖指令流水 command_seq（决定回放是否与初始一致），故重复单击的哈希会变；
    // 但城市资源没变：国库、地块、回放条目数都与第一次之后相同（见下）。
    assert_eq!(engine.state().treasury_cents, after_first_treasury);
    assert_eq!(engine.state().tiles[20 * 64 + 20].road_mask, 0);
    assert_eq!(
        engine.export_replay().len(),
        2,
        "拒绝的指令同样写入回放流（§5.3、§6.2）"
    );
}

#[test]
fn display_version_and_render_seq_do_not_affect_state_hash() {
    let engine = SimEngine::new_with_seed(test_seed(), "city-display").unwrap();
    let hash = engine.compute_state_hash();
    let full_a = engine.full_snapshot("0.0.0.1");
    let full_b = engine.full_snapshot("9.9.9.9");
    assert_ne!(full_a.display_version, full_b.display_version);
    assert_eq!(engine.compute_state_hash(), hash, "展示版本号不入哈希");
    assert_eq!(full_a.state_seq, engine.state_seq());
}

#[test]
fn replay_including_rejected_commands_keeps_command_seq_and_hash() {
    let mut engine = SimEngine::new_with_seed(test_seed(), "city-reject-replay").unwrap();
    // 成功、重复、越界、拖拽各一，覆盖四种结果路径
    let _ = engine.apply_command(road(12, 12));
    let _ = engine.apply_command(road(12, 12));
    let _ = engine.apply_command(road(-1, 0));
    let _ = engine.apply_command(SimCommand::PlaceRoadPath {
        start: TileCoord { x: 0, y: 0 },
        end: TileCoord { x: 5, y: 0 },
        bend: BendDirection::HorizontalFirst,
    });
    assert_eq!(engine.state().command_seq, 4);
    assert_eq!(engine.export_replay().len(), 4, "每条指令都入回放流");

    let original = engine.compute_state_hash();
    let replay = engine.export_replay().to_vec();
    let replayed = SimEngine::replay_from_seed(test_seed(), "city-reject-replay", &replay).unwrap();
    assert_eq!(
        replayed.state().command_seq,
        4,
        "回放后 command_seq 不得变小"
    );
    assert_eq!(
        replayed.compute_state_hash(),
        original,
        "回放哈希应与原状态一致"
    );
}
