//! 存档边界（V6，tech-architecture §9.4 / §9.5，D-T-29）。
//!
//! 0.0.0.1 只做与存档结构相关的两件事：
//! 1. 重导出 `sim-protocol::save` 的 `SAVE_SCHEMA_VERSION = 1`、`ENGINE_RULES_VERSION` 与迁移链；
//! 2. 提供「状态 ⇄ payload」的规范化 JSON 编解码，供 `cargo test` 的往返用例与 0.0.6.0 的磁盘存档复用。
//!
//! 写磁盘（Envelope、checksum、原子提交）在 0.0.6.0 上线（tech-architecture §9）。本版只保证：
//! 序列化器里根本没有 Key、配额、`city_epoch`、`state_seq` 字段；反序列化遇到结构不合法给结构化错误，不 panic。

pub use sim_protocol::save::{
    migrate_payload, SaveError, ENGINE_RULES_VERSION, MIGRATIONS, SAVE_MAGIC, SAVE_SCHEMA_VERSION,
};

use crate::SimState;

/// 把核心状态编码为规范化 JSON payload（字段顺序由 `SimState` 派生顺序固定，无 Map）。
pub fn encode_state_payload(state: &SimState) -> Result<Vec<u8>, SaveError> {
    serde_json::to_vec(state).map_err(|e| SaveError::Serialization(e.to_string()))
}

/// 从规范化 JSON payload 解码核心状态。
pub fn decode_state_payload(payload: &[u8]) -> Result<SimState, SaveError> {
    serde_json::from_slice(payload).map_err(|e| SaveError::Serialization(e.to_string()))
}

/// 按当前 `SAVE_SCHEMA_VERSION` 解码：低版本走迁移链，高版本返回 `UnsupportedFutureVersion`。
pub fn decode_state_payload_at_version(
    schema_version: u32,
    payload: &[u8],
) -> Result<SimState, SaveError> {
    let value: serde_json::Value =
        serde_json::from_slice(payload).map_err(|e| SaveError::Serialization(e.to_string()))?;
    let migrated = migrate_payload(schema_version, value)?;
    serde_json::from_value(migrated).map_err(|e| SaveError::Serialization(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_protocol::types::{BendDirection, SimCommand, TileCoord};

    fn seed() -> [u8; 32] {
        [3u8; 32]
    }

    #[test]
    fn state_payload_roundtrip_keeps_hash() {
        let mut engine = crate::SimEngine::new_with_seed(seed(), "city-save").unwrap();
        let _ = engine.apply_command(SimCommand::PlaceRoadPath {
            start: TileCoord { x: 7, y: 7 },
            end: TileCoord { x: 7, y: 7 },
            bend: BendDirection::HorizontalFirst,
        });
        let hash = engine.compute_state_hash();
        let payload = encode_state_payload(engine.state()).unwrap();
        let decoded = decode_state_payload(&payload).unwrap();
        let restored = crate::SimEngine::from_state(decoded).unwrap();
        assert_eq!(restored.compute_state_hash(), hash);
    }

    #[test]
    fn payload_has_no_secret_or_render_seq_fields() {
        let engine = crate::SimEngine::new_with_seed(seed(), "city-scan").unwrap();
        let payload = String::from_utf8(encode_state_payload(engine.state()).unwrap()).unwrap();
        for forbidden in [
            "api_key",
            "apiKey",
            "ai_secrets",
            "sk-",
            "quota",
            "city_epoch",
            "state_seq",
        ] {
            assert!(!payload.contains(forbidden), "状态载荷不得出现 {forbidden}");
        }
    }

    #[test]
    fn decode_at_current_and_future_versions() {
        let engine = crate::SimEngine::new_with_seed(seed(), "city-ver").unwrap();
        let payload = encode_state_payload(engine.state()).unwrap();
        // 当前版本：直接解码
        assert!(decode_state_payload_at_version(SAVE_SCHEMA_VERSION, &payload).is_ok());
        // 高版本：结构化拒绝，不 panic
        assert_eq!(
            decode_state_payload_at_version(SAVE_SCHEMA_VERSION + 1, &payload).unwrap_err(),
            SaveError::UnsupportedFutureVersion {
                found: SAVE_SCHEMA_VERSION + 1,
                current: SAVE_SCHEMA_VERSION,
            }
        );
        // 低版本无迁移步：按旧测试版拒读
        assert_eq!(
            decode_state_payload_at_version(0, &payload).unwrap_err(),
            SaveError::LegacyBetaSave {
                found: 0,
                current: SAVE_SCHEMA_VERSION,
            }
        );
    }

    #[test]
    fn decode_garbage_is_structured_error_not_panic() {
        let err = decode_state_payload(b"not-json").unwrap_err();
        assert!(matches!(err, SaveError::Serialization(_)));
        let truncated = decode_state_payload(b"{\"city_id\":\"x\"").unwrap_err();
        assert!(matches!(truncated, SaveError::Serialization(_)));
    }
}
