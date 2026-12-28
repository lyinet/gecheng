//! 0.0.7.0：多手动槽位、自动存档列表和临时文件清理。

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use gecheng_desktop_lib::save_repository::{
    LocalSaveRepository, SaveRepoError, SaveRepository, SlotStatus, DEFAULT_SLOT, MANUAL_SLOTS,
};
use sim_core::save::SaveMetadata;
use sim_core::SimEngine;

static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let id = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("gecheng-v0070-{name}-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn repo(&self) -> LocalSaveRepository {
        LocalSaveRepository::new(&self.0)
    }

    fn file(&self, slot: &str) -> PathBuf {
        self.0.join(format!("{slot}.simsave"))
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn city(seed: u8, ticks: u64) -> SimEngine {
    let mut city = SimEngine::new_with_seed([seed; 32], format!("city-{seed}")).unwrap();
    city.step_ticks(ticks);
    city
}

fn metadata(seed: u8) -> SaveMetadata {
    SaveMetadata {
        city_name: format!("测试城市-{seed}"),
        updated_at: 1_800_000_000_000 + u64::from(seed),
        display_version: "0.0.6.0".into(),
        map_preset: "plain".into(),
    }
}

fn snapshot_files(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let bytes = if path.is_file() {
                fs::read(&path).unwrap()
            } else {
                Vec::new()
            };
            (name, bytes)
        })
        .collect();
    files.sort_by_key(|(name, _)| name.clone());
    files
}

fn assert_ready(summary: &gecheng_desktop_lib::save_repository::SlotSummary, hash: &str) {
    let SlotStatus::Ready { receipt } = &summary.status else {
        panic!(
            "槽位 {:?} 应为 Ready，实际为 {:?}",
            summary.slot, summary.status
        );
    };
    assert_eq!(receipt.state_hash, hash);
}

#[test]
fn three_manual_slots_are_independent_and_preserve_compatibility() {
    let dir = TestDir::new("manual-independent");
    let mut repo = dir.repo();
    let mut hashes = Vec::new();

    for (slot, seed, ticks) in [("slot-1", 1, 3), ("slot-2", 2, 7), ("slot-3", 3, 11)] {
        let city = city(seed, ticks);
        hashes.push(city.compute_state_hash());
        repo.save(slot, &city, &metadata(seed)).unwrap();
    }

    let slot_1_before = fs::read(dir.file("slot-1")).unwrap();
    let slot_2_before = fs::read(dir.file("slot-2")).unwrap();
    let slot_3_before = fs::read(dir.file("slot-3")).unwrap();
    for (slot, hash) in MANUAL_SLOTS.into_iter().zip(&hashes) {
        assert_eq!(repo.load(slot).unwrap().engine.compute_state_hash(), *hash);
    }

    let updated = city(2, 19);
    let updated_hash = updated.compute_state_hash();
    repo.save("slot-2", &updated, &metadata(22)).unwrap();
    assert_eq!(
        repo.load("slot-2").unwrap().engine.compute_state_hash(),
        updated_hash
    );
    assert_eq!(fs::read(dir.file("slot-1")).unwrap(), slot_1_before);
    assert_eq!(fs::read(dir.file("slot-3")).unwrap(), slot_3_before);
    assert_ne!(fs::read(dir.file("slot-2")).unwrap(), slot_2_before);
}

#[test]
fn default_slot_keeps_the_0060_filename_and_is_readable_by_a_new_repository() {
    let dir = TestDir::new("compatibility");
    let city = city(6, 13);
    let hash = city.compute_state_hash();
    let mut repo = dir.repo();
    repo.save(DEFAULT_SLOT, &city, &metadata(6)).unwrap();

    assert!(dir.file("slot-1").is_file());
    let restarted = dir.repo();
    assert_eq!(
        restarted
            .load(DEFAULT_SLOT)
            .unwrap()
            .engine
            .compute_state_hash(),
        hash
    );
}

#[test]
fn manual_slot_listing_reports_empty_ready_and_corrupt_entries_independently() {
    let dir = TestDir::new("manual-list");
    let repo = dir.repo();
    let empty = repo.list_manual_slots().unwrap();
    assert_eq!(
        empty
            .iter()
            .map(|summary| summary.slot.as_str())
            .collect::<Vec<_>>(),
        MANUAL_SLOTS.to_vec()
    );
    assert!(empty
        .iter()
        .all(|summary| matches!(&summary.status, SlotStatus::Empty)));

    let mut repo = dir.repo();
    let city_1 = city(1, 2);
    let city_3 = city(3, 8);
    let hash_1 = city_1.compute_state_hash();
    let hash_3 = city_3.compute_state_hash();
    repo.save("slot-1", &city_1, &metadata(1)).unwrap();
    repo.save("slot-2", &city(2, 4), &metadata(2)).unwrap();
    repo.save("slot-3", &city_3, &metadata(3)).unwrap();
    let mut damaged = fs::read(dir.file("slot-2")).unwrap();
    damaged[0] ^= 0x01;
    fs::write(dir.file("slot-2"), damaged).unwrap();

    let listed = repo.list_manual_slots().unwrap();
    assert_eq!(listed.len(), 3);
    assert_ready(&listed[0], &hash_1);
    assert!(matches!(listed[1].status, SlotStatus::Corrupt { .. }));
    assert_ready(&listed[2], &hash_3);
}

