//! 存档结构健壮性（V6、D-T-29、tech-architecture §9.5）。
//!
//! 0.0.0.1 还没有磁盘存档（0.0.6.0 上线），但 payload 解码、迁移框架与「不 panic、给结构化错误」
//! 从首版起就受测试约束。full 档门禁用 `cargo test save_corrupt` 过滤本文件。

use sim_core::save::{
    decode_state_payload, decode_state_payload_at_version, encode_state_payload, SaveError,
    SAVE_MAGIC, SAVE_SCHEMA_VERSION,
};
use sim_core::SimEngine;
use sim_protocol::types::{BendDirection, SimCommand, TileCoord};

fn payload() -> Vec<u8> {
    let mut engine = SimEngine::new_with_seed([4u8; 32], "city-corrupt").unwrap();
    let _ = engine.apply_command(SimCommand::PlaceRoadPath {
        start: TileCoord { x: 9, y: 9 },
        end: TileCoord { x: 9, y: 9 },
        bend: BendDirection::HorizontalFirst,
    });
    encode_state_payload(engine.state()).unwrap()
}

#[test]
fn save_corrupt_truncated_payload_is_structured_error() {
    let full = payload();
    for cut in [0usize, 1, 8, full.len() / 2, full.len() - 1] {
        let err = decode_state_payload(&full[..cut]).unwrap_err();
        assert!(
            matches!(err, SaveError::Serialization(_)),
            "截断 {cut} 字节应结构化失败而不是 panic"
        );
    }
}

#[test]
fn save_corrupt_bit_flip_never_panics() {
    let mut bytes = payload();
    // 翻转若干字节：要么解码成另一份状态（semantically 合法），要么结构化失败，绝不 panic
    for pos in [0usize, 5, bytes.len() / 3, bytes.len() - 2] {
        bytes[pos] ^= 0xFF;
        let _ = decode_state_payload(&bytes);
        bytes[pos] ^= 0xFF;
    }
}

#[test]
fn save_corrupt_future_version_is_structured_error() {
    let bytes = payload();
    let err = decode_state_payload_at_version(SAVE_SCHEMA_VERSION + 7, &bytes).unwrap_err();
    assert_eq!(
        err,
        SaveError::UnsupportedFutureVersion {
            found: SAVE_SCHEMA_VERSION + 7,
            current: SAVE_SCHEMA_VERSION,
        }
    );
}

#[test]
fn save_corrupt_legacy_version_without_migration_is_refused() {
    let bytes = payload();
    let err = decode_state_payload_at_version(0, &bytes).unwrap_err();
    assert_eq!(
        err,
        SaveError::LegacyBetaSave {
            found: 0,
            current: SAVE_SCHEMA_VERSION,
        }
    );
}

#[test]
fn save_magic_matches_protocol_constant() {
    assert_eq!(&SAVE_MAGIC, b"GECHENG\0");
}
