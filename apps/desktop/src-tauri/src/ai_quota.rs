//! 壳层本机配额。每日次数跨城共享，Token 随城累计，均不随存档回滚。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use sim_protocol::types::{AiCityQuotaStatus, AiFallbackReason, AiUsageToday};

#[cfg(debug_assertions)]
const FILE_NAME: &str = "ai-quota.dev.json";
#[cfg(not(debug_assertions))]
const FILE_NAME: &str = "ai-quota.json";

const DEFAULT_TOKEN_LIMIT: u64 = 200_000;

#[derive(Default, Serialize, Deserialize)]
struct CityUsage {
    #[serde(default)]
    tokens_used: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token_limit: Option<u64>,
}

impl CityUsage {
    fn limit(&self) -> u64 {
        self.token_limit.unwrap_or(DEFAULT_TOKEN_LIMIT)
    }
}

#[derive(Serialize, Deserialize)]
struct Quota {
    date: NaiveDate,
    used_today: u32,
    #[serde(default)]
    cities: BTreeMap<String, CityUsage>,
}

impl Quota {
    fn empty(date: NaiveDate) -> Self {
        Self {
            date,
            used_today: 0,
            cities: BTreeMap::new(),
        }
    }

    fn advance_to(&mut self, today: NaiveDate) {
        if today > self.date {
            self.date = today;
            self.used_today = 0;
        }
    }
}

#[derive(Debug)]
pub struct AiQuotaStore {
    dir: PathBuf,
    // 在同一把锁下读取、判断和替换文件。远端请求期间不持锁。
    write_lock: Mutex<()>,
}

