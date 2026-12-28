//! P0-19：通过真实目录提交，再由新仓库读回并恢复模拟。

#[path = "save/latency.rs"]
mod latency;
#[path = "save/corrupt.rs"]
mod save_corrupt;

use std::{fs, io::Read, path::PathBuf};

use gecheng_desktop_lib::save_repository::{
    scan_forbidden_keys, LocalSaveRepository, SaveRepoError, SaveRepository, DEFAULT_SLOT,
};
use sha2::{Digest, Sha256};
use sim_core::{
    save::{
        encode_envelope, SaveError, SaveMetadata, ENGINE_RULES_VERSION, MAX_SAVE_PAYLOAD_BYTES,
        SAVE_HEADER_LEN, SAVE_SCHEMA_VERSION,
    },
    SimEngine,
};
use sim_protocol::{BendDirection, SimCommand, TileCoord, ZoneKind};

const SLOT_FILE: &str = "slot-1.simsave";

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gecheng-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn repo(&self) -> LocalSaveRepository {
        LocalSaveRepository::new(&self.0)
    }

    fn assert_only_slot(&self) {
        let files: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files, [self.0.join(SLOT_FILE)]);
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn metadata() -> SaveMetadata {
    SaveMetadata {
        city_name: "滨水新城".into(),
        updated_at: 1_800_000_000_000,
        display_version: "0.0.6.0".into(),
        map_preset: "plain".into(),
    }
}

fn city() -> SimEngine {
    SimEngine::new_with_seed([6; 32], "city-6").unwrap()
}

#[test]
fn disk_round_trip_restores_engine_and_resumes_simulation() {
    let dir = TestDir::new("round-trip");
    let root = dir.0.join("saves");
    let mut city = city();
    for command in [
        SimCommand::PlaceRoadPath {
            start: TileCoord { x: 3, y: 4 },
            end: TileCoord { x: 20, y: 4 },
            bend: BendDirection::HorizontalFirst,
        },
        SimCommand::PlaceZoneRect {
            zone: ZoneKind::Residential,
            start: TileCoord { x: 3, y: 5 },
            end: TileCoord { x: 20, y: 5 },
        },
        SimCommand::SetTaxRates {
            r: Some(7),
            c: None,
            i: None,
        },
    ] {
        let (result, _) = city.apply_command(command);
        assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
    }
    city.step_ticks(73);
    let hash = city.compute_state_hash();
    let meta = metadata();
    let receipt = LocalSaveRepository::new(&root)
        .save(DEFAULT_SLOT, &city, &meta)
        .unwrap();
    assert_eq!(receipt.header.revision, 1);
    assert_eq!(receipt.header.city_id, city.state().city_id);
    assert_eq!(receipt.metadata, meta);
    assert_eq!(receipt.state_hash, hash);
    assert_eq!(city.compute_state_hash(), hash);
    let bytes = fs::read(root.join(SLOT_FILE)).unwrap();
    assert_eq!(receipt.bytes, bytes.len() as u64);
    assert!(bytes == encode_envelope(&city, 1, &meta).unwrap());

    let loaded = LocalSaveRepository::new(root).load(DEFAULT_SLOT).unwrap();
    assert_eq!(loaded.header, receipt.header);
    assert_eq!(loaded.metadata, meta);
    let mut restored = SimEngine::new_with_seed([7; 32], "other").unwrap();
    let epoch = restored.city_epoch();
    restored.replace_city(loaded.engine);
    assert_eq!(restored.city_epoch(), epoch + 1);
    assert_eq!(restored.state_seq(), 0);
    assert!(restored.export_replay().is_empty());
    assert_eq!(restored.compute_state_hash(), hash);
    let mut expected = city.state().clone();
    expected.replay_log.clear();
    assert!(restored.state() == &expected);
    assert_eq!(restored.hud_snapshot(), city.hud_snapshot());
    assert!(restored.full_snapshot("test").tiles == city.full_snapshot("test").tiles);

    city.step_ticks(60);
    restored.step_ticks(60);
    assert_eq!(restored.compute_state_hash(), city.compute_state_hash());
}

