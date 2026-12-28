//! 本地手动存档（tech-architecture §9）。壳层负责文件提交，内核只处理内存中的快照。

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        LazyLock,
    },
};

use regex::bytes::Regex;
use sim_core::{
    save::{
        decode_envelope, encode_envelope, DecodedSave, SaveEnvelopeHeader, SaveError, SaveMetadata,
        MAX_SAVE_PAYLOAD_BYTES, SAVE_HEADER_LEN,
    },
    SimEngine,
};
use thiserror::Error;

/// 0.0.6.0 唯一的手动槽位，对应 slot-1.simsave。
pub const DEFAULT_SLOT: &str = "slot-1";

/// 只从通过完整校验的读回结果构造。保留头和展示信息，调用方无需持有第二份引擎。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReceipt {
    pub slot: String,
    pub header: SaveEnvelopeHeader,
    pub metadata: SaveMetadata,
    pub bytes: u64,
    pub state_hash: String,
}

impl SaveReceipt {
    fn from_decoded(slot: &str, save: DecodedSave) -> Self {
        Self {
            slot: slot.into(),
            bytes: SAVE_HEADER_LEN as u64 + save.header.payload_len,
            header: save.header,
            metadata: save.metadata,
            state_hash: save.engine.compute_state_hash(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoStage {
    CreateDir,
    CreateTemp,
    Write,
    SyncFile,
    ReadBack,
    Replace,
    SyncDir,
    Rollback,
    Read,
    Cleanup,
}

#[derive(Debug, Error)]
pub enum SaveRepoError {
    #[error("此槽位暂无存档")]
    NotFound,
    #[error("存档槽位名称无效")]
    InvalidSlot,
    #[error(transparent)]
    Codec(#[from] SaveError),
    #[error("存档文件操作失败（{stage:?}）：{source}")]
    Io {
        stage: IoStage,
        #[source]
        source: io::Error,
    },
    #[error("存档提交序号已达上限")]
    RevisionOverflow,
}

impl SaveRepoError {
    /// §9.4：玩家提示不包含路径、系统错误或存档原文。
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::NotFound => "此槽位暂无存档",
            Self::InvalidSlot => "存档槽位名称无效",
            Self::Codec(SaveError::LegacyBetaSave { .. } | SaveError::IncompatibleRulesOrData) => {
                "存档来自旧测试版，无法读取"
            }
            Self::Codec(SaveError::UnsupportedFutureVersion { .. }) => {
                "存档来自更高版本，请升级客户端后再读取"
            }
            Self::Codec(_) => "存档已损坏，无法读取",
            Self::Io {
                stage: IoStage::Read,
                ..
            } => "读取存档失败，请检查文件权限",
            Self::Io {
                stage: IoStage::Cleanup,
                ..
            } => "清理存档临时文件失败",
            Self::Io { .. } => "保存失败，请检查磁盘空间和文件权限",
            Self::RevisionOverflow => "存档提交序号已达上限，无法保存",
        }
    }
}

fn io_error(stage: IoStage) -> impl FnOnce(io::Error) -> SaveRepoError {
    move |source| SaveRepoError::Io { stage, source }
}

/// 同一槽位串行提交。调用方提供快照与保存时间，读档只返回独立引擎。
pub trait SaveRepository {
    fn save(
        &mut self,
        slot: &str,
        engine: &SimEngine,
        metadata: &SaveMetadata,
    ) -> Result<SaveReceipt, SaveRepoError>;

    fn load(&self, slot: &str) -> Result<DecodedSave, SaveRepoError>;

    /// 不信任未校验的头部或展示信息，也不切换当前城市。
    fn peek_metadata(&self, slot: &str) -> Result<SaveReceipt, SaveRepoError> {
        self.load(slot)
            .map(|save| SaveReceipt::from_decoded(slot, save))
    }

    /// 启动时、首次保存前调用，返回清理的临时文件数。
    fn cleanup_temp_files(&mut self) -> Result<usize, SaveRepoError>;
}

/// §4.1、§9.1：对规范 JSON 原始字节再检查一次，覆盖展示文本中的认证信息。
/// city_id 也在 payload 中，二进制头里的 SHA-256 摘要不当作文本扫描。
pub fn scan_forbidden_keys(payload: &[u8]) -> Result<(), SaveError> {
    // JSON 中的制表符、换行等已被转义。字段名匹配还要覆盖 snake_case 和 camelCase。
    static FORBIDDEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?ix-u)
            api[_-]?key | sk- | bearer(?:\s|\\[tnrf]|\\u000b) | authorization | ai[_-]?secrets? | quota
            | (?:ai[_-]?)?provider[_-]?config | base[_-]?url
            | city[_-]?epoch | state[_-]?seq | overlay[_-]?rev | pending[_-]?proposals? | replay[_-]?log
            | "(?:[a-z0-9_-]*(?:key|secret|token|password)|enabled|provider|template|model|daily[_-]?limit)"\s*:
        "#).expect("存档禁用字段规则应合法")
    });
    if FORBIDDEN.is_match(payload) {
        return Err(SaveError::InvalidStructure("存档包含禁止内容".into()));
    }
    Ok(())
}

#[derive(Debug)]
pub struct LocalSaveRepository {
    root: PathBuf,
}

