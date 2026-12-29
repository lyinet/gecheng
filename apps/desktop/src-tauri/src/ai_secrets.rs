//! 本机 AI 配置和密钥（tech-architecture §7.5）。文件与城市存档相互独立。

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sim_protocol::types::{AiConfigUpdateRequest, AiConfigView, AiProviderConfig};
use thiserror::Error;

#[cfg(debug_assertions)]
const FILE_NAME: &str = "ai-secrets.dev.json";
#[cfg(not(debug_assertions))]
const FILE_NAME: &str = "ai-secrets.json";

/// 只保留错误类别，避免 JSON 解析错误携带文件中的原文。
#[derive(Debug, Error)]
pub enum AiSecretsError {
    #[error("API Key 不能为空或全为空白")]
    InvalidKey,
    #[error("每日限额应在 0–200 之间")]
    InvalidDailyLimit,
    #[error("本机 AI 密钥文件无效")]
    InvalidFile,
    #[error("本机 AI 密钥文件读写失败（{0:?}）")]
    Io(io::ErrorKind),
    #[error("无法取得本机 AI 密钥文件写锁")]
    LockPoisoned,
}

impl From<io::Error> for AiSecretsError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

impl From<serde_json::Error> for AiSecretsError {
    fn from(error: serde_json::Error) -> Self {
        match error.io_error_kind() {
            Some(kind) => Self::Io(kind),
            None => Self::InvalidFile,
        }
    }
}

/// 仅供壳层内部使用。含明文密钥，刻意不实现 Debug。
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct StoredAiConfig {
    pub(crate) config: AiProviderConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) api_key: Option<String>,
}

impl StoredAiConfig {
    fn into_view(self) -> AiConfigView {
        AiConfigView {
            config: self.config,
            key_configured: self.api_key.is_some(),
        }
    }
}

pub struct AiSecretsStore {
    dir: PathBuf,
    pub(crate) quota: crate::ai_quota::AiQuotaStore,
    // 串行化读改写，防止仅更新配置时写回刚被清除的密钥。
    write_lock: Mutex<()>,
}

// 让网关测试复用私有的密钥文件名和落盘结构。
#[cfg(all(test, debug_assertions))]
#[path = "../tests/v00130_ai_gateway/smoke.rs"]
mod v00130_ai_gateway;

#[cfg(all(test, debug_assertions))]
#[path = "../tests/v00131_ai_rewrite/smoke.rs"]
mod v00131_ai_rewrite;

impl AiSecretsStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        Self {
            quota: crate::ai_quota::AiQuotaStore::new(&dir),
            dir,
            write_lock: Mutex::new(()),
        }
    }

    /// 第二项为本次读取时修复文件权限的警告。
    pub fn load_view(&self) -> Result<(AiConfigView, Option<&'static str>), AiSecretsError> {
        let (stored, warning) = self.read_with_key()?;
        Ok((stored.into_view(), warning))
    }

    /// 缺省密钥时保留原值，显式传入空白密钥时拒绝整次更新。
    pub fn save(
        &self,
        request: AiConfigUpdateRequest,
    ) -> Result<(AiConfigView, Option<&'static str>), AiSecretsError> {
        if request.config.daily_limit > AiProviderConfig::MAX_DAILY_LIMIT {
            return Err(AiSecretsError::InvalidDailyLimit);
        }
        if is_blank_key(request.api_key.as_deref()) {
            return Err(AiSecretsError::InvalidKey);
        }
        self.update(|stored| {
            stored.config = request.config;
            if let Some(key) = request.api_key {
                stored.api_key = Some(key);
            }
            true
        })
    }

    /// 保留供应商配置。未配置密钥时无需创建或重写文件。
    pub fn clear_key(&self) -> Result<(AiConfigView, Option<&'static str>), AiSecretsError> {
        self.update(|stored| stored.api_key.take().is_some())
    }

    fn update(
        &self,
        change: impl FnOnce(&mut StoredAiConfig) -> bool,
    ) -> Result<(AiConfigView, Option<&'static str>), AiSecretsError> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| AiSecretsError::LockPoisoned)?;
        let (mut stored, warning) = self.read_with_key()?;
        if change(&mut stored) {
            self.write_file(&stored)?;
        }
        Ok((stored.into_view(), warning))
    }

    /// 网关从同一文件读取配置和密钥，避免两次读取之间切换供应商。
    pub(crate) fn read_with_key(
        &self,
    ) -> Result<(StoredAiConfig, Option<&'static str>), AiSecretsError> {
        let path = self.dir.join(FILE_NAME);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((StoredAiConfig::default(), None));
            }
            Err(error) => return Err(error.into()),
        };
        if !metadata.is_file() {
            return Err(AiSecretsError::InvalidFile);
        }

        let file = File::open(path)?;
        #[cfg(unix)]
        let warning = secure_for_read(&file, &metadata)?;
        #[cfg(not(unix))]
        let warning = None;

        let stored: StoredAiConfig = serde_json::from_reader(BufReader::new(file))?;
        if is_blank_key(stored.api_key.as_deref()) {
            return Err(AiSecretsError::InvalidFile);
        }
        Ok((stored, warning))
    }

    fn create_temp(&self) -> Result<(PathBuf, File), AiSecretsError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);

        let pid = std::process::id();
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = self.dir.join(format!(".{FILE_NAME}.{pid}.{id}.tmp"));
            match options.open(&path) {
                Ok(file) => return Ok((path, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn write_file(&self, stored: &StoredAiConfig) -> Result<(), AiSecretsError> {
        fs::create_dir_all(&self.dir)?;
        let (temp, mut file) = self.create_temp()?;
        let result = (|| {
            // D-T-44：即使 umask 去掉了所有者权限，也要在写入首字节前设为 0600。
            #[cfg(unix)]
            set_private_permissions(&file)?;
            file.write_all(&serde_json::to_vec(stored)?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, self.dir.join(FILE_NAME))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

fn is_blank_key(key: Option<&str>) -> bool {
    key.is_some_and(|value| value.trim().is_empty())
}

#[cfg(unix)]
fn set_private_permissions(file: &File) -> Result<(), AiSecretsError> {
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    if file.metadata()?.mode() & 0o7777 != 0o600 {
        return Err(AiSecretsError::Io(io::ErrorKind::PermissionDenied));
    }
    Ok(())
}

#[cfg(unix)]
fn secure_for_read(
    file: &File,
    expected: &fs::Metadata,
) -> Result<Option<&'static str>, AiSecretsError> {
    // 在打开的文件上核对身份、收紧权限，避免误改链接目标或已被替换的文件。
    let actual = file.metadata()?;
    if actual.dev() != expected.dev() || actual.ino() != expected.ino() || actual.nlink() != 1 {
        return Err(AiSecretsError::InvalidFile);
    }
    let mode = actual.mode() & 0o7777;
    if mode & !0o600 == 0 {
        return Ok(None);
    }
    set_private_permissions(file)?;
    Ok(Some("本机 AI 密钥文件权限过宽，已收紧为 0600。"))
}
