//! 0.0.7.0：用可推进的单调时钟和真实本地仓储验证 R6 自动存档。

use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

use gecheng_desktop_lib::{
    autosave::{AutosaveOutcome, AutosaveSkip},
    save_repository::{LocalSaveRepository, SaveRepository},
    service::{SimClock, SimService},
};
use sim_protocol::types::IpcErrorCode;

const VERSION: &str = "0.0.7.0";
const SAVED_AT: u64 = 1_800_000_000_000;
const INTERVAL_MS: u64 = 300_000;
const NOT_DUE: AutosaveOutcome = AutosaveOutcome::Skipped(AutosaveSkip::NotDue);
const UNCHANGED: AutosaveOutcome = AutosaveOutcome::Skipped(AutosaveSkip::Unchanged);

#[derive(Clone, Default)]
struct FakeClock(Arc<AtomicU64>);

impl FakeClock {
    fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl SimClock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let name = format!("gecheng-v0070-autosave-{}-{id}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn repo(&self) -> LocalSaveRepository {
        LocalSaveRepository::new(&self.0)
    }

    fn file(&self, slot: &str) -> PathBuf {
        self.0.join(format!("{slot}.simsave"))
    }

    fn entries(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    fn read_only(&self) -> RestorePermissions<'_> {
        use std::os::unix::fs::PermissionsExt;

        let original = fs::metadata(&self.0).unwrap().permissions();
        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o555)).unwrap();
        RestorePermissions(&self.0, original)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
struct RestorePermissions<'a>(&'a std::path::Path, fs::Permissions);

#[cfg(unix)]
impl Drop for RestorePermissions<'_> {
    fn drop(&mut self) {
        fs::set_permissions(self.0, self.1.clone()).unwrap();
    }
}

fn setup() -> (TestDir, FakeClock, SimService) {
    let dir = TestDir::new();
    let clock = FakeClock::default();
    let service = SimService::new_with_clock_and_repository(
        [7; 32],
        "autosave",
        clock.clone(),
        LocalSaveRepository::new(&dir.0),
    )
    .unwrap();
    (dir, clock, service)
}

fn change(service: &mut SimService) {
    let seq = service.engine().state_seq();
    assert!(service.advance_ticks(1).unwrap().is_some());
    assert!(service.engine().state_seq() > seq);
    assert!(service.has_unsaved_progress());
}

fn check(service: &mut SimService) -> AutosaveOutcome {
    service.maybe_autosave(VERSION, SAVED_AT).unwrap()
}

fn save_next(service: &mut SimService, clock: &FakeClock, number: u64) {
    change(service);
    clock.advance(INTERVAL_MS);
    let pruned = if number > 5 {
        vec![format!("auto-{:06}", number - 5)]
    } else {
        Vec::new()
    };
    assert_eq!(
        check(service),
        AutosaveOutcome::Saved {
            slot: format!("auto-{number:06}"),
            pruned,
        }
    );
    assert!(!service.has_unsaved_progress());
}

#[test]
fn progress_before_the_deadline_stays_unsaved() {
    let (dir, clock, mut service) = setup();
    change(&mut service);
    clock.advance(299_999);
    assert_eq!(check(&mut service), NOT_DUE);
    assert!(service.has_unsaved_progress());
    assert!(dir.entries().is_empty());
}

#[test]
fn unchanged_paused_city_starts_a_fresh_window_at_check_time() {
    let (dir, clock, mut service) = setup();
    let seq = service.engine().state_seq();
    clock.advance(INTERVAL_MS + 123);
    assert_eq!(check(&mut service), UNCHANGED);
    assert_eq!(service.engine().state_seq(), seq);
    assert!(!service.has_unsaved_progress());
    change(&mut service);
    clock.advance(299_999);
    assert_eq!(check(&mut service), NOT_DUE);
    assert!(dir.entries().is_empty());
}