impl LocalSaveRepository {
    /// root 为存档专用目录，其中的 .tmp 文件供启动清理。
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 槽位是文件标识符，展示用城市名只进入 metadata。
    pub fn slot_path(&self, slot: &str) -> Result<PathBuf, SaveRepoError> {
        if slot.is_empty()
            || !slot
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(SaveRepoError::InvalidSlot);
        }
        Ok(self.root.join(format!("{slot}.simsave")))
    }

    fn next_revision(&self, slot: &str, city_id: &str) -> Result<u64, SaveRepoError> {
        // 只在槽位为空或换城时从 1 开始。无法验证的旧档保留原样（§9.4）。
        match self.load(slot) {
            Ok(save) if save.header.city_id == city_id => save
                .header
                .revision
                .checked_add(1)
                .ok_or(SaveRepoError::RevisionOverflow),
            Ok(_) | Err(SaveRepoError::NotFound) => Ok(1),
            Err(err) => Err(err),
        }
    }

    fn create_temp(&self, slot: &str) -> Result<(PathBuf, File), SaveRepoError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = self
                .root
                .join(format!(".{slot}.simsave.{}.{id}.tmp", std::process::id()));
            match File::create_new(&path) {
                Ok(file) => return Ok((path, file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(io_error(IoStage::CreateTemp)(e)),
            }
        }
    }

    #[cfg(unix)]
    fn replace(&self, temp: &Path, target: &Path) -> Result<(), SaveRepoError> {
        let dir = File::open(&self.root).map_err(io_error(IoStage::SyncDir))?;
        // rename 成功后旧文件名已被替换。先保留旧 inode，目录刷盘失败时可原子换回。
        let backup = temp.with_extension("previous.tmp");
        let had_previous = match fs::hard_link(target, &backup) {
            Ok(()) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(io_error(IoStage::Replace)(e)),
        };
        if let Err(e) = fs::rename(temp, target) {
            if had_previous {
                let _ = fs::remove_file(backup);
            }
            return Err(io_error(IoStage::Replace)(e));
        }
        if let Err(e) = dir.sync_all() {
            if had_previous {
                fs::rename(backup, target)
            } else {
                fs::remove_file(target)
            }
            .map_err(io_error(IoStage::Rollback))?;
            let _ = dir.sync_all();
            return Err(io_error(IoStage::SyncDir)(e));
        }
        if had_previous {
            let _ = fs::remove_file(backup);
        }
        Ok(())
    }

    #[cfg(not(unix))]
    fn replace(&self, temp: &Path, target: &Path) -> Result<(), SaveRepoError> {
        fs::rename(temp, target).map_err(io_error(IoStage::Replace))
    }
}

impl SaveRepository for LocalSaveRepository {
    fn save(
        &mut self,
        slot: &str,
        engine: &SimEngine,
        metadata: &SaveMetadata,
    ) -> Result<SaveReceipt, SaveRepoError> {
        let target = self.slot_path(slot)?;
        let revision = self.next_revision(slot, &engine.state().city_id)?;
        let bytes = encode_envelope(engine, revision, metadata)?;
        scan_forbidden_keys(&bytes[SAVE_HEADER_LEN..])?;

        fs::create_dir_all(&self.root).map_err(io_error(IoStage::CreateDir))?;
        let (temp, mut file) = self.create_temp(slot)?;
        let result = (|| {
            file.write_all(&bytes).map_err(io_error(IoStage::Write))?;
            file.sync_all().map_err(io_error(IoStage::SyncFile))?;
            drop(file);

            let read_back = read_bounded(&temp, IoStage::ReadBack)?;
            let verified = decode_envelope(&read_back)?;
            if read_back != bytes {
                return Err(io_error(IoStage::ReadBack)(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "读回的存档与写入内容不同",
                )));
            }
            let receipt = SaveReceipt::from_decoded(slot, verified);
            self.replace(&temp, &target)?;
            Ok(receipt)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    fn load(&self, slot: &str) -> Result<DecodedSave, SaveRepoError> {
        let bytes = read_bounded(&self.slot_path(slot)?, IoStage::Read)?;
        let save = decode_envelope(&bytes)?;
        scan_forbidden_keys(&bytes[SAVE_HEADER_LEN..])?;
        Ok(save)
    }

    fn cleanup_temp_files(&mut self) -> Result<usize, SaveRepoError> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(io_error(IoStage::Cleanup)(e)),
        };
        let mut removed = 0;
        for entry in entries {
            let entry = entry.map_err(io_error(IoStage::Cleanup))?;
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "tmp")
                && entry
                    .file_type()
                    .map_err(io_error(IoStage::Cleanup))?
                    .is_file()
            {
                fs::remove_file(path).map_err(io_error(IoStage::Cleanup))?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// 先检查打开的文件，再限制实际读取量。文件增长时多读的一个字节会触发内核的超限错误。
fn read_bounded(path: &Path, stage: IoStage) -> Result<Vec<u8>, SaveRepoError> {
    const MAX_FILE_BYTES: u64 = (SAVE_HEADER_LEN + MAX_SAVE_PAYLOAD_BYTES) as u64;
    let file = File::open(path).map_err(|source| {
        if stage == IoStage::Read && source.kind() == io::ErrorKind::NotFound {
            SaveRepoError::NotFound
        } else {
            SaveRepoError::Io { stage, source }
        }
    })?;
    let len = file.metadata().map_err(io_error(stage))?.len();
    if len > MAX_FILE_BYTES {
        return Err(SaveError::PayloadTooLarge {
            size: usize::try_from(len - SAVE_HEADER_LEN as u64).unwrap_or(usize::MAX),
            max: MAX_SAVE_PAYLOAD_BYTES,
        }
        .into());
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error(stage))?;
    Ok(bytes)
}
