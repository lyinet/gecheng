//! 本机诊断包。条目名由壳层生成，整个归档通过扫描后才创建临时文件。

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use regex::bytes::Regex;
use serde_json::json;

use crate::ai_secrets::AiSecretsStore;
use crate::save_repository::{LocalSaveRepository, SlotKind, SlotStatus};

const METRICS: &str = "playtest-metrics.json";
const LOG_LIMIT: u64 = 4 * 1024 * 1024;
const LOG_BUDGET: u64 = 32 * 1024 * 1024;
const TOO_LARGE: &str = "诊断包超出 ZIP 大小限制";
type ExportResult<T> = Result<T, &'static str>;

pub(crate) struct ExportPaths {
    pub(crate) data: PathBuf,
    pub(crate) saves: PathBuf,
    pub(crate) logs: Option<PathBuf>,
}

pub fn export_for_http(
    data: PathBuf,
    saves: PathBuf,
    target: &Path,
    current_city: &str,
) -> ExportResult<u64> {
    ExportPaths {
        data,
        saves,
        logs: None,
    }
    .export(target, current_city)
}

/// 只在导出失败时匹配扫描器的类别，避免在桥接层复制规则表。
pub fn is_scan_category(message: &str) -> bool {
    matches!(message, "已配置密钥" | "城市名")
        || Scanner::new(None, Vec::new()).is_ok_and(|scanner| {
            scanner
                .patterns
                .iter()
                .any(|(category, _)| *category == message)
        })
}

#[test]
fn scan_categories_cover_all_rules() -> ExportResult<()> {
    assert!(is_scan_category("已配置密钥"));
    assert!(is_scan_category("城市名"));
    let scanner = Scanner::new(None, Vec::new())?;
    assert_eq!(scanner.patterns.len(), 4);
    for (category, _) in &scanner.patterns {
        assert!(is_scan_category(category));
    }
    assert!(!is_scan_category("无法写入诊断包"));
    Ok(())
}

impl ExportPaths {
    pub(crate) fn export(&self, target: &Path, current_city: &str) -> ExportResult<u64> {
        if !target.is_absolute() || target.file_name().is_none() {
            return Err("诊断包需要绝对文件路径");
        }
        let parent = target
            .parent()
            .filter(|dir| dir.is_dir())
            .ok_or("诊断包目标目录不可用")?;

        // 配置损坏时无法确认需要遮盖的原文，不能按未配置处理。
        let (stored, _) = AiSecretsStore::new(&self.data)
            .read_with_key()
            .map_err(|_| "无法读取本地配置")?;
        let mut cities = vec![current_city.to_owned()];
        let list = checksums(&self.saves, &mut cities)?;
        let scanner = Scanner::new(stored.api_key, cities)?;
        let mut zip = Zip::default();
        zip.add(&scanner, "manifest.json", &manifest())?;
        add_logs(&mut zip, &scanner, self.logs.as_deref())?;
        zip.add(&scanner, "saves-checksums.json", &list)?;

        let metrics = self.data.join(METRICS);
        match fs::symlink_metadata(&metrics) {
            Ok(info) if info.is_file() => {
                let bytes = fs::read(metrics).map_err(|_| "无法读取试玩统计")?;
                zip.add(&scanner, METRICS, &bytes)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return Err("试玩统计文件不可用"),
        }

        let bytes = zip.finish(&scanner)?;
        write_archive(parent, target, &bytes).map_err(|_| "无法写入诊断包")?;
        Ok(bytes.len() as u64)
    }
}

fn log_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("log"))
            && entry.file_type()?.is_file()
            && entry.metadata()?.len() <= LOG_LIMIT
        {
            files.push(path);
        }
    }
    files.sort_unstable();
    Ok(files)
}