#[test]
fn saves_at_the_deadline_and_skips_until_progress_resumes() {
    let (dir, clock, mut service) = setup();
    save_next(&mut service, &clock, 1);
    assert_eq!(dir.entries(), ["auto-000001.simsave"]);
    let saved = dir.repo().load("auto-000001").unwrap();
    assert_eq!(saved.metadata.updated_at, SAVED_AT);
    assert_eq!(saved.metadata.display_version, VERSION);
    assert_eq!(
        saved.engine.compute_state_hash(),
        service.engine().compute_state_hash()
    );
    assert_eq!(check(&mut service), NOT_DUE);
    clock.advance(INTERVAL_MS);
    assert_eq!(check(&mut service), UNCHANGED);
    assert_eq!(dir.entries(), ["auto-000001.simsave"]);
    save_next(&mut service, &clock, 2);
    let expected = ["auto-000001.simsave", "auto-000002.simsave"];
    assert_eq!(dir.entries(), expected);
}

#[test]
fn rotation_retains_the_latest_five_readable_saves_and_the_manual_slot() {
    let (dir, clock, mut service) = setup();
    service.save_game("slot-1", VERSION, SAVED_AT).unwrap();
    let manual = fs::read(dir.file("slot-1")).unwrap();
    for number in 1..=7 {
        save_next(&mut service, &clock, number);
    }

    assert_eq!(dir.entries().len(), 6);
    assert!(!dir.file("auto-000001").exists());
    assert!(!dir.file("auto-000002").exists());
    assert!(fs::read(dir.file("slot-1")).unwrap() == manual);
    let repo = dir.repo();
    let listed = repo.list_autosaves().unwrap();
    assert_eq!(listed.len(), 5);
    for (entry, number) in listed.iter().zip((3_u64..=7).rev()) {
        assert_eq!(entry.slot, format!("auto-{number:06}"));
        let saved = repo.load(&entry.slot).unwrap();
        assert_eq!(saved.engine.hud_snapshot().tick, number);
    }
}

#[test]
fn failed_sixth_save_keeps_all_files_and_the_live_city() {
    let (dir, clock, mut service) = setup();
    for number in 1..=5 {
        save_next(&mut service, &clock, number);
    }
    let names = dir.entries();
    assert_eq!(names.len(), 5);
    let mut originals = Vec::new();
    for number in 1..=5 {
        let path = dir.file(&format!("auto-{number:06}"));
        let bytes = fs::read(&path).unwrap();
        originals.push((path, bytes));
    }

    change(&mut service);
    clock.advance(INTERVAL_MS);
    let before = service.full_snapshot(VERSION).unwrap();
    let target = dir.file("auto-000006");
    let result = {
        #[cfg(unix)]
        let _restore = dir.read_only();
        // 普通用户无法创建临时文件。若仍可写（如 root），用同名目录阻止新槽提交。
        if let Err(error) = fs::create_dir(&target) {
            assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        }
        // 枚举和分配必须成功，故障应发生在仓储的 save 路径中。
        assert_eq!(dir.repo().next_autosave_slot().unwrap(), "auto-000006");
        service.maybe_autosave(VERSION, SAVED_AT)
    };
    if target.is_dir() {
        fs::remove_dir(&target).unwrap();
    }
    assert_eq!(result.unwrap_err().code, IpcErrorCode::SaveIoError);
    assert!(!target.exists());
    let after = dir.entries();
    assert!(after.iter().all(|name| !name.ends_with(".tmp")));
    assert_eq!(after, names);
    for (path, bytes) in originals {
        assert!(fs::read(&path).unwrap() == bytes, "{}", path.display());
    }
    assert_eq!(service.full_snapshot(VERSION).unwrap(), before);
    assert!(service.has_unsaved_progress());
    assert_eq!(check(&mut service), NOT_DUE);

    // 权限恢复后，下一窗口可重试同一份进度，提交成功才裁剪第一份。
    clock.advance(INTERVAL_MS);
    assert_eq!(
        check(&mut service),
        AutosaveOutcome::Saved {
            slot: "auto-000006".into(),
            pruned: vec!["auto-000001".into()],
        }
    );
    assert!(!service.has_unsaved_progress());
}

