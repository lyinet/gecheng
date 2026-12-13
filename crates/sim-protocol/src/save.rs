use serde::{Deserialize, Serialize};
use thiserror::Error;

/// `.simsave` 固定魔数（tech-architecture §9.1）
pub const SAVE_MAGIC: [u8; 8] = *b"GECHENG\0";
/// 当前存档结构版本（V6，首版为 1，与展示版本号相互独立）
pub const SAVE_SCHEMA_VERSION: u32 = 1;
/// 当前模拟内核规则版本（tech-architecture §6.3，§9.1）
/// v0.0.1.0 由 1 升至 2（D-T-48）：本版关 E1 并引入 RCI 需求、岗位与商业/工业税，模拟规则实质变化；
/// 此后每次修改模拟规则即加 1。本版无磁盘存档（0.0.6.0 才上线），无拒读旧档影响。
pub const ENGINE_RULES_VERSION: u32 = 2;
/// 未压缩 payload 体积上限：32 MiB（tech-architecture §9.5）
pub const MAX_SAVE_PAYLOAD_BYTES: usize = 32 * 1024 * 1024;

/// 存档 Envelope 头部结构（tech-architecture §9.1）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveEnvelopeHeader {
    pub magic: [u8; 8],
    pub schema_version: u32,
    pub engine_rules_version: u32,
    pub game_data_hash: String,
    pub city_id: String,
    pub revision: u64,
    pub payload_len: u64,
    pub checksum: String,
}

/// 存档读写与迁移错误（tech-architecture §9.4，§9.5）
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SaveError {
    #[error("存档体积超限：{size} 字节（上限 {max} 字节）")]
    PayloadTooLarge { size: usize, max: usize },
    #[error("存档魔数无效")]
    InvalidMagic,
    #[error("存档 payload 长度不匹配：声明 {declared}，实际 {actual}")]
    PayloadLengthMismatch { declared: u64, actual: usize },
    #[error("存档校验和不匹配")]
    ChecksumMismatch,
    #[error("存档来自旧测试版，无法读取（schemaVersion={found}，当前={current}）")]
    LegacyBetaSave { found: u32, current: u32 },
    #[error("不支持更高版本的存档（schemaVersion={found}，当前={current}）")]
    UnsupportedFutureVersion { found: u32, current: u32 },
    #[error("存档来自旧测试版，无法读取（规则版本或数值表哈希不一致）")]
    IncompatibleRulesOrData,
    #[error("存档结构校验失败：{0}")]
    InvalidStructure(String),
    #[error("存档序列化/反序列化失败：{0}")]
    Serialization(String),
    #[error("存档迁移失败（v{from} -> v{to}）：{reason}")]
    MigrationFailed { from: u32, to: u32, reason: String },
}

/// 单步存档迁移函数：`v(n) -> v(n + 1)`
pub type MigrationFn = fn(serde_json::Value) -> Result<serde_json::Value, SaveError>;

/// 单步存档迁移定义
#[derive(Debug, Clone, Copy)]
pub struct MigrationStep {
    pub from_version: u32,
    pub to_version: u32,
    pub migrate: MigrationFn,
}

/// 存档迁移链：v(n) -> v(n + 1)
/// 首版（0.0.0.1，`SAVE_SCHEMA_VERSION = 1`）迁移链为空（V6、D-T-29）。
/// 自 0.1.0.0 起，每次升级 `SAVE_SCHEMA_VERSION` 必须在此追加对应迁移步。
pub const MIGRATIONS: &[MigrationStep] = &[];

/// 按迁移链将 payload 从 `from_version` 顺序升级到 `SAVE_SCHEMA_VERSION`
pub fn migrate_payload(
    from_version: u32,
    payload: serde_json::Value,
) -> Result<serde_json::Value, SaveError> {
    if from_version > SAVE_SCHEMA_VERSION {
        return Err(SaveError::UnsupportedFutureVersion {
            found: from_version,
            current: SAVE_SCHEMA_VERSION,
        });
    }
    if from_version == SAVE_SCHEMA_VERSION {
        return Ok(payload);
    }

    let mut current_version = from_version;
    let mut current_payload = payload;
    while current_version < SAVE_SCHEMA_VERSION {
        let Some(step) = MIGRATIONS
            .iter()
            .find(|s| s.from_version == current_version && s.to_version == current_version + 1)
        else {
            return Err(SaveError::LegacyBetaSave {
                found: from_version,
                current: SAVE_SCHEMA_VERSION,
            });
        };
        current_payload = (step.migrate)(current_payload)?;
        current_version = step.to_version;
    }

    Ok(current_payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_version_and_empty_migrations_in_v0_0_0_1() {
        assert_eq!(SAVE_SCHEMA_VERSION, 1);
        assert!(MIGRATIONS.is_empty());
    }

    #[test]
    fn migrate_same_version_is_noop() {
        let input = serde_json::json!({ "tick": 0 });
        let out = migrate_payload(SAVE_SCHEMA_VERSION, input.clone()).expect("同版本应原样返回");
        assert_eq!(out, input);
    }

    #[test]
    fn migrate_future_version_returns_structured_error() {
        let err = migrate_payload(SAVE_SCHEMA_VERSION + 1, serde_json::json!({}))
            .expect_err("高版本应返回 UnsupportedFutureVersion");
        assert_eq!(
            err,
            SaveError::UnsupportedFutureVersion {
                found: SAVE_SCHEMA_VERSION + 1,
                current: SAVE_SCHEMA_VERSION,
            }
        );
    }

    #[test]
    fn migrate_legacy_version_without_step_returns_legacy_error() {
        let err = migrate_payload(0, serde_json::json!({}))
            .expect_err("缺少迁移步的旧版本应返回 LegacyBetaSave");
        assert_eq!(
            err,
            SaveError::LegacyBetaSave {
                found: 0,
                current: SAVE_SCHEMA_VERSION,
            }
        );
    }
}
