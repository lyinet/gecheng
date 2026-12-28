//! 本地存档（tech-architecture §9）。壳层负责文件提交，内核只处理内存中的快照。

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
pub const DEFAULT_SAVE_SLOT: &str = "slot-1";
/// 旧仓内测试与调用方的兼容别名。
pub const DEFAULT_SLOT: &str = DEFAULT_SAVE_SLOT;
/// 固定的三个手动存档槽位，顺序也是界面展示顺序。
pub const MANUAL_SLOTS: [&str; 3] = ["slot-1", "slot-2", "slot-3"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    Manual,
    Autosave,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotStatus {
    Empty,
    Ready { receipt: Box<SaveReceipt> },
    Corrupt { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotSummary {
    pub slot: String,
    pub kind: SlotKind,
    pub status: SlotStatus,
}

/// 通过完整校验的自动存档展示信息。是否切换城市由玩家决定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackCandidate {
    pub slot: String,
    pub saved_at_unix_ms: u64,
    pub tick: u64,
    pub month: Option<u8>,
}

/// 将序号格式化为规范的自动存档槽位 ID。序号 0 保留为六位零填充形式。
pub fn autosave_slot_id(seq: u64) -> String {
    format!("auto-{seq:06}")
}

fn autosave_sequence(slot: &str) -> Option<u64> {
    let suffix = slot.strip_prefix("auto-")?;
    if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let seq = suffix.parse::<u64>().ok()?;
    (autosave_slot_id(seq) == slot).then_some(seq)
}

/// 只接受三个手动槽位和规范的自动存档槽位 ID。
pub fn classify_slot(slot: &str) -> Result<SlotKind, SaveRepoError> {
    if MANUAL_SLOTS.contains(&slot) {
        return Ok(SlotKind::Manual);
    }
    if autosave_sequence(slot).is_some() {
        return Ok(SlotKind::Autosave);
    }
    Err(SaveRepoError::InvalidSlot)
}

/// 只从通过完整校验的读回结果构造。保留头和展示信息，调用方无需持有第二份引擎。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReceipt {
    pub slot: String,
    pub header: SaveEnvelopeHeader,
    pub metadata: SaveMetadata,
    pub tick: u64,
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
            tick: save.engine.hud_snapshot().tick,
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

fn unsupported_operation(stage: IoStage) -> SaveRepoError {
    io_error(stage)(io::ErrorKind::Unsupported.into())
}

/// 同一槽位串行提交。调用方提供快照与保存时间，读档只返回独立引擎。
pub trait SaveRepository: Send {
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

    /// 分配一个新的自动存档槽位。仅支持手动存档的仓储默认拒绝轮转。
    fn next_autosave_slot(&self) -> Result<String, SaveRepoError> {
        Err(unsupported_operation(IoStage::Read))
    }

    /// 按固定的展示顺序列出三个手动槽位。
    fn list_manual_slots(&self) -> Result<Vec<SlotSummary>, SaveRepoError> {
        Err(unsupported_operation(IoStage::Read))
    }

    /// 按序号从新到旧列出自动存档。
    fn list_autosaves(&self) -> Result<Vec<SlotSummary>, SaveRepoError> {
        Err(unsupported_operation(IoStage::Read))
    }

    /// 删除指定槽位，返回是否实际删除了文件。
    fn delete_slot(&self, _slot: &str) -> Result<bool, SaveRepoError> {
        Err(unsupported_operation(IoStage::Cleanup))
    }

    /// 启动时、首次保存前调用，返回清理的临时文件数。
    fn cleanup_temp_files(&mut self) -> Result<usize, SaveRepoError>;
}

/// 按仓储提供的顺序寻找最近的可用自动存档，排除本次读档失败的目标。
pub fn find_fallback_autosave(
    repository: &dyn SaveRepository,
    exclude_slot: Option<&str>,
) -> Result<Option<FallbackCandidate>, SaveRepoError> {
    let autosaves = repository.list_autosaves()?;
    Ok(fallback_from_autosaves(
        repository,
        &autosaves,
        exclude_slot,
    ))
}

/// 列表查询可以复用已经枚举的槽位。文件可能在枚举后变化，推荐前仍需完整解码。
pub(crate) fn fallback_from_autosaves(
    repository: &dyn SaveRepository,
    autosaves: &[SlotSummary],
    exclude_slot: Option<&str>,
) -> Option<FallbackCandidate> {
    autosaves.iter().find_map(|entry| {
        if Some(entry.slot.as_str()) == exclude_slot
            || entry.kind != SlotKind::Autosave
            || !matches!(classify_slot(&entry.slot), Ok(SlotKind::Autosave))
        {
            return None;
        }
        let save = repository.load(&entry.slot).ok()?;
        let hud = save.engine.hud_snapshot();
        Some(FallbackCandidate {
            slot: entry.slot.clone(),
            saved_at_unix_ms: save.metadata.updated_at,
            tick: hud.tick,
            month: Some(hud.month),
        })
    })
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
    #[cfg(test)]
    fault: tests::Fault,
}

impl LocalSaveRepository {
    /// root 为存档专用目录，其中的 .tmp 文件供启动清理。
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            #[cfg(test)]
            fault: tests::Fault::None,
        }
    }

    /// 槽位是文件标识符，展示用城市名只进入 metadata。
    pub fn slot_path(&self, slot: &str) -> Result<PathBuf, SaveRepoError> {
        classify_slot(slot)?;
        Ok(self.root.join(format!("{slot}.simsave")))
    }

    fn slot_summary(&self, slot: &str, kind: SlotKind) -> SlotSummary {
        let status = match self.load(slot) {
            Ok(save) => SlotStatus::Ready {
                receipt: Box::new(SaveReceipt::from_decoded(slot, save)),
            },
            Err(SaveRepoError::NotFound) if kind == SlotKind::Manual => SlotStatus::Empty,
            Err(error) => SlotStatus::Corrupt {
                message: error.user_message().into(),
            },
        };
        SlotSummary {
            slot: slot.into(),
            kind,
            status,
        }
    }

    fn read_directory(&self) -> Result<Option<fs::ReadDir>, SaveRepoError> {
        match fs::read_dir(&self.root) {
            Ok(entries) => Ok(Some(entries)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_error(IoStage::Read)(error)),
        }
    }

    /// 返回比目录中现有最大自动存档序号大一的槽位 ID。
    pub fn next_autosave_slot(&self) -> Result<String, SaveRepoError> {
        let Some(entries) = self.read_directory()? else {
            return Ok(autosave_slot_id(1));
        };
        let mut maximum = None;
        for entry in entries {
            let entry = entry.map_err(io_error(IoStage::Read))?;
            if !entry
                .file_type()
                .map_err(io_error(IoStage::Read))?
                .is_file()
            {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(slot) = name.strip_suffix(".simsave") else {
                continue;
            };
            if let Some(sequence) = autosave_sequence(slot) {
                maximum = Some(maximum.map_or(sequence, |current: u64| current.max(sequence)));
            }
        }
        let next = match maximum {
            None => 1,
            Some(sequence) => sequence
                .checked_add(1)
                .ok_or(SaveRepoError::RevisionOverflow)?,
        };
        Ok(autosave_slot_id(next))
    }

    /// 按固定顺序列出三个手动槽位。单个槽位的损坏只影响该槽的状态。
    pub fn list_manual_slots(&self) -> Result<Vec<SlotSummary>, SaveRepoError> {
        let Some(entries) = self.read_directory()? else {
            return Ok(MANUAL_SLOTS
                .into_iter()
                .map(|slot| SlotSummary {
                    slot: slot.into(),
                    kind: SlotKind::Manual,
                    status: SlotStatus::Empty,
                })
                .collect());
        };
        for entry in entries {
            entry.map_err(io_error(IoStage::Read))?;
        }
        Ok(MANUAL_SLOTS
            .into_iter()
            .map(|slot| self.slot_summary(slot, SlotKind::Manual))
            .collect())
    }

    /// 按序号从新到旧列出规范命名的自动存档，损坏文件也保留在列表中。
    pub fn list_autosaves(&self) -> Result<Vec<SlotSummary>, SaveRepoError> {
        let Some(entries) = self.read_directory()? else {
            return Ok(Vec::new());
        };
        let mut slots = Vec::new();
        for entry in entries {
            let entry = entry.map_err(io_error(IoStage::Read))?;
            if !entry
                .file_type()
                .map_err(io_error(IoStage::Read))?
                .is_file()
            {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(slot) = name.strip_suffix(".simsave") else {
                continue;
            };
            let Some(sequence) = autosave_sequence(slot) else {
                continue;
            };
            slots.push((sequence, slot.to_owned()));
        }
        slots.sort_by_key(|(sequence, _)| std::cmp::Reverse(*sequence));
        Ok(slots
            .into_iter()
            .map(|(_, slot)| self.slot_summary(&slot, SlotKind::Autosave))
            .collect())
    }

    /// 删除一个槽位对应的普通存档文件。
    pub fn delete_slot(&self, slot: &str) -> Result<bool, SaveRepoError> {
        let path = self.slot_path(slot)?;
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(io_error(IoStage::Read)(error)),
        };
        if !metadata.file_type().is_file() {
            return Ok(false);
        }
        match fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(io_error(IoStage::Cleanup)(error)),
        }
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

    /// 只包裹提交操作，失败后的清理和回滚始终走真实文件系统。
    #[inline]
    fn commit_io<T>(
        &self,
        stage: IoStage,
        operation: impl FnOnce() -> io::Result<T>,
    ) -> Result<T, SaveRepoError> {
        #[cfg(test)]
        let operation = || {
            self.fault.check(stage)?;
            operation()
        };
        operation().map_err(io_error(stage))
    }

    fn create_temp(&self, slot: &str) -> Result<(PathBuf, File), SaveRepoError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = self
                .root
                .join(format!(".{slot}.simsave.{}.{id}.tmp", std::process::id()));
            match self.commit_io(IoStage::CreateTemp, || File::create_new(&path)) {
                Ok(file) => return Ok((path, file)),
                Err(SaveRepoError::Io { source, .. })
                    if source.kind() == io::ErrorKind::AlreadyExists =>
                {
                    continue
                }
                Err(e) => return Err(e),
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
        if let Err(e) = self.commit_io(IoStage::Replace, || fs::rename(temp, target)) {
            if had_previous {
                let _ = fs::remove_file(backup);
            }
            return Err(e);
        }
        if let Err(e) = self.commit_io(IoStage::SyncDir, || dir.sync_all()) {
            if had_previous {
                fs::rename(backup, target)
            } else {
                fs::remove_file(target)
            }
            .map_err(io_error(IoStage::Rollback))?;
            let _ = dir.sync_all();
            return Err(e);
        }
        if had_previous {
            let _ = fs::remove_file(backup);
        }
        Ok(())
    }

    #[cfg(not(unix))]
    fn replace(&self, temp: &Path, target: &Path) -> Result<(), SaveRepoError> {
        self.commit_io(IoStage::Replace, || fs::rename(temp, target))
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
            self.commit_io(IoStage::Write, || {
                #[cfg(test)]
                self.fault.write_prefix(&mut file, &bytes)?;
                file.write_all(&bytes)
            })?;
            self.commit_io(IoStage::SyncFile, || file.sync_all())?;
            drop(file);

            #[cfg(test)]
            self.fault.alter_temp(&temp);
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

    fn next_autosave_slot(&self) -> Result<String, SaveRepoError> {
        LocalSaveRepository::next_autosave_slot(self)
    }

    fn list_manual_slots(&self) -> Result<Vec<SlotSummary>, SaveRepoError> {
        LocalSaveRepository::list_manual_slots(self)
    }

    fn list_autosaves(&self) -> Result<Vec<SlotSummary>, SaveRepoError> {
        LocalSaveRepository::list_autosaves(self)
    }

    fn delete_slot(&self, slot: &str) -> Result<bool, SaveRepoError> {
        LocalSaveRepository::delete_slot(self, slot)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_classification_accepts_only_canonical_names() {
        assert_eq!(autosave_slot_id(0), "auto-000000");
        assert!(matches!(
            classify_slot("auto-000000"),
            Ok(SlotKind::Autosave)
        ));
        for slot in MANUAL_SLOTS {
            assert!(matches!(classify_slot(slot), Ok(SlotKind::Manual)));
        }
        for (sequence, slot) in [
            (1, "auto-000001"),
            (42, "auto-000042"),
            (1_000_000, "auto-1000000"),
        ] {
            assert_eq!(autosave_slot_id(sequence), slot);
            assert!(matches!(classify_slot(slot), Ok(SlotKind::Autosave)));
        }

        for slot in [
            "",
            "slot-0",
            "slot-01",
            "slot-4",
            "auto-1",
            "auto-0000001",
            "auto-",
            "auto-000001-",
            ".",
            "..",
            "../x",
            "nested/slot",
            r"nested\slot",
            "slot 1",
            "Slot-1",
            "auto-00000A",
            "auto-000000\0",
        ] {
            assert!(
                matches!(classify_slot(slot), Err(SaveRepoError::InvalidSlot)),
                "{slot:?}"
            );
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Fault {
        None,
        Io(IoStage),
        PartialWrite,
        MissingTemp,
        BadMagic,
        DifferentEnvelope,
    }

    impl Fault {
        pub(super) fn check(self, stage: IoStage) -> io::Result<()> {
            if self == Self::Io(stage) {
                return Err(io::Error::other("注入故障 /saves/slot-1.simsave"));
            }
            Ok(())
        }

        pub(super) fn write_prefix(self, file: &mut File, bytes: &[u8]) -> io::Result<()> {
            if self == Self::PartialWrite {
                file.write_all(&bytes[..SAVE_HEADER_LEN])?;
                return Err(io::Error::other("写完存档头后失败"));
            }
            Ok(())
        }

        // 在文件关闭后干预磁盘内容，走真实的有界读取、解码和逐字节比对。
        pub(super) fn alter_temp(self, temp: &Path) {
            match self {
                Self::MissingTemp => fs::remove_file(temp).unwrap(),
                Self::BadMagic => File::options()
                    .write(true)
                    .open(temp)
                    .unwrap()
                    .write_all(b"!")
                    .unwrap(),
                Self::DifferentEnvelope => {
                    // 同一城市、序号和长度，只改保存时间并重新封装，仍能通过完整解码。
                    let original = fs::read(temp).unwrap();
                    let mut save = decode_envelope(&original).unwrap();
                    save.metadata.updated_at += 1;
                    let other = encode_envelope(&save.engine, save.header.revision, &save.metadata)
                        .unwrap();
                    assert_eq!(other.len(), original.len());
                    fs::write(temp, other).unwrap();
                }
                _ => {}
            }
        }

        fn assert_error(self, err: &SaveRepoError) {
            let message = err.user_message();
            assert!(!message.trim().is_empty());
            assert!(!message.contains(['/', '\\']) && !message.contains("slot-1.simsave"));
            let (expected_stage, expected_kind) = match self {
                Self::Io(stage) => (stage, io::ErrorKind::Other),
                Self::PartialWrite => (IoStage::Write, io::ErrorKind::Other),
                Self::MissingTemp => (IoStage::ReadBack, io::ErrorKind::NotFound),
                Self::DifferentEnvelope => (IoStage::ReadBack, io::ErrorKind::InvalidData),
                Self::BadMagic => {
                    assert!(matches!(err, SaveRepoError::Codec(SaveError::InvalidMagic)));
                    return;
                }
                Self::None => panic!("未指定故障"),
            };
            let SaveRepoError::Io { stage, source } = err else {
                panic!("{self:?} 应返回 IO 错误，实际为 {err:?}");
            };
            assert_eq!((*stage, source.kind()), (expected_stage, expected_kind));
        }
    }

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("gecheng-commit-{}-{id}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> (SimEngine, SaveMetadata) {
        let city = SimEngine::new_with_seed([6; 32], "city-6").unwrap();
        let meta = SaveMetadata {
            city_name: "滨水新城".into(),
            updated_at: 1_800_000_000_000,
            display_version: "0.0.6.0".into(),
            map_preset: "plain".into(),
        };
        (city, meta)
    }

    #[test]
    fn fallback_rechecks_listed_saves_and_excludes_the_failed_target() {
        let dir = TestDir::new();
        let mut repo = LocalSaveRepository::new(&dir.0);
        let (mut city, meta) = fixture();
        city.step_ticks(3);
        let hud = city.hud_snapshot();
        repo.save("auto-000001", &city, &meta).unwrap();
        city.step_ticks(1);
        repo.save("auto-000002", &city, &meta).unwrap();
        let listed = repo.list_autosaves().unwrap();
        assert!(matches!(listed[0].status, SlotStatus::Ready { .. }));

        // 枚举后仅改动最新档的 payload，保留原头部和长度。
        let path = repo.slot_path("auto-000002").unwrap();
        let mut bytes = fs::read(&path).unwrap();
        bytes[SAVE_HEADER_LEN] ^= 1;
        fs::write(path, bytes).unwrap();
        assert_eq!(
            fallback_from_autosaves(&repo, &listed, None),
            Some(FallbackCandidate {
                slot: "auto-000001".into(),
                saved_at_unix_ms: meta.updated_at,
                tick: hud.tick,
                month: Some(hud.month),
            })
        );
        assert_eq!(
            find_fallback_autosave(&repo, Some("auto-000001")).unwrap(),
            None
        );
    }

    fn assert_unchanged(repo: &LocalSaveRepository, before: &[u8], revision: u64) {
        assert!(fs::read(repo.root.join("slot-1.simsave")).unwrap() == before);
        assert_eq!(repo.load(DEFAULT_SLOT).unwrap().header.revision, revision);
        assert_eq!(fs::read_dir(&repo.root).unwrap().count(), 1);
    }

    fn check_failure(fault: Fault) {
        let dir = TestDir::new();
        let mut repo = LocalSaveRepository::new(&dir.0);
        let (mut city, meta) = fixture();

        // 空槽失败后的正常重试，同时为下一轮覆盖保存准备旧档。
        for revision in [0, 1] {
            let before = (revision != 0).then(|| fs::read(dir.0.join("slot-1.simsave")).unwrap());
            repo.fault = fault;
            let err = repo.save(DEFAULT_SLOT, &city, &meta).unwrap_err();
            fault.assert_error(&err);
            if let Some(bytes) = before {
                assert_unchanged(&repo, &bytes, revision);
            } else {
                assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
                assert!(matches!(
                    repo.load(DEFAULT_SLOT),
                    Err(SaveRepoError::NotFound)
                ));
            }

            repo.fault = Fault::None;
            let retry = repo.save(DEFAULT_SLOT, &city, &meta).unwrap();
            assert_eq!(retry.header.revision, revision + 1);
            assert_eq!(repo.load(DEFAULT_SLOT).unwrap().header, retry.header);
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
            city.step_ticks(1);
        }
    }

    #[test]
    fn create_temp_failure_is_atomic() {
        check_failure(Fault::Io(IoStage::CreateTemp));
    }

    #[test]
    fn write_failure_is_atomic() {
        check_failure(Fault::Io(IoStage::Write));
    }

    #[test]
    fn partial_write_failure_is_atomic() {
        check_failure(Fault::PartialWrite);
    }

    #[test]
    fn file_sync_failure_is_atomic() {
        check_failure(Fault::Io(IoStage::SyncFile));
    }

    #[test]
    fn read_back_io_failure_is_atomic() {
        check_failure(Fault::MissingTemp);
    }

    #[test]
    fn read_back_decode_failure_is_atomic() {
        check_failure(Fault::BadMagic);
    }

    #[test]
    fn valid_but_different_read_back_is_rejected_atomically() {
        check_failure(Fault::DifferentEnvelope);
    }

    #[test]
    fn rename_failure_is_atomic() {
        check_failure(Fault::Io(IoStage::Replace));
    }

    #[cfg(unix)]
    #[test]
    fn directory_sync_failure_rolls_back_rename() {
        check_failure(Fault::Io(IoStage::SyncDir));
    }

    #[test]
    fn restart_discards_uncommitted_save_and_previous_backup() {
        let dir = TestDir::new();
        let mut repo = LocalSaveRepository::new(&dir.0);
        let (city, meta) = fixture();
        let committed = repo.save(DEFAULT_SLOT, &city, &meta).unwrap();
        let path = dir.0.join("slot-1.simsave");
        let before = fs::read(&path).unwrap();

        // 模拟已备份旧档、尚未 rename 时崩溃。临时档完整且序号更高也不能被采纳。
        let (temp, mut file) = repo.create_temp(DEFAULT_SLOT).unwrap();
        file.write_all(&encode_envelope(&city, 2, &meta).unwrap())
            .unwrap();
        drop(file);
        let backup = temp.with_extension("previous.tmp");
        #[cfg(unix)]
        fs::hard_link(&path, backup).unwrap();
        #[cfg(not(unix))]
        fs::write(backup, &before).unwrap();

        let mut restarted = LocalSaveRepository::new(&dir.0);
        assert_eq!(restarted.cleanup_temp_files().unwrap(), 2);
        assert_eq!(restarted.cleanup_temp_files().unwrap(), 0);
        assert_unchanged(&restarted, &before, committed.header.revision);
    }
}
