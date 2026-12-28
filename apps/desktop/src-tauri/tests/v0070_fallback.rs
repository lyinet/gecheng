//! 0.0.7.0：坏档只提供回退候选，显式读档才切换城市。

use std::{
    fs,
    ops::Range,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use gecheng_desktop_lib::{
    save_repository::{
        autosave_slot_id, find_fallback_autosave, FallbackCandidate, LocalSaveRepository,
        SaveRepoError, SaveRepository, SlotStatus, SlotSummary,
    },
    service::SimService,
};
use sha2::{Digest, Sha256};
use sim_core::save::{
    SaveError, SaveMetadata, ENGINE_RULES_VERSION, SAVE_HEADER_LEN, SAVE_SCHEMA_VERSION,
};
use sim_core::SimEngine;
use sim_protocol::types::IpcErrorCode;

const VERSION: &str = "0.0.7.0";
const SAVED_AT: u64 = 1_800_000_000_000;

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let name = format!("gecheng-v0070-fallback-{}-{id}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn repo(&self) -> LocalSaveRepository {
        LocalSaveRepository::new(&self.0)
    }

    fn service(&self) -> SimService {
        SimService::new_with_repository([7; 32], "live", self.repo()).unwrap()
    }

    // 每份自动存档的 tick 等于槽位序号，且与当前城市使用不同的种子和城市 ID。
    fn autosave(&self, number: u64) -> String {
        let mut city = SimEngine::new_with_seed([3; 32], "archive").unwrap();
        city.step_ticks(number);
        let metadata = SaveMetadata {
            city_name: "回退测试".into(),
            updated_at: SAVED_AT + number,
            display_version: VERSION.into(),
            map_preset: "plain".into(),
        };
        let slot = autosave_slot_id(number);
        self.repo().save(&slot, &city, &metadata).unwrap();
        city.compute_state_hash()
    }

    fn damage(&self, slot: &str, edit: impl FnOnce(&mut [u8])) -> SaveError {
        let repo = self.repo();
        let path = repo.slot_path(slot).unwrap();
        let mut bytes = fs::read(&path).unwrap();
        edit(&mut bytes);
        fs::write(path, bytes).unwrap();
        match repo.load(slot).unwrap_err() {
            SaveRepoError::Codec(reason) => reason,
            other => panic!("{slot} 应触发解码错误，实际为 {other:?}"),
        }
    }

    fn damage_header(&self, slot: &str) {
        let error = self.damage(slot, |bytes| bytes[0] ^= 1);
        assert_eq!(error, SaveError::InvalidMagic);
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn reseal(bytes: &mut [u8]) {
    let (header, payload) = bytes.split_at_mut(SAVE_HEADER_LEN);
    let (prefix, checksum) = header.split_at_mut(SAVE_HEADER_LEN - 32);
    let digest = Sha256::new()
        .chain_update(prefix)
        .chain_update(payload)
        .finalize();
    checksum.copy_from_slice(&digest);
}

fn advance(service: &mut SimService) {
    assert!(service.advance_ticks(1).unwrap().is_some());
    assert!(service.has_unsaved_progress());
}

fn failed_load(
    service: &mut SimService,
    slot: &str,
    expected: IpcErrorCode,
) -> Option<FallbackCandidate> {
    let before = service.full_snapshot(VERSION).unwrap();
    let unsaved = service.has_unsaved_progress();
    let failure = service.load_slot(slot, VERSION).unwrap_err();
    assert_eq!(failure.error.code, expected);
    assert_eq!(service.full_snapshot(VERSION).unwrap(), before);
    assert_eq!(service.engine().city_epoch(), before.city_epoch);
    assert_eq!(service.engine().state_seq(), before.state_seq);
    assert_eq!(service.has_unsaved_progress(), unsaved);
    failure.fallback
}

#[test]
fn corrupt_manual_slot_offers_only_a_verified_autosave_until_explicit_load() {
    let dir = TestDir::new();
    let mut service = dir.service();
    service.save_slot("slot-1", VERSION, SAVED_AT).unwrap();
    dir.damage_header("slot-1");
    let oldest_hash = dir.autosave(1);
    let middle_hash = dir.autosave(2);
    let newest_hash = dir.autosave(3);
    assert_ne!(oldest_hash, middle_hash);
    assert_ne!(middle_hash, newest_hash);
    assert_ne!(oldest_hash, newest_hash);
    dir.damage_header("auto-000003");
    let error = dir.damage("auto-000002", |bytes| bytes[SAVE_HEADER_LEN] ^= 1);
    assert_eq!(error, SaveError::ChecksumMismatch);

    advance(&mut service);
    let epoch = service.engine().city_epoch();
    let fallback = failed_load(&mut service, "slot-1", IpcErrorCode::SaveCorrupted);
    let candidate = fallback.unwrap();
    assert_eq!(candidate.slot, "auto-000001");
    assert_eq!(candidate.saved_at_unix_ms, SAVED_AT + 1);
    assert_eq!(candidate.tick, 1);
    let list = service.list_save_slots().unwrap();
    assert_eq!(list.fallback.as_ref(), Some(&candidate));
    assert!(list.has_unsaved_progress);

    let loaded = service.load_slot(&candidate.slot, VERSION).unwrap();
    assert_eq!(candidate.month, Some(loaded.frame.hud.month));
    assert_eq!(service.engine().compute_state_hash(), oldest_hash);
    assert_eq!(service.engine().city_epoch(), epoch + 1);
    assert_eq!(service.engine().state_seq(), 0);
    assert!(!service.has_unsaved_progress());
    advance(&mut service);
    assert_ne!(service.engine().compute_state_hash(), oldest_hash);
}

#[test]
fn failed_autosave_is_excluded_even_when_it_would_be_the_only_valid_candidate() {
    let dir = TestDir::new();
    dir.autosave(3);
    let repo = dir.repo();
    let only = find_fallback_autosave(&repo, None).unwrap().unwrap();
    assert_eq!(only.slot, "auto-000003");
    let excluded = find_fallback_autosave(&repo, Some("auto-000003")).unwrap();
    assert_eq!(excluded, None);

    dir.autosave(2);
    dir.damage_header("auto-000003");
    let mut service = dir.service();
    let fallback = failed_load(&mut service, "auto-000003", IpcErrorCode::SaveCorrupted);
    assert_eq!(fallback.unwrap().slot, "auto-000002");
}

fn check_incompatible(field: Range<usize>, value: &[u8], expected: SaveError) {
    let dir = TestDir::new();
    dir.autosave(1);
    dir.autosave(2);
    let error = dir.damage("auto-000002", |bytes| {
        bytes[field].copy_from_slice(value);
        reseal(bytes);
    });
    assert_eq!(error, expected);
    let candidate = find_fallback_autosave(&dir.repo(), None).unwrap().unwrap();
    assert_eq!(candidate.slot, "auto-000001");

    let mut service = dir.service();
    let fallback = failed_load(&mut service, "auto-000002", IpcErrorCode::SaveIncompatible);
    assert_eq!(fallback, Some(candidate));
}

#[test]
fn fallback_skips_future_schema_with_valid_checksum() {
    let found = SAVE_SCHEMA_VERSION + 1;
    check_incompatible(
        8..12,
        &found.to_le_bytes(),
        SaveError::UnsupportedFutureVersion {
            found,
            current: SAVE_SCHEMA_VERSION,
        },
    );
}

#[test]
fn fallback_skips_incompatible_rules_with_valid_checksum() {
    check_incompatible(
        12..16,
        &(ENGINE_RULES_VERSION + 1).to_le_bytes(),
        SaveError::IncompatibleRulesOrData,
    );
}

#[test]
fn fallback_skips_incompatible_game_data_with_valid_checksum() {
    check_incompatible(16..80, &[b'0'; 64], SaveError::IncompatibleRulesOrData);
}

#[test]
fn fallback_skips_invalid_city_state_with_valid_checksum() {
    let dir = TestDir::new();
    dir.autosave(1);
    dir.autosave(2);
    let error = dir.damage("auto-000002", |bytes| {
        // 等长修改实体 ID，保留合法 JSON 和原有版本信息。
        let payload = std::str::from_utf8(&bytes[SAVE_HEADER_LEN..]).unwrap();
        let key = r#""next_entity_id":"#;
        let index = SAVE_HEADER_LEN + payload.find(key).unwrap() + key.len();
        assert_eq!(bytes[index], b'1');
        bytes[index] = b'0';
        reseal(bytes);
    });
    assert!(matches!(error, SaveError::InvalidStructure(_)));
    let list = dir.service().list_save_slots().unwrap();
    assert_eq!(list.fallback.unwrap().slot, "auto-000001");
}

#[test]
fn missing_or_all_corrupt_autosaves_offer_no_fallback() {
    let dir = TestDir::new();
    let mut service = dir.service();
    advance(&mut service);
    let missing = failed_load(&mut service, "slot-1", IpcErrorCode::SaveNotFound);
    assert_eq!(missing, None);
    let empty = service.list_save_slots().unwrap();
    assert!(empty.autosaves.is_empty());
    assert_eq!(empty.fallback, None);

    for number in 1..=3 {
        dir.autosave(number);
        dir.damage_header(&autosave_slot_id(number));
    }
    let corrupt = failed_load(&mut service, "auto-000003", IpcErrorCode::SaveCorrupted);
    assert_eq!(corrupt, None);
    let list = service.list_save_slots().unwrap();
    assert_eq!(list.fallback, None);
    assert_eq!(list.autosaves.len(), 3);
    assert!(list
        .autosaves
        .iter()
        .all(|entry| matches!(entry.status, SlotStatus::Corrupt { .. })));
}

fn assert_ready(entry: &SlotSummary, slot: &str, hash: &str) {
    assert_eq!(entry.slot, slot);
    let SlotStatus::Ready { receipt } = &entry.status else {
        panic!("{slot} 应为 Ready，实际为 {:?}", entry.status);
    };
    assert_eq!(receipt.state_hash, hash);
}

#[test]
fn manual_slots_keep_independent_states_and_reset_unsaved_progress() {
    let dir = TestDir::new();
    let older = dir.autosave(1);
    let newer = dir.autosave(2);
    let mut service = dir.service();
    advance(&mut service);
    let second = service.engine().compute_state_hash();
    service.save_slot("slot-2", VERSION, SAVED_AT).unwrap();
    assert!(!service.has_unsaved_progress());
    advance(&mut service);
    let third = service.engine().compute_state_hash();
    assert_ne!(second, third);
    service.save_slot("slot-3", VERSION, SAVED_AT + 1).unwrap();
    assert!(!service.has_unsaved_progress());

    let list = service.list_save_slots().unwrap();
    assert!(!list.has_unsaved_progress);
    assert_eq!(list.manual_slots.len(), 3);
    assert_eq!(list.manual_slots[0].slot, "slot-1");
    assert_eq!(list.manual_slots[0].status, SlotStatus::Empty);
    assert_ready(&list.manual_slots[1], "slot-2", &second);
    assert_ready(&list.manual_slots[2], "slot-3", &third);
    assert_eq!(list.autosaves.len(), 2);
    assert_ready(&list.autosaves[0], "auto-000002", &newer);
    assert_ready(&list.autosaves[1], "auto-000001", &older);
    assert_eq!(list.fallback.unwrap().slot, "auto-000002");

    advance(&mut service);
    for slot in ["auto-000001", "slot-4"] {
        let error = service.save_slot(slot, VERSION, SAVED_AT).unwrap_err();
        assert_eq!(error.code, IpcErrorCode::InvalidArgument);
        assert!(service.has_unsaved_progress());
    }
    for (slot, hash) in [("slot-2", second), ("slot-3", third)] {
        assert!(service.advance_ticks(2).unwrap().is_some());
        assert!(service.has_unsaved_progress());
        assert_ne!(service.engine().compute_state_hash(), hash);
        service.load_slot(slot, VERSION).unwrap();
        assert_eq!(service.engine().compute_state_hash(), hash);
        assert!(!service.has_unsaved_progress());
    }
}