#[test]
fn manual_save_load_and_reset_update_the_baseline_only_on_success() {
    let (dir, clock, mut service) = setup();
    change(&mut service);
    service.save_game("slot-1", VERSION, SAVED_AT).unwrap();
    assert!(!service.has_unsaved_progress());
    clock.advance(INTERVAL_MS);
    assert_eq!(check(&mut service), UNCHANGED);
    assert_eq!(dir.entries(), ["slot-1.simsave"]);

    change(&mut service);
    let epoch = service.engine().city_epoch();
    service.load_game("slot-1", VERSION).unwrap();
    assert_eq!(service.engine().city_epoch(), epoch + 1);
    assert_eq!(service.engine().state_seq(), 0);
    assert!(!service.has_unsaved_progress());
    clock.advance(INTERVAL_MS);
    assert_eq!(check(&mut service), UNCHANGED);

    fs::write(dir.file("slot-1"), b"truncated").unwrap();
    assert!(service.load_game("slot-1", VERSION).is_err());
    assert!(!service.has_unsaved_progress());
    change(&mut service);
    let before = service.full_snapshot(VERSION).unwrap();
    assert_eq!(
        service.load_game("slot-1", VERSION).unwrap_err().code,
        IpcErrorCode::SaveCorrupted
    );
    assert!(service.has_unsaved_progress());
    assert!(service.save_game("slot-1", VERSION, SAVED_AT).is_err());
    assert!(service.has_unsaved_progress());
    assert_eq!(service.full_snapshot(VERSION).unwrap(), before);

    service.reset([8; 32], "new-city").unwrap();
    assert_eq!(service.engine().city_epoch(), before.city_epoch + 1);
    assert_eq!(service.engine().state_seq(), 0);
    assert!(!service.has_unsaved_progress());
    clock.advance(INTERVAL_MS);
    assert_eq!(check(&mut service), UNCHANGED);
    assert_eq!(dir.entries(), ["slot-1.simsave"]);
}

#[test]
fn payload_load_uses_the_restored_epoch_as_the_baseline() {
    let (dir, clock, mut service) = setup();
    let payload = service.encode_payload().unwrap();
    let epoch = service.engine().city_epoch();
    change(&mut service);
    assert!(service.load_payload(b"truncated").is_err());
    assert!(service.has_unsaved_progress());
    service.load_payload(&payload).unwrap();
    assert_eq!(service.engine().city_epoch(), epoch + 1);
    assert_eq!(service.engine().state_seq(), 0);
    assert!(!service.has_unsaved_progress());
    clock.advance(INTERVAL_MS);
    assert_eq!(check(&mut service), UNCHANGED);
    assert!(dir.entries().is_empty());
}

#[test]
fn paused_pump_checks_without_a_frame_and_repository_switch_keeps_the_deadline() {
    let (original, clock, mut service) = setup();
    let before = service.full_snapshot(VERSION).unwrap();
    clock.advance(INTERVAL_MS);
    assert!(service.pump(VERSION).unwrap().is_none());
    assert_eq!(service.full_snapshot(VERSION).unwrap(), before);
    assert_eq!(check(&mut service), NOT_DUE);

    change(&mut service);
    clock.advance(299_999);
    let replacement = TestDir::new();
    service.set_save_repository(Box::new(replacement.repo()));
    assert!(service.has_unsaved_progress());
    assert_eq!(check(&mut service), NOT_DUE);
    clock.advance(1);
    assert_eq!(
        check(&mut service),
        AutosaveOutcome::Saved {
            slot: "auto-000001".into(),
            pruned: Vec::new(),
        }
    );
    assert!(original.entries().is_empty());
    assert_eq!(replacement.entries(), ["auto-000001.simsave"]);
}
