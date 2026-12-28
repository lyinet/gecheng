//! R6 自动存档。检查窗口只跟随壳层单调时钟，与模拟倍速和存档展示时间无关。

use std::time::Duration;

use sim_core::{save::SaveMetadata, SimEngine};
use sim_protocol::types::{IpcError, IpcErrorCode};

use super::save_repository::{classify_slot, SaveRepoError, SaveRepository, SlotKind};
use super::service::{map_save_repo_error, SimClock};

pub const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(300);
pub const AUTOSAVE_RETENTION_LIMIT: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutosaveOutcome {
    Saved { slot: String, pruned: Vec<String> },
    Skipped(AutosaveSkip),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutosaveSkip {
    NotDue,
    Unchanged,
}

/// 只保存上一次检查时刻与已保存的城市纪元、状态序号。
pub struct AutosaveController {
    last_check_ms: u64,
    last_saved: (u32, u64),
}

fn progress(engine: &SimEngine) -> (u32, u64) {
    (engine.city_epoch(), engine.state_seq())
}

impl AutosaveController {
    pub fn new(clock: &dyn SimClock, engine: &SimEngine) -> Self {
        Self {
            last_check_ms: clock.now_ms(),
            last_saved: progress(engine),
        }
    }

    pub fn has_unsaved_progress(&self, engine: &SimEngine) -> bool {
        progress(engine) != self.last_saved
    }

    /// 手动保存、读档和新建城市只更新进度基线，保留原检查窗口。
    pub fn mark_saved(&mut self, engine: &SimEngine) {
        self.last_saved = progress(engine);
    }

    /// 仅在到期且有进度时取展示元数据。仓储由服务在每次调用时提供。
    /// 每次到期检查都重开窗口。提交前失败保留原基线，裁剪失败保留新档和新基线。
    pub fn run_if_due(
        &mut self,
        clock: &dyn SimClock,
        engine: &SimEngine,
        repository: &mut dyn SaveRepository,
        metadata: impl FnOnce() -> Result<SaveMetadata, IpcError>,
    ) -> Result<AutosaveOutcome, IpcError> {
        let now = clock.now_ms();
        if Duration::from_millis(now.saturating_sub(self.last_check_ms)) < AUTOSAVE_INTERVAL {
            return Ok(AutosaveOutcome::Skipped(AutosaveSkip::NotDue));
        }
        // 失败也等到下一窗口再重试，避免壳层每 50 ms 重复写盘。
        self.last_check_ms = now;
        if !self.has_unsaved_progress(engine) {
            return Ok(AutosaveOutcome::Skipped(AutosaveSkip::Unchanged));
        }

        let metadata = metadata()?;
        let slot = commit_autosave(repository, engine, &metadata)
            .map_err(|error| map_save_repo_error(&error))?;
        // 新档已经原子提交。裁剪失败时保留新档和基线，下次成功提交后再清理。
        self.mark_saved(engine);
        let pruned = prune_autosaves(repository).map_err(|_| IpcError {
            code: IpcErrorCode::SaveIoError,
            message: "自动存档已保存，清理旧自动存档失败".into(),
        })?;
        Ok(AutosaveOutcome::Saved { slot, pruned })
    }
}

fn commit_autosave(
    repository: &mut dyn SaveRepository,
    engine: &SimEngine,
    metadata: &SaveMetadata,
) -> Result<String, SaveRepoError> {
    let slot = repository.next_autosave_slot()?;
    if classify_slot(&slot)? != SlotKind::Autosave {
        return Err(SaveRepoError::InvalidSlot);
    }
    repository.save(&slot, engine, metadata)?;
    Ok(slot)
}

fn prune_autosaves(repository: &dyn SaveRepository) -> Result<Vec<String>, SaveRepoError> {
    let mut slots = repository.list_autosaves()?;
    // 即使仓储误混入手动槽，也不能占用保留名额或进入删除列表。
    slots.retain(|entry| {
        entry.kind == SlotKind::Autosave
            && matches!(classify_slot(&entry.slot), Ok(SlotKind::Autosave))
    });
    let mut pruned = Vec::new();
    for entry in slots.into_iter().skip(AUTOSAVE_RETENTION_LIMIT).rev() {
        if repository.delete_slot(&entry.slot)? {
            pruned.push(entry.slot);
        }
    }
    Ok(pruned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::SimService;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    #[derive(Default)]
    struct Clock(Arc<AtomicU64>);

    impl SimClock for Clock {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::Relaxed)
        }
    }

    #[test]
    fn unchanged_and_failed_checks_each_start_a_new_window() {
        let now = Arc::new(AtomicU64::new(400_000));
        let clock = Clock(Arc::clone(&now));
        let mut service = SimService::new_with_clock([1; 32], "clock", clock).unwrap();
        // 越界的展示时间只应在真正需要保存时触发校验。
        let check = |service: &mut SimService| service.maybe_autosave("test", u64::MAX);
        let not_due = AutosaveOutcome::Skipped(AutosaveSkip::NotDue);
        now.store(699_999, Ordering::Relaxed);
        assert_eq!(check(&mut service).unwrap(), not_due);
        now.store(700_000, Ordering::Relaxed);
        assert_eq!(
            check(&mut service).unwrap(),
            AutosaveOutcome::Skipped(AutosaveSkip::Unchanged)
        );
        assert!(!service.has_unsaved_progress());
        assert!(service.advance_ticks(1).unwrap().is_some());
        assert!(service.has_unsaved_progress());
        now.store(999_999, Ordering::Relaxed);
        assert_eq!(check(&mut service).unwrap(), not_due);
        now.store(1_000_000, Ordering::Relaxed);
        assert_eq!(
            check(&mut service).unwrap_err().code,
            IpcErrorCode::UnsafeIntegerRange
        );
        assert!(service.has_unsaved_progress());
        assert_eq!(check(&mut service).unwrap(), not_due);
    }

    #[test]
    fn equal_sequences_in_different_epochs_are_distinct() {
        let mut engine = SimEngine::new_with_seed([1; 32], "first").unwrap();
        let mut controller = AutosaveController::new(&Clock::default(), &engine);
        engine.replace_city(SimEngine::new_with_seed([2; 32], "second").unwrap());
        assert!(controller.has_unsaved_progress(&engine));
        controller.mark_saved(&engine);
        assert!(!controller.has_unsaved_progress(&engine));
    }
}