impl AiQuotaStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            write_lock: Mutex::new(()),
        }
    }

    fn read(&self) -> io::Result<Quota> {
        let today = Local::now().date_naive();
        let mut quota: Quota = match fs::read(self.dir.join(FILE_NAME)) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| Quota::empty(today)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Quota::empty(today),
            Err(err) => return Err(err),
        };
        quota.advance_to(today);
        Ok(quota)
    }

    fn write(&self, quota: &Quota) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer(&mut temp, quota)?;
        temp.as_file().sync_all()?;
        temp.persist(self.dir.join(FILE_NAME))?;
        Ok(())
    }

    pub fn usage_today(&self, daily_limit: u32) -> io::Result<AiUsageToday> {
        let quota = self.read()?;
        Ok(AiUsageToday {
            date: quota.date.to_string(),
            used_today: quota.used_today,
            daily_limit,
        })
    }

    pub fn city_status(&self, city_id: &str) -> io::Result<AiCityQuotaStatus> {
        let mut quota = self.read()?;
        let city = quota.cities.remove(city_id).unwrap_or_default();
        Ok(AiCityQuotaStatus {
            city_id: city_id.to_owned(),
            tokens_used: city.tokens_used,
            token_limit: city.limit(),
            exhausted: city.tokens_used >= city.limit(),
        })
    }

    pub(crate) fn charge_attempt(
        &self,
        city_id: Option<&str>,
        daily_limit: u32,
    ) -> Result<(), AiFallbackReason> {
        if daily_limit == 0 {
            return Err(AiFallbackReason::NotConfigured);
        }
        let unavailable = |_| AiFallbackReason::ConnectionFailed;
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| AiFallbackReason::ConnectionFailed)?;
        let mut quota = self.read().map_err(unavailable)?;
        if quota.used_today >= daily_limit {
            return Err(AiFallbackReason::DailyQuotaExhausted);
        }
        if let Some(id) = city_id {
            let city = quota.cities.entry(id.to_owned()).or_default();
            if city.tokens_used >= city.limit() {
                return Err(AiFallbackReason::CityQuotaExhausted);
            }
        }
        quota.used_today += 1;
        self.write(&quota).map_err(unavailable)
    }

    pub(crate) fn add_tokens(&self, city_id: &str, tokens: u64) -> Result<(), AiFallbackReason> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| AiFallbackReason::ConnectionFailed)?;
        let mut quota = self
            .read()
            .map_err(|_| AiFallbackReason::ConnectionFailed)?;
        let city = quota.cities.entry(city_id.to_owned()).or_default();
        city.tokens_used = city.tokens_used.saturating_add(tokens);
        self.write(&quota)
            .map_err(|_| AiFallbackReason::ConnectionFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_keeps_daily_count_and_new_day_keeps_city_tokens() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let mut quota = Quota::empty(date);
        quota.used_today = 7;
        quota.cities.entry("a".into()).or_default().tokens_used = 123;
        quota.advance_to(date.pred_opt().unwrap());
        assert_eq!((quota.date, quota.used_today), (date, 7));
        quota.advance_to(date.succ_opt().unwrap());
        assert_eq!(quota.used_today, 0);
        assert_eq!(quota.cities["a"].tokens_used, 123);
    }

    #[test]
    fn corrupt_file_is_read_as_empty_and_replaced_on_first_charge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let store = AiQuotaStore::new(dir.path());
        fs::write(&path, b"{").unwrap();
        assert_eq!(store.usage_today(50).unwrap().used_today, 0);
        let status = store.city_status("a").unwrap();
        assert_eq!(status.tokens_used, 0);
        assert_eq!(status.token_limit, DEFAULT_TOKEN_LIMIT);
        assert_eq!(fs::read(&path).unwrap(), b"{");
        store.charge_attempt(Some("a"), 50).unwrap();
        assert_eq!(store.usage_today(50).unwrap().used_today, 1);
    }

    #[test]
    fn custom_city_limit_survives_a_new_day_and_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let store = AiQuotaStore::new(dir.path());
        let yesterday = Local::now().date_naive().pred_opt().unwrap();
        let record = serde_json::json!({
            "date": yesterday,
            "used_today": 50,
            "cities": {"a": {"tokens_used": 19, "token_limit": 20}}
        });
        let path = dir.path().join(FILE_NAME);
        fs::write(&path, record.to_string()).unwrap();
        assert_eq!(store.usage_today(50).unwrap().used_today, 0);
        assert!(!store.city_status("a").unwrap().exhausted);
        assert_eq!(fs::read_to_string(&path).unwrap(), record.to_string());
        store.charge_attempt(Some("a"), 50).unwrap();
        store.add_tokens("a", 1).unwrap();
        let reopened = AiQuotaStore::new(dir.path());
        let status = reopened.city_status("a").unwrap();
        assert_eq!((status.tokens_used, status.token_limit), (20, 20));
        assert!(status.exhausted);
        assert_eq!(
            reopened.charge_attempt(Some("a"), 50),
            Err(AiFallbackReason::CityQuotaExhausted)
        );
        assert_eq!(reopened.usage_today(50).unwrap().used_today, 1);
    }

    #[test]
    fn daily_budget_is_shared_but_token_limit_is_per_city() {
        let dir = tempfile::tempdir().unwrap();
        let store = AiQuotaStore::new(dir.path());
        assert_eq!(
            store.charge_attempt(Some("a"), 0),
            Err(AiFallbackReason::NotConfigured)
        );
        store.charge_attempt(Some("a"), 2).unwrap();
        store.add_tokens("a", DEFAULT_TOKEN_LIMIT).unwrap();
        assert_eq!(
            store.charge_attempt(Some("a"), 2),
            Err(AiFallbackReason::CityQuotaExhausted)
        );
        store.charge_attempt(Some("b"), 2).unwrap();
        assert_eq!(
            store.charge_attempt(Some("b"), 2),
            Err(AiFallbackReason::DailyQuotaExhausted)
        );
        let reopened = AiQuotaStore::new(dir.path());
        assert_eq!(reopened.usage_today(2).unwrap().used_today, 2);
        assert!(reopened.city_status("a").unwrap().exhausted);
        assert!(!reopened.city_status("b").unwrap().exhausted);
    }
}
