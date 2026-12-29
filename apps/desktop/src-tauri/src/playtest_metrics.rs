//! 本机试玩统计。仅把按局汇总的数值、布尔值和开始日期写入独立文件。

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use sim_protocol::{AdvisorMode, MonthRecord, ProposalHistoryEntry, ProposalResult};

use crate::service::{SimClock, SystemSimClock};

const FILE_NAME: &str = "playtest-metrics.json";
const SCHEMA_VERSION: u32 = 1;
const FLUSH_INTERVAL_MS: u64 = 30_000;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaytestMetrics {
    schema_version: u32,
    sessions: Vec<PlaytestSession>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaytestSession {
    started_on: String,
    duration_real_seconds: u64,
    duration_ticks: u64,
    first_resident: Option<Elapsed>,
    first_monthly_profit: Option<Elapsed>,
    bankruptcy_count: u64,
    ai_calls_remote: u64,
    ai_calls_local: u64,
    proposals_shelved: u64,
    key_configured: bool,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Elapsed {
    real_seconds: u64,
    ticks: u64,
}

/// 只借用本次观察需要的状态。历史条目和提案 ID 均不进入文件模型。
pub(crate) struct Observation<'a> {
    pub tick: u64,
    pub population: i32,
    pub treasury_cents: i64,
    pub monthly_records: &'a [MonthRecord],
    pub proposal_history: &'a [ProposalHistoryEntry],
}

struct Baseline {
    started_ms: u64,
    started_tick: u64,
    last_flush_ms: u64,
    treasury_positive: bool,
    shelved: HashSet<u64>,
}

pub struct PlaytestRecorder {
    dir: PathBuf,
    metrics: Option<PlaytestMetrics>,
    active: Option<Baseline>,
    clock: Box<dyn SimClock>,
    today: Box<dyn Fn() -> NaiveDate + Send>,
    key_configured: Box<dyn Fn() -> bool + Send>,
}

impl PlaytestRecorder {
    pub fn new(
        dir: impl Into<PathBuf>,
        key_configured: impl Fn() -> bool + Send + 'static,
    ) -> Self {
        Self::with_clock(dir, key_configured, SystemSimClock::new(), || {
            Local::now().date_naive()
        })
    }

    pub fn with_clock(
        dir: impl Into<PathBuf>,
        key_configured: impl Fn() -> bool + Send + 'static,
        clock: impl SimClock + 'static,
        today: impl Fn() -> NaiveDate + Send + 'static,
    ) -> Self {
        let dir = dir.into();
        Self {
            metrics: read_metrics(&dir),
            dir,
            active: None,
            clock: Box::new(clock),
            today: Box::new(today),
            key_configured: Box::new(key_configured),
        }
    }

    /// 首次观察即进入地图。已载入的居民和盈利月用时为零，既有搁置只建基线。
    pub(crate) fn observe(&mut self, state: Observation<'_>) {
        let Some(metrics) = &mut self.metrics else {
            return;
        };
        let now = self.clock.now_ms();
        let entering = self.active.is_none();
        let active = self.active.get_or_insert_with(|| {
            metrics.sessions.push(PlaytestSession {
                started_on: (self.today)().to_string(),
                ..PlaytestSession::default()
            });
            Baseline {
                started_ms: now,
                started_tick: state.tick,
                last_flush_ms: now,
                treasury_positive: state.treasury_cents > 0,
                shelved: HashSet::new(),
            }
        });
        let Some(session) = metrics.sessions.last_mut() else {
            return;
        };
        let elapsed = Elapsed {
            real_seconds: now.saturating_sub(active.started_ms) / 1000,
            ticks: state.tick.saturating_sub(active.started_tick),
        };
        session.duration_real_seconds = elapsed.real_seconds;
        session.duration_ticks = elapsed.ticks;
        if state.population > 0 {
            session.first_resident.get_or_insert(elapsed);
        }
        if session.first_monthly_profit.is_none()
            && state
                .monthly_records
                .iter()
                .any(|month| month.net_cents > 0)
        {
            session.first_monthly_profit = Some(elapsed);
        }
        if active.treasury_positive && state.treasury_cents <= 0 {
            session.bankruptcy_count += 1;
        }
        active.treasury_positive = state.treasury_cents > 0;
        for entry in state.proposal_history {
            if entry.result == ProposalResult::Shelved
                && active.shelved.insert(entry.proposal_id)
                && !entering
            {
                session.proposals_shelved += 1;
            }
        }
        if entering || now.saturating_sub(active.last_flush_ms) >= FLUSH_INTERVAL_MS {
            self.flush(now);
        }
    }

    pub(crate) fn finish(&mut self) {
        if self.active.is_some() {
            self.flush(self.clock.now_ms());
            self.active = None;
        }
    }

    /// 后台请求可能跨越切城。只在内存里保存发起时的局序号。
    pub(crate) fn current_index(&self) -> Option<usize> {
        self.active.as_ref()?;
        self.metrics.as_ref()?.sessions.len().checked_sub(1)
    }

    pub(crate) fn count_ai(&mut self, index: usize, mode: &AdvisorMode) {
        if let Some(session) = self
            .metrics
            .as_mut()
            .and_then(|m| m.sessions.get_mut(index))
        {
            match mode {
                AdvisorMode::RemoteLlm => session.ai_calls_remote += 1,
                AdvisorMode::LocalRules => session.ai_calls_local += 1,
            }
            // 回答可能在暂停期间或切城后返回，无需等待下一次轮询。
            self.flush(self.clock.now_ms());
        }
    }

    fn flush(&mut self, now: u64) {
        let Some(metrics) = &mut self.metrics else {
            return;
        };
        if let (Some(active), Some(session)) = (&mut self.active, metrics.sessions.last_mut()) {
            active.last_flush_ms = now;
            session.duration_real_seconds = now.saturating_sub(active.started_ms) / 1000;
            session.key_configured = (self.key_configured)();
        }
        let _ = write_metrics(&self.dir, metrics);
    }
}

impl Drop for PlaytestRecorder {
    fn drop(&mut self) {
        self.finish();
    }
}

// 缺失才新建。无法读取、格式损坏或版本未知时停写，保留原文件。
fn read_metrics(dir: &Path) -> Option<PlaytestMetrics> {
    match fs::read(dir.join(FILE_NAME)) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Some(PlaytestMetrics {
            schema_version: SCHEMA_VERSION,
            sessions: Vec::new(),
        }),
        Err(_) => None,
        Ok(bytes) => {
            let metrics: PlaytestMetrics = serde_json::from_slice(&bytes).ok()?;
            let valid = metrics.schema_version == SCHEMA_VERSION
                && metrics.sessions.iter().all(|session| {
                    let date = &session.started_on;
                    date.len() == 10
                        && date
                            .parse::<NaiveDate>()
                            .is_ok_and(|d| d.to_string() == *date)
                });
            valid.then_some(metrics)
        }
    }
}

fn write_metrics(dir: &Path, metrics: &PlaytestMetrics) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec(metrics)?;
    let (temp, mut file) = loop {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!(".playtest-metrics.{}.{id}.tmp", std::process::id()));
        match File::create_new(&temp) {
            Ok(file) => break (temp, file),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    };
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, dir.join(FILE_NAME))
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
#[path = "../tests/v00140_playtest_metrics/recorder.rs"]
mod tests;