fn add_logs(zip: &mut Zip, scanner: &Scanner, dir: Option<&Path>) -> ExportResult<()> {
    let files = dir
        .map(log_files)
        .transpose()
        .map_err(|_| "无法列举日志")?
        .unwrap_or_default();
    let mut count = 0;
    let mut budget = LOG_BUDGET;
    for path in files {
        let mut bytes = Vec::new();
        // 日志可能还在追加，读取时再次限制长度。
        fs::File::open(path)
            .and_then(|file| file.take(LOG_LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|_| "无法读取日志")?;
        if bytes.len() as u64 > LOG_LIMIT || bytes.contains(&0) {
            continue;
        }
        let Ok(log) = std::str::from_utf8(&bytes) else {
            continue;
        };
        let clean = scanner.redact(log)?;
        if clean.len() as u64 > budget {
            continue;
        }
        budget -= clean.len() as u64;
        count += 1;
        zip.add(scanner, &format!("logs/{count:04}.log"), clean.as_bytes())?;
    }
    if count == 0 {
        zip.add(scanner, "logs/README.txt", b"No log files available.\n")?;
    }
    Ok(())
}

fn write_archive(parent: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // 独占创建，只清理本次成功创建的文件。关闭句柄后再替换目标。
    let (temp, mut file) = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".diag-{}-{id}.tmp", std::process::id()));
        if path == target {
            continue;
        }
        match options.open(&path) {
            Ok(file) => break (path, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temp, target));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn os_version() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Ok(release) = fs::read_to_string("/etc/os-release") {
            if let Some(value) = release
                .lines()
                .find_map(|line| line.strip_prefix("PRETTY_NAME="))
            {
                let version = value.trim().trim_matches(['"', '\'']);
                if !version.is_empty() {
                    return version.to_owned();
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
        {
            let version = String::from_utf8_lossy(&output.stdout);
            if output.status.success() && !version.trim().is_empty() {
                return version.trim().to_owned();
            }
        }
    }
    "unknown".into()
}

fn manifest() -> Vec<u8> {
    json!({
        "format_version": 1,
        "display_version": crate::DISPLAY_VERSION,
        "semver": env!("SIMCITY_SEMVER"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "os_version": os_version(),
        "git_commit": env!("SIMCITY_GIT_COMMIT"),
    })
    .to_string()
    .into_bytes()
}

fn checksums(root: &Path, cities: &mut Vec<String>) -> ExportResult<Vec<u8>> {
    let repository = LocalSaveRepository::new(root);
    let manual = repository
        .list_manual_slots()
        .map_err(|_| "无法列举手动存档")?;
    let autosaves = repository
        .list_autosaves()
        .map_err(|_| "无法列举自动存档")?;
    let mut rows = Vec::new();
    for summary in manual.into_iter().chain(autosaves) {
        let index = rows.len() + 1;
        let kind = match summary.kind {
            SlotKind::Manual => "manual",
            SlotKind::Autosave => "autosave",
        };
        match summary.status {
            SlotStatus::Empty => continue,
            SlotStatus::Ready { receipt } => {
                cities.push(receipt.metadata.city_name);
                rows.push(json!({
                    "index": index,
                    "kind": kind,
                    "schema_version": receipt.header.schema_version,
                    "revision": receipt.header.revision,
                    "size": receipt.bytes,
                    "checksum": receipt.header.checksum,
                    "status": "ready",
                }));
            }
            SlotStatus::Corrupt { .. } => {
                let path = repository
                    .slot_path(&summary.slot)
                    .map_err(|_| "存档路径无效")?;
                let size = fs::metadata(path)
                    .map_err(|_| "无法读取损坏存档大小")?
                    .len();
                rows.push(json!({
                    "index": index, "kind": kind, "size": size, "status": "corrupt",
                }));
            }
        }
    }
    serde_json::to_vec(&rows).map_err(|_| "无法生成存档清单")
}

// 使用字节正则，ZIP 文件头中的非 UTF-8 字节不能阻断后续匹配。
struct Scanner {
    configured: Option<String>,
    cities: Option<Regex>,
    patterns: Vec<(&'static str, Regex)>,
    scrub: Regex,
}

// 逐字符允许原文、JSON 短转义和 UTF-16 转义，兼容同一个名字里混合使用多种写法。
fn city_pattern(city: &str) -> String {
    use std::fmt::Write as _;

    let mut pattern = String::new();
    for ch in city.chars() {
        pattern.push_str("(?:");
        let short = match ch {
            '"' => Some("\\\""),
            '\\' => Some("\\\\"),
            '/' => Some("\\/"),
            '\n' => Some("\\n"),
            '\r' => Some("\\r"),
            '\t' => Some("\\t"),
            '\u{8}' => Some("\\b"),
            '\u{c}' => Some("\\f"),
            _ => None,
        };
        if let Some(short) = short {
            pattern.push_str(&regex::escape(short));
            pattern.push('|');
        }
        // 正则的大小写折叠只覆盖文字，转义后的码值要分别列出。
        let literal = ch.to_string();
        let mut variants = vec![
            literal.clone(),
            ch.to_lowercase().collect(),
            ch.to_uppercase().collect(),
        ];
        variants.sort_unstable();
        variants.dedup();
        for variant in variants {
            for unit in variant.encode_utf16() {
                write!(pattern, r"\\u{unit:04x}").expect("写入字符串");
            }
            pattern.push('|');
        }
        pattern.push_str(&regex::escape(&literal));
        pattern.push(')');
    }
    pattern
}

impl Scanner {
    fn new(configured: Option<String>, mut cities: Vec<String>) -> ExportResult<Self> {
        cities.retain(|city| !city.is_empty());
        cities.sort_unstable();
        cities.dedup();
        cities.sort_by_key(|city| std::cmp::Reverse(city.len()));

        let long = ["s", "k", "-"].concat();
        let token = ["Be", "ar", "er", r"\s+"].concat();
        let field = [r#""ap"#, "i_?", "k", r#"ey"\s*:\s*""#].concat();
        let header = ["Auth", "ori", "za", "tion", r#"["']?(?:\s*[:=]\s*|\s+)"#].concat();
        let compile = |pieces: &[&str]| {
            Regex::new(&format!("(?i){}", pieces.concat())).map_err(|_| "诊断扫描规则无效")
        };
        let cities = if cities.is_empty() {
            None
        } else {
            let names: Vec<_> = cities.iter().map(|city| city_pattern(city)).collect();
            Some(compile(&[&names.join("|")])?)
        };
        let patterns = vec![
            ("长令牌", compile(&[&long, r"[a-z0-9_-]{16,}"])?),
            ("令牌前缀", compile(&[&token, r"[a-z0-9._+/=-]{10,}"])?),
            ("配置字段", compile(&[&field, r#"[^"]{8,}""#])?),
            (
                "认证头",
                compile(&[&header, r#"(?:"[^"]{8,}|'[^']{8,}|[^\s"'][^\r\n]{7,})"#])?,
            ),
        ];
        // 去掉整个敏感字段，避免替换标记本身被当作字段值。头部从名称遮盖至行末。
        let scrub = compile(&[
            &long,
            r"[a-z0-9._+/=-]{16,}|",
            &token,
            r#"[^\s"',;]+|"#,
            &field,
            r#"(?:[^"\\]|\\.)*"|"#,
            &header,
            r"[^\r\n]*",
        ])?;
        Ok(Self {
            configured: configured.filter(|value| !value.is_empty()),
            cities,
            patterns,
            scrub,
        })
    }

    fn redact(&self, log: &str) -> ExportResult<String> {
        let cleaned = self.scrub.replace_all(log.as_bytes(), &b"[REDACTED]"[..]);
        let mut text = String::from_utf8(cleaned.into_owned()).map_err(|_| "日志编码无效")?;
        if let Some(value) = &self.configured {
            text = text.replace(value, "[REDACTED]");
        }
        if let Some(cities) = &self.cities {
            let cleaned = cities.replace_all(text.as_bytes(), &b"[CITY]"[..]);
            text = String::from_utf8(cleaned.into_owned()).map_err(|_| "日志编码无效")?;
        }
        Ok(text)
    }

    fn scan(&self, data: &[u8]) -> ExportResult<()> {
        let contains = |text: &String| data.windows(text.len()).any(|part| part == text.as_bytes());
        let category = if self.configured.as_ref().is_some_and(contains) {
            Some("已配置密钥")
        } else if self.cities.as_ref().is_some_and(|rule| rule.is_match(data)) {
            Some("城市名")
        } else {
            self.patterns
                .iter()
                .find_map(|(category, rule)| rule.is_match(data).then_some(*category))
        };
        if let Some(category) = category {
            eprintln!("[gecheng] 诊断包扫描中止（{category}）");
            return Err(category);
        }
        Ok(())
    }
}

// ZIP32 单卷、无压缩、无扩展字段。固定时间为 DOS 日期下限 1980-01-01。
#[derive(Default)]
struct Zip {
    bytes: Vec<u8>,
    directory: Vec<u8>,
    count: u16,
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let low = crc & 1;
            crc = (crc >> 1) ^ (0xedb8_8320 * low);
        }
    }
    !crc
}

impl Zip {
    fn add(&mut self, scanner: &Scanner, name: &str, data: &[u8]) -> ExportResult<()> {
        scanner.scan(name.as_bytes())?;
        scanner.scan(data)?;
        let name_len = u16::try_from(name.len()).map_err(|_| TOO_LARGE)?;
        let size = u32::try_from(data.len()).map_err(|_| TOO_LARGE)?;
        let offset = u32::try_from(self.bytes.len()).map_err(|_| TOO_LARGE)?;
        self.count = self.count.checked_add(1).ok_or(TOO_LARGE)?;

        self.bytes.extend(0x0403_4b50_u32.to_le_bytes());
        let shared = self.bytes.len();
        for word in [20_u16, 0, 0, 0, 0x21] {
            self.bytes.extend(word.to_le_bytes());
        }
        for word in [crc32(data), size, size] {
            self.bytes.extend(word.to_le_bytes());
        }
        self.bytes.extend(name_len.to_le_bytes());
        self.bytes.extend(0_u16.to_le_bytes());

        self.directory.extend(0x0201_4b50_u32.to_le_bytes());
        self.directory.extend(20_u16.to_le_bytes());
        // 所需版本至扩展字段长度共 26 字节，分别从本地头 +4、中央目录头 +6 开始。
        debug_assert_eq!(self.bytes.len() - shared, 26);
        self.directory.extend_from_slice(&self.bytes[shared..]);
        self.directory.extend([0; 10]); // 注释长度、卷号、内部和外部属性
        self.directory.extend(offset.to_le_bytes());
        self.directory.extend_from_slice(name.as_bytes());

        self.bytes.extend_from_slice(name.as_bytes());
        self.bytes.extend_from_slice(data);
        Ok(())
    }

    fn finish(mut self, scanner: &Scanner) -> ExportResult<Vec<u8>> {
        let offset = u32::try_from(self.bytes.len()).map_err(|_| TOO_LARGE)?;
        let size = u32::try_from(self.directory.len()).map_err(|_| TOO_LARGE)?;
        self.bytes.extend_from_slice(&self.directory);
        self.bytes.extend(0x0605_4b50_u32.to_le_bytes());
        for word in [0, 0, self.count, self.count] {
            self.bytes.extend(word.to_le_bytes());
        }
        self.bytes.extend(size.to_le_bytes());
        self.bytes.extend(offset.to_le_bytes());
        self.bytes.extend(0_u16.to_le_bytes());
        scanner.scan(&self.bytes)?;
        Ok(self.bytes)
    }
}

#[cfg(test)]
#[path = "../tests/v00140_diag_export/archive.rs"]
mod tests;
