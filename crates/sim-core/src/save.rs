//! 存档边界（V6、D-T-36）。内核负责内存封装和校验，磁盘提交由壳层负责。

mod envelope;
mod validation;

pub use envelope::{decode_envelope, decode_envelope_with_rules, encode_envelope, DecodedSave};
pub use sim_protocol::save::{
    migrate_payload, SaveEnvelopeHeader, SaveError, SaveMetadata, ENGINE_RULES_VERSION,
    MAX_SAVE_PAYLOAD_BYTES, MIGRATIONS, SAVE_CITY_ID_BYTES, SAVE_HEADER_LEN, SAVE_MAGIC,
    SAVE_SCHEMA_VERSION,
};
pub(crate) use validation::validate_network;

use crate::SimState;

fn check_schema_version(found: u32) -> Result<(), SaveError> {
    let current = SAVE_SCHEMA_VERSION;
    match found.cmp(&current) {
        std::cmp::Ordering::Less => Err(SaveError::LegacyBetaSave { found, current }),
        std::cmp::Ordering::Greater => Err(SaveError::UnsupportedFutureVersion { found, current }),
        std::cmp::Ordering::Equal => Ok(()),
    }
}

/// V6：解码载荷前核对存档头与实际加载的游戏数据。0.1.0.0 前三项版本必须全等。
pub fn validate_save_header(
    header: &SaveEnvelopeHeader,
    game_data_hash: &str,
) -> Result<(), SaveError> {
    if header.magic != SAVE_MAGIC {
        return Err(SaveError::InvalidMagic);
    }
    check_schema_version(header.schema_version)?;
    if header.engine_rules_version != ENGINE_RULES_VERSION
        || header.game_data_hash != game_data_hash
    {
        return Err(SaveError::IncompatibleRulesOrData);
    }
    Ok(())
}

fn check_size(size: usize) -> Result<(), SaveError> {
    if size > MAX_SAVE_PAYLOAD_BYTES {
        return Err(SaveError::PayloadTooLarge {
            size,
            max: MAX_SAVE_PAYLOAD_BYTES,
        });
    }
    Ok(())
}

pub(crate) fn check_text(text: &str) -> Result<(), SaveError> {
    // §10.1 仅放行 "template_id":"jobs_quota"，历史和回放共用此检查。
    // 同时核对键的起点，避免把其他键中转义引号后的后缀当成 template_id。
    for (index, word) in text.match_indices("quota") {
        let is_template = text[..index]
            .strip_suffix(r#""template_id":"jobs_"#)
            .is_some_and(|prefix| {
                let prefix = prefix.trim_end();
                prefix.is_empty() || prefix.ends_with(['{', ','])
            });
        if !is_template || !text[index + word.len()..].starts_with('"') {
            return Err(SaveError::InvalidStructure("存档包含禁止内容 quota".into()));
        }
    }
    for forbidden in [
        "api_key",
        "apiKey",
        "ai_secrets",
        "sk-",
        "city_epoch",
        "state_seq",
    ] {
        if text.contains(forbidden) {
            return Err(SaveError::InvalidStructure("存档包含禁止内容".into()));
        }
    }
    Ok(())
}

fn sized_json(value: &impl serde::Serialize) -> Result<String, SaveError> {
    let json = serde_json::to_string(value).map_err(|e| SaveError::Serialization(e.to_string()))?;
    check_size(json.len())?;
    Ok(json)
}

fn json_bytes(value: &impl serde::Serialize) -> Result<Vec<u8>, SaveError> {
    let json = sized_json(value)?;
    check_text(&json)?;
    Ok(json.into_bytes())
}

/// D-T-29 内存往返用的原始状态（含会话回放，保留旧测试夹具的稀疏字段）。
/// 手动存档必须用 encode_envelope，它排除回放且保留上次 K3 的发布输入。
pub fn encode_state_payload(state: &SimState) -> Result<Vec<u8>, SaveError> {
    json_bytes(state)
}

/// 从规范化 JSON payload 解码核心状态。
pub fn decode_state_payload(payload: &[u8]) -> Result<SimState, SaveError> {
    check_size(payload.len())?;
    let text = std::str::from_utf8(payload).map_err(|e| SaveError::Serialization(e.to_string()))?;
    check_text(text)?;
    let state: SimState =
        serde_json::from_str(text).map_err(|e| SaveError::Serialization(e.to_string()))?;
    state
        .validate_basics()
        .map_err(SaveError::InvalidStructure)?;
    Ok(state)
}

/// 旧内存夹具的版本校验入口，不用于读取 .simsave。完整文件由 decode_envelope 校验。
pub fn decode_state_payload_with_header(
    header: &SaveEnvelopeHeader,
    game_data_hash: &str,
    payload: &[u8],
) -> Result<SimState, SaveError> {
    validate_save_header(header, game_data_hash)?;
    decode_state_payload(payload)
}

/// 无 Envelope 的内存载荷入口，先校验结构版本再解析。
pub fn decode_state_payload_at_version(
    schema_version: u32,
    payload: &[u8],
) -> Result<SimState, SaveError> {
    check_schema_version(schema_version)?;
    decode_state_payload(payload)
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
    fn beta_header_requires_current_schema_rules_and_data() {
        let city = crate::SimEngine::new_from_seed(seed()).unwrap();
        let hash = &city.game_data().game_data_hash;
        let mut header = SaveEnvelopeHeader {
            magic: SAVE_MAGIC,
            schema_version: SAVE_SCHEMA_VERSION,
            engine_rules_version: ENGINE_RULES_VERSION,
            game_data_hash: hash.clone(),
            city_id: city.state().city_id.clone(),
            revision: 1,
            payload_len: 0,
            checksum: String::new(),
        };
        assert_eq!(validate_save_header(&header, hash), Ok(()));
        assert_eq!(
            validate_save_header(&header, "other"),
            Err(SaveError::IncompatibleRulesOrData)
        );
        header.engine_rules_version = 4;
        assert_eq!(
            decode_state_payload_with_header(&header, hash, b"").unwrap_err(),
            SaveError::IncompatibleRulesOrData
        );
        header.engine_rules_version = ENGINE_RULES_VERSION;
        header.schema_version = 1;
        assert_eq!(
            validate_save_header(&header, hash),
            Err(SaveError::LegacyBetaSave {
                found: 1,
                current: SAVE_SCHEMA_VERSION
            })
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