#[test]
fn autosaves_are_numbered_sorted_and_corrupt_latest_files_remain_listed() {
    let dir = TestDir::new("autosaves");
    let mut repo = dir.repo();
    let mut hashes = Vec::new();
    for (seed, ticks) in [(10, 1), (11, 5), (12, 9)] {
        let slot = repo.next_autosave_slot().unwrap();
        assert_eq!(slot, format!("auto-00000{}", seed - 9));
        let city = city(seed, ticks);
        hashes.push(city.compute_state_hash());
        repo.save(&slot, &city, &metadata(seed)).unwrap();
    }
    assert_eq!(repo.next_autosave_slot().unwrap(), "auto-000004");

    fs::write(dir.file("auto-000003"), [0x01, 0x02, 0x03]).unwrap();
    fs::write(dir.0.join(".auto-000009.simsave.1.0.tmp"), b"tmp").unwrap();
    fs::write(dir.0.join("auto-1.simsave"), b"ignored").unwrap();
    fs::write(dir.0.join("notes.txt"), b"ignored").unwrap();

    let listed = repo.list_autosaves().unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|summary| summary.slot.as_str())
            .collect::<Vec<_>>(),
        ["auto-000003", "auto-000002", "auto-000001"].to_vec()
    );
    assert!(matches!(&listed[0].status, SlotStatus::Corrupt { .. }));
    assert_ready(&listed[1], &hashes[1]);
    assert_ready(&listed[2], &hashes[0]);
    assert_eq!(repo.next_autosave_slot().unwrap(), "auto-000004");
}

#[test]
fn delete_slot_removes_only_the_requested_slot_and_rejects_invalid_names() {
    let dir = TestDir::new("delete");
    let mut repo = dir.repo();
    let mut autosave_bytes = Vec::new();
    for (seed, slot) in [
        (20, "auto-000001"),
        (21, "auto-000002"),
        (22, "auto-000003"),
    ] {
        let city = city(seed, 2);
        repo.save(slot, &city, &metadata(seed)).unwrap();
        autosave_bytes.push((slot, fs::read(dir.file(slot)).unwrap()));
    }
    repo.save("slot-1", &city(30, 1), &metadata(30)).unwrap();

    assert!(matches!(repo.delete_slot("auto-000001"), Ok(true)));
    assert!(matches!(repo.delete_slot("auto-000001"), Ok(false)));
    for (slot, bytes) in &autosave_bytes[1..] {
        assert_eq!(fs::read(dir.file(slot)).unwrap(), *bytes);
    }
    assert!(matches!(repo.delete_slot("slot-1"), Ok(true)));

    let before_invalid = snapshot_files(&dir.0);
    for slot in ["../slot-1", "slot-4", "auto-1"] {
        assert!(matches!(
            repo.delete_slot(slot),
            Err(SaveRepoError::InvalidSlot)
        ));
    }
    assert_eq!(snapshot_files(&dir.0), before_invalid);
}

#[test]
fn startup_cleanup_removes_manual_and_autosave_temps_without_touching_saves() {
    let dir = TestDir::new("cleanup");
    let mut repo = dir.repo();
    repo.save("slot-2", &city(2, 3), &metadata(2)).unwrap();
    repo.save("auto-000002", &city(12, 6), &metadata(12))
        .unwrap();
    let saves_before: Vec<_> = snapshot_files(&dir.0)
        .into_iter()
        .filter(|(name, _)| name.ends_with(".simsave"))
        .collect();
    let pid = std::process::id();
    for suffix in [
        format!(".slot-2.simsave.{pid}.0.tmp"),
        format!(".slot-3.simsave.{pid}.0.previous.tmp"),
        format!(".auto-000002.simsave.{pid}.0.tmp"),
    ] {
        fs::write(dir.0.join(suffix), b"partial").unwrap();
    }

    assert_eq!(repo.cleanup_temp_files().unwrap(), 3);
    assert_eq!(repo.cleanup_temp_files().unwrap(), 0);
    assert_eq!(
        snapshot_files(&dir.0)
            .into_iter()
            .filter(|(name, _)| name.ends_with(".simsave"))
            .collect::<Vec<_>>(),
        saves_before
    );
    assert!(fs::read_dir(&dir.0).unwrap().all(|entry| !entry
        .unwrap()
        .path()
        .extension()
        .is_some_and(|ext| ext == "tmp")));
    assert!(matches!(
        &repo.list_manual_slots().unwrap()[1].status,
        SlotStatus::Ready { .. }
    ));
    assert!(matches!(
        &repo.list_autosaves().unwrap()[0].status,
        SlotStatus::Ready { .. }
    ));
}

#[test]
fn invalid_slot_names_are_rejected_before_any_file_is_created() {
    let dir = TestDir::new("invalid");
    let root = dir.0.join("saves");
    let mut repo = LocalSaveRepository::new(&root);
    let city = city(1, 1);
    let invalid = [
        "",
        "..",
        "../escape",
        "nested/slot",
        "nested\\slot",
        "bad\0slot",
        "slot-4",
        "slot-0",
        "auto-1",
        "auto-0000001",
    ];
    for slot in invalid {
        for result in [
            repo.save(slot, &city, &metadata(1)).map(|_| ()),
            repo.load(slot).map(|_| ()),
            repo.peek_metadata(slot).map(|_| ()),
        ] {
            assert!(
                matches!(result, Err(SaveRepoError::InvalidSlot)),
                "{slot:?}"
            );
        }
    }
    assert!(!root.exists());
    assert!(snapshot_files(&dir.0).is_empty());
}