#[test]
fn overwrite_uses_committed_city_revision_and_leaves_only_the_slot() {
    let dir = TestDir::new("overwrite");
    let mut city = city();
    let mut meta = metadata();
    let first = dir.repo().save(DEFAULT_SLOT, &city, &meta).unwrap();
    assert_eq!(first.header.revision, 1);

    city.step_ticks(10);
    meta.updated_at += 1_000;
    let mut repo = dir.repo();
    let second = repo.save(DEFAULT_SLOT, &city, &meta).unwrap();
    assert_eq!(second.header.revision, 2);
    assert_ne!(first.header.checksum, second.header.checksum);
    let loaded = repo.load(DEFAULT_SLOT).unwrap();
    assert_eq!(loaded.header, second.header);
    assert_eq!(loaded.metadata, meta);
    assert_eq!(
        loaded.engine.compute_state_hash(),
        city.compute_state_hash()
    );

    let other = SimEngine::new_with_seed([7; 32], "city-7").unwrap();
    let fresh = repo.save(DEFAULT_SLOT, &other, &meta).unwrap();
    assert_eq!(fresh.header.revision, 1);
    assert_eq!(repo.load(DEFAULT_SLOT).unwrap().header, fresh.header);
    dir.assert_only_slot();
}

#[test]
fn missing_slot_is_empty_and_does_not_create_a_file() {
    let dir = TestDir::new("missing");
    let repo = dir.repo();
    for err in [
        repo.load(DEFAULT_SLOT).unwrap_err(),
        repo.peek_metadata(DEFAULT_SLOT).unwrap_err(),
    ] {
        assert!(matches!(err, SaveRepoError::NotFound));
        assert_eq!(err.user_message(), "此槽位暂无存档");
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn invalid_slot_names_are_rejected_before_file_access() {
    let dir = TestDir::new("invalid-slot");
    let mut repo = dir.repo();
    let city = city();
    for slot in [
        "",
        ".",
        "..",
        "../escape",
        "nested/slot",
        r"nested\slot",
        " ",
    ] {
        for err in [
            repo.load(slot).unwrap_err(),
            repo.peek_metadata(slot).unwrap_err(),
            repo.save(slot, &city, &metadata()).unwrap_err(),
        ] {
            assert!(
                matches!(err, SaveRepoError::InvalidSlot),
                "{slot:?}: {err:?}"
            );
        }
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn peek_metadata_describes_the_committed_file_without_changing_it() {
    let dir = TestDir::new("peek");
    let mut city = city();
    city.step_ticks(37);
    let meta = metadata();
    let receipt = dir.repo().save(DEFAULT_SLOT, &city, &meta).unwrap();
    let path = dir.0.join(SLOT_FILE);
    let before = fs::read(&path).unwrap();

    let peek = dir.repo().peek_metadata(DEFAULT_SLOT).unwrap();
    assert_eq!(peek, receipt);
    assert_eq!(peek.slot, DEFAULT_SLOT);
    assert_eq!(peek.header.city_id, city.state().city_id);
    assert_eq!(peek.header.revision, 1);
    assert_eq!(peek.metadata, meta);
    assert_eq!(peek.state_hash, city.compute_state_hash());
    assert_eq!(peek.bytes, before.len() as u64);
    assert!(fs::read(path).unwrap() == before);
    dir.assert_only_slot();
}

#[test]
fn startup_cleanup_removes_only_temporary_files() {
    let dir = TestDir::new("cleanup");
    let mut repo = dir.repo();
    repo.save(DEFAULT_SLOT, &city(), &metadata()).unwrap();
    let path = dir.0.join(SLOT_FILE);
    let before = fs::read(&path).unwrap();
    fs::write(dir.0.join(format!(".{SLOT_FILE}.1.0.tmp")), b"partial").unwrap();
    fs::write(dir.0.join(format!(".{SLOT_FILE}.1.0.previous.tmp")), b"old").unwrap();

    assert_eq!(repo.cleanup_temp_files().unwrap(), 2);
    assert_eq!(repo.cleanup_temp_files().unwrap(), 0);
    assert!(fs::read(path).unwrap() == before);
    dir.assert_only_slot();
}

const DAMAGED: &str = "存档已损坏，无法读取";
const LEGACY: &str = "存档来自旧测试版，无法读取";

fn envelope() -> Vec<u8> {
    encode_envelope(&city(), 1, &metadata()).unwrap()
}

// §9.1 只改等长字段，重新计算除摘要本身外的头和 payload 的 SHA-256，
// 让样本通过校验和检查，真正走到版本或结构检查。
fn reseal(bytes: &mut [u8]) {
    let (header, payload) = bytes.split_at_mut(SAVE_HEADER_LEN);
    let (prefix, checksum) = header.split_at_mut(SAVE_HEADER_LEN - 32);
    let digest = Sha256::new()
        .chain_update(prefix)
        .chain_update(payload)
        .finalize();
    checksum.copy_from_slice(&digest);
}

fn rejected_file(name: &str, bytes: &[u8], message: &str) -> SaveError {
    let dir = TestDir::new(name);
    let path = dir.0.join(SLOT_FILE);
    fs::write(&path, bytes).unwrap();
    let repo = dir.repo();
    let error = repo.load(DEFAULT_SLOT).unwrap_err();
    assert!(fs::read(&path).unwrap() == bytes, "读档改写了原文件");
    assert_eq!(error.user_message(), message, "{error:?}");
    let SaveRepoError::Codec(reason) = error else {
        panic!("应保留内核错误，实际为 {error:?}");
    };
    let peek = repo.peek_metadata(DEFAULT_SLOT).unwrap_err();
    assert!(
        matches!(peek, SaveRepoError::Codec(ref e) if e == &reason),
        "{peek:?}"
    );
    assert!(fs::read(path).unwrap() == bytes, "读取元数据改写了原文件");
    reason
}

#[test]
fn oversized_sparse_file_reports_payload_size_and_remains_unchanged() {
    let dir = TestDir::new("oversized");
    let path = dir.0.join(SLOT_FILE);
    let size = MAX_SAVE_PAYLOAD_BYTES + 1;
    let file_len = (SAVE_HEADER_LEN + size) as u64;
    fs::File::create_new(&path)
        .unwrap()
        .set_len(file_len)
        .unwrap();

    let err = dir.repo().load(DEFAULT_SLOT).unwrap_err();
    assert_eq!(err.user_message(), DAMAGED);
    assert!(
        matches!(err, SaveRepoError::Codec(SaveError::PayloadTooLarge {
        size: actual, max: MAX_SAVE_PAYLOAD_BYTES,
    }) if actual == size),
        "{err:?}"
    );

    // 稀疏文件原本全为零，分块比对所有字节，不分配 32 MiB 的缓冲区。
    let mut file = fs::File::open(path).unwrap();
    assert_eq!(file.metadata().unwrap().len(), file_len);
    let mut buffer = [0; 8192];
    loop {
        let count = file.read(&mut buffer).unwrap();
        if count == 0 {
            break;
        }
        assert!(buffer[..count].iter().all(|&b| b == 0));
    }
}

#[test]
fn truncated_header_preserves_original() {
    let actual = SAVE_HEADER_LEN - 1;
    assert_eq!(
        rejected_file("short-header", &envelope()[..actual], DAMAGED),
        SaveError::TruncatedHeader {
            expected: SAVE_HEADER_LEN,
            actual
        }
    );
}

#[test]
fn truncated_payload_preserves_original() {
    let mut bytes = envelope();
    let declared = (bytes.len() - SAVE_HEADER_LEN) as u64;
    bytes.pop();
    assert_eq!(
        rejected_file("short-payload", &bytes, DAMAGED),
        SaveError::PayloadLengthMismatch {
            declared,
            actual: bytes.len() - SAVE_HEADER_LEN
        }
    );
}

#[test]
fn bad_magic_preserves_original() {
    let mut bytes = envelope();
    bytes[0] ^= 1;
    assert_eq!(
        rejected_file("magic", &bytes, DAMAGED),
        SaveError::InvalidMagic
    );
}

#[test]
fn single_byte_payload_change_fails_checksum_and_preserves_original() {
    let mut bytes = envelope();
    bytes[SAVE_HEADER_LEN] ^= 1;
    assert_eq!(
        rejected_file("checksum", &bytes, DAMAGED),
        SaveError::ChecksumMismatch
    );
}

#[test]
fn legacy_schema_preserves_original_and_reports_old_beta() {
    let mut bytes = envelope();
    let found = SAVE_SCHEMA_VERSION - 1;
    bytes[8..12].copy_from_slice(&found.to_le_bytes());
    reseal(&mut bytes);
    assert_eq!(
        rejected_file("legacy", &bytes, LEGACY),
        SaveError::LegacyBetaSave {
            found,
            current: SAVE_SCHEMA_VERSION
        }
    );
}

#[test]
fn future_schema_preserves_original_and_requests_client_upgrade() {
    let mut bytes = envelope();
    let found = SAVE_SCHEMA_VERSION + 1;
    bytes[8..12].copy_from_slice(&found.to_le_bytes());
    reseal(&mut bytes);
    assert_eq!(
        rejected_file("future", &bytes, "存档来自更高版本，请升级客户端后再读取"),
        SaveError::UnsupportedFutureVersion {
            found,
            current: SAVE_SCHEMA_VERSION
        }
    );
}

#[test]
fn incompatible_rules_preserve_original_and_report_old_beta() {
    let mut bytes = envelope();
    bytes[12..16].copy_from_slice(&(ENGINE_RULES_VERSION + 1).to_le_bytes());
    reseal(&mut bytes);
    assert_eq!(
        rejected_file("rules", &bytes, LEGACY),
        SaveError::IncompatibleRulesOrData
    );
}

#[test]
fn incompatible_game_data_preserves_original_and_reports_old_beta() {
    let mut bytes = envelope();
    bytes[16..80].fill(b'0');
    reseal(&mut bytes);
    assert_eq!(
        rejected_file("data", &bytes, LEGACY),
        SaveError::IncompatibleRulesOrData
    );
}

#[test]
fn invalid_json_with_valid_checksum_preserves_original() {
    let mut bytes = envelope();
    bytes[SAVE_HEADER_LEN] = b'!';
    reseal(&mut bytes);
    assert!(matches!(
        rejected_file("json", &bytes, DAMAGED),
        SaveError::Serialization(_)
    ));
}

#[test]
fn mismatched_city_id_with_valid_checksum_preserves_original() {
    let mut bytes = envelope();
    bytes[80] = b'X';
    reseal(&mut bytes);
    assert!(matches!(
        rejected_file("identity", &bytes, DAMAGED),
        SaveError::InvalidStructure(_)
    ));
}

#[test]
fn saved_envelope_excludes_keys_provider_config_and_session_fields() {
    let dir = TestDir::new("key-free");
    let mut city = city();
    // 被拒的命令仍在会话回放里，其参数绝不能随城市落盘。
    let (result, _) = city.apply_command(SimCommand::PlaceBuilding {
        def_id: "sk-test-canary".into(),
        anchor: TileCoord { x: 1, y: 1 },
        rotation: 0,
    });
    assert!(!result.ok);
    assert!(!city.export_replay().is_empty());
    dir.repo().save(DEFAULT_SLOT, &city, &metadata()).unwrap();
    let raw = fs::read(dir.0.join(SLOT_FILE)).unwrap();
    scan_forbidden_keys(&raw).unwrap();
    let payload = std::str::from_utf8(&raw[SAVE_HEADER_LEN..]).unwrap();
    for forbidden in [
        "api_key",
        "apiKey",
        "ai_secrets",
        "sk-",
        "Authorization",
        "Bearer ",
        "AiProviderConfig",
        "ai_provider_config",
        "provider_config",
        "base_url",
        "quota",
        "city_epoch",
        "state_seq",
        "overlay_rev",
        "pending_proposals",
        "replay_log",
    ] {
        assert!(!payload.contains(forbidden), "存档包含 {forbidden}");
    }
}

#[test]
fn secret_in_city_name_cannot_replace_the_committed_save_or_advance_revision() {
    let dir = TestDir::new("canary");
    let mut repo = dir.repo();
    let mut city = city();
    let committed = repo.save(DEFAULT_SLOT, &city, &metadata()).unwrap();
    let path = dir.0.join(SLOT_FILE);
    let before = fs::read(&path).unwrap();
    city.step_ticks(10);

    // sk- 由内核拒绝，Bearer 由壳层在写临时文件前拦截。
    for canary in ["sk-test-canary", "Bearer canary"] {
        let meta = SaveMetadata {
            city_name: canary.into(),
            ..metadata()
        };
        let err = repo.save(DEFAULT_SLOT, &city, &meta).unwrap_err();
        assert!(
            matches!(err, SaveRepoError::Codec(SaveError::InvalidStructure(_))),
            "{err:?}"
        );
        assert!(!err.to_string().contains(canary));
        assert!(fs::read(&path).unwrap() == before);
        assert_eq!(repo.peek_metadata(DEFAULT_SLOT).unwrap(), committed);
        dir.assert_only_slot();
    }
}
