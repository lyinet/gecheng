use std::collections::BTreeMap;

use serde_json::Value;
use tempfile::TempDir;

use super::*;
use crate::save_repository::{SaveReceipt, SaveRepository};

const ACTIVE: &str = "misty-valley-937";
const SAVED: &str = "yellow-brook-492";
const SAMPLE: &str = "demo-token-value";

fn paths(root: &TempDir) -> ExportPaths {
    ExportPaths {
        data: root.path().to_owned(),
        saves: root.path().join("saves"),
        logs: Some(root.path().join("logs")),
    }
}

fn word(bytes: &[u8], at: usize) -> usize {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize
}

fn dword(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn assert_absent(bytes: &[u8], forbidden: &[&str]) {
    for value in forbidden {
        assert!(!bytes
            .windows(value.len())
            .any(|part| part == value.as_bytes()));
    }
}

// 从结束记录逆向定位中央目录，再按条目偏移验证每个本地文件头。
fn parse(bytes: &[u8]) -> BTreeMap<&str, &[u8]> {
    let end = bytes.len() - 22;
    assert_eq!(dword(bytes, end), 0x0605_4b50);
    assert_eq!(dword(bytes, end + 4), 0);
    assert_eq!(word(bytes, end + 20), 0);
    let count = word(bytes, end + 10);
    assert_eq!(word(bytes, end + 8), count);
    let start = dword(bytes, end + 16);
    assert_eq!(start + dword(bytes, end + 12), end);
    let mut central = start;
    let mut next = 0;
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        assert_eq!(dword(bytes, central), 0x0201_4b50);
        assert_eq!(word(bytes, central + 4), 20);
        assert_eq!(word(bytes, central + 6), 20);
        assert_eq!(word(bytes, central + 8), 0);
        assert_eq!(word(bytes, central + 10), 0);
        assert_eq!(word(bytes, central + 12), 0);
        assert_eq!(word(bytes, central + 14), 0x21);
        let crc = dword(bytes, central + 16);
        let size = dword(bytes, central + 24);
        assert_eq!(dword(bytes, central + 20), size);
        let len = word(bytes, central + 28);
        let extra = word(bytes, central + 30);
        let comment = word(bytes, central + 32);
        assert_eq!(extra, 0);
        assert_eq!(comment, 0);
        assert_eq!(word(bytes, central + 34), 0);
        assert_eq!(word(bytes, central + 36), 0);
        assert_eq!(dword(bytes, central + 38), 0);
        let local = dword(bytes, central + 42);
        assert_eq!(local, next);
        assert_eq!(dword(bytes, local), 0x0403_4b50);
        assert_eq!(word(bytes, local + 4), 20);
        assert_eq!(word(bytes, local + 6), 0);
        assert_eq!(word(bytes, local + 8), 0);
        assert_eq!(word(bytes, local + 10), 0);
        assert_eq!(word(bytes, local + 12), 0x21);
        assert_eq!(dword(bytes, local + 14), crc);
        assert_eq!(dword(bytes, local + 18), size);
        assert_eq!(dword(bytes, local + 22), size);
        assert_eq!(word(bytes, local + 26), len);
        assert_eq!(word(bytes, local + 28), extra);
        assert_eq!(
            &bytes[local + 4..local + 30],
            &bytes[central + 6..central + 32]
        );
        let name = &bytes[central + 46..central + 46 + len];
        assert_eq!(&bytes[local + 30..local + 30 + len], name);
        assert!(name.is_ascii());
        let name = std::str::from_utf8(name).unwrap();
        let data = local + 30 + len + word(bytes, local + 28);
        next = data + size;
        let content = &bytes[data..next];
        assert_eq!(crc32(content) as usize, crc);
        assert!(entries.insert(name, content).is_none());
        central += 46 + len + extra + comment;
    }
    assert_eq!(central, end);
    assert_eq!(next, start);
    entries
}

#[test]
fn stored_zip_crc_and_offsets() {
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    assert_eq!(crc32(b""), 0);
    let scanner = Scanner::new(None, vec![]).unwrap();
    let mut zip = Zip::default();
    zip.add(&scanner, "a", b"").unwrap();
    zip.add(&scanner, "b", b"123456789").unwrap();
    let bytes = zip.finish(&scanner).unwrap();
    let files = parse(&bytes);
    assert_eq!(files["a"], b"");
    assert_eq!(files["b"], b"123456789");
}

#[test]
fn missing_inputs_still_export() {
    let root = TempDir::new().unwrap();
    let target = root.path().join("out.zip");
    let size = paths(&root).export(&target, "").unwrap();
    let bytes = fs::read(target).unwrap();
    assert_eq!(size, bytes.len() as u64);
    let files = parse(&bytes);
    assert_eq!(
        files.keys().copied().collect::<Vec<_>>(),
        ["logs/README.txt", "manifest.json", "saves-checksums.json"]
    );
    assert!(!files["logs/README.txt"].is_empty());
    assert_eq!(files["saves-checksums.json"], b"[]");
}

fn expected(index: usize, kind: &str, receipt: &SaveReceipt) -> Value {
    json!({
        "index": index,
        "kind": kind,
        "schema_version": receipt.header.schema_version,
        "revision": receipt.header.revision,
        "size": receipt.bytes,
        "checksum": receipt.header.checksum,
        "status": "ready",
    })
}

#[test]
fn archive_lists_verified_saves_without_player_data() {
    let root = TempDir::new().unwrap();
    let paths = paths(&root);
    fs::create_dir(&paths.saves).unwrap();
    let managed = crate::ManagedSim::new().unwrap();
    {
        let mut service = managed.service.lock().unwrap();
        service.set_save_repository(Box::new(LocalSaveRepository::new(&paths.saves)));
        service
            .save_slot("slot-1", crate::DISPLAY_VERSION, 1_700_000_000_000)
            .unwrap();
    }
    let mut repo = LocalSaveRepository::new(&paths.saves);
    let mut decoded = repo.load("slot-1").unwrap();
    let marker = "73.82.943.17";
    decoded.metadata.city_name = SAVED.into();
    decoded.metadata.display_version = marker.into();
    let manual = repo
        .save("slot-1", &decoded.engine, &decoded.metadata)
        .unwrap();
    let auto = repo
        .save("auto-000001", &decoded.engine, &decoded.metadata)
        .unwrap();
    let logs = paths.logs.as_ref().unwrap();
    fs::create_dir(logs).unwrap();
    fs::write(logs.join("events.log"), format!("{SAVED} {ACTIVE}")).unwrap();
    let metrics = b"{\"schema_version\":1,\"sessions\":[]}";
    fs::write(paths.data.join(METRICS), metrics).unwrap();
    let target = root.path().join("out.zip");
    paths.export(&target, ACTIVE).unwrap();
    let bytes = fs::read(target).unwrap();
    let files = parse(&bytes);
    assert_eq!(
        files.keys().copied().collect::<Vec<_>>(),
        [
            "logs/0001.log",
            "manifest.json",
            METRICS,
            "saves-checksums.json"
        ]
    );
    assert_eq!(files["logs/0001.log"], b"[CITY] [CITY]");
    assert_eq!(files[METRICS], metrics);
    let rows: Vec<Value> = serde_json::from_slice(files["saves-checksums.json"]).unwrap();
    assert_eq!(
        rows,
        [
            expected(1, "manual", &manual),
            expected(2, "autosave", &auto)
        ]
    );
    assert_absent(
        &bytes,
        &[
            "slot-1",
            "auto-",
            "city_id",
            "city_name",
            SAVED,
            ACTIVE,
            marker,
        ],
    );
}

#[test]
fn corrupt_saves_only_report_index_kind_size_and_status() {
    let root = TempDir::new().unwrap();
    let paths = paths(&root);
    fs::create_dir(&paths.saves).unwrap();
    fs::write(paths.saves.join("slot-1.simsave"), b"broken").unwrap();
    fs::write(paths.saves.join("auto-000001.simsave"), b"also broken").unwrap();
    let target = root.path().join("out.zip");
    paths.export(&target, ACTIVE).unwrap();
    let bytes = fs::read(target).unwrap();
    let files = parse(&bytes);
    let rows: Value = serde_json::from_slice(files["saves-checksums.json"]).unwrap();
    assert_eq!(
        rows,
        json!([
            {"index": 1, "kind": "manual", "size": 6, "status": "corrupt"},
            {"index": 2, "kind": "autosave", "size": 11, "status": "corrupt"}
        ])
    );
    assert_absent(&bytes, &["slot-1", "auto-", "broken"]);
}

#[test]
fn log_selection_and_metrics_copy() {
    let root = TempDir::new().unwrap();
    let paths = paths(&root);
    let logs = paths.logs.as_ref().unwrap();
    fs::create_dir(logs).unwrap();
    fs::create_dir(logs.join("directory.log")).unwrap();
    fs::write(logs.join("other.txt"), "ignored").unwrap();
    fs::write(logs.join("binary.log"), [0xff, 0]).unwrap();
    fs::File::create(logs.join("oversize.log"))
        .unwrap()
        .set_len(LOG_LIMIT + 1)
        .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(logs.join("other.txt"), logs.join("link.log")).unwrap();
    fs::write(
        logs.join(format!("{ACTIVE}.log")),
        format!("start {ACTIVE}"),
    )
    .unwrap();
    let stats = b"{ \"schema_version\": 1, \"sessions\": [] }\n";
    fs::write(paths.data.join(METRICS), stats).unwrap();
    let target = root.path().join("out.zip");
    paths.export(&target, ACTIVE).unwrap();
    let bytes = fs::read(target).unwrap();
    let files = parse(&bytes);
    assert_eq!(
        files.keys().copied().collect::<Vec<_>>(),
        [
            "logs/0001.log",
            "manifest.json",
            METRICS,
            "saves-checksums.json"
        ]
    );
    assert_eq!(files["logs/0001.log"], b"start [CITY]");
    assert_eq!(files[METRICS], stats);
    let manifest: Value = serde_json::from_slice(files["manifest.json"]).unwrap();
    assert_eq!(manifest["format_version"], 1);
    assert_eq!(manifest["display_version"], crate::DISPLAY_VERSION);
    assert_eq!(manifest["semver"], env!("SIMCITY_SEMVER"));
    assert_eq!(manifest["os"], std::env::consts::OS);
    assert_eq!(manifest["arch"], std::env::consts::ARCH);
    assert!(!manifest["os_version"].as_str().unwrap().is_empty());
    assert_eq!(manifest["git_commit"], env!("SIMCITY_GIT_COMMIT"));
    assert!(!manifest["git_commit"].as_str().unwrap().is_empty());
}

#[test]
fn injected_commit_is_short_hex_or_unknown() {
    let commit = env!("SIMCITY_GIT_COMMIT");
    if commit != "unknown" {
        assert_eq!(commit.len(), 12);
        assert!(commit.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
}

fn configure_store(paths: &ExportPaths) {
    let store = AiSecretsStore::new(&paths.data);
    let mut config = store.load_view().unwrap().0.config;
    config.enabled = false;
    config.base_url = "https://example.invalid/v1".into();
    config.model = "sample-setting-value".into();
    config.daily_limit = 5;
    let request = serde_json::from_value(json!([config, SAMPLE])).unwrap();
    assert!(store.save(request).unwrap().0.key_configured);
}

#[test]
fn configured_value_is_removed_from_logs_and_blocks_raw_metrics() {
    let root = TempDir::new().unwrap();
    let paths = paths(&root);
    configure_store(&paths);
    let logs = paths.logs.as_ref().unwrap();
    fs::create_dir(logs).unwrap();
    fs::write(logs.join("local.log"), format!("{ACTIVE} {SAMPLE}")).unwrap();
    let target = root.path().join("out.zip");
    paths.export(&target, ACTIVE).unwrap();
    let bytes = fs::read(&target).unwrap();
    let files = parse(&bytes);
    assert_eq!(files["logs/0001.log"], b"[CITY] [REDACTED]");
    assert_absent(&bytes, &[ACTIVE, SAMPLE]);

    fs::write(paths.data.join(METRICS), SAMPLE).unwrap();
    let category = paths.export(&target, ACTIVE).unwrap_err();
    assert!(!category.contains(SAMPLE));
    assert_eq!(fs::read(target).unwrap(), bytes);
}

#[test]
fn mixed_log_redacts_configured_value_city_and_pattern() {
    let root = TempDir::new().unwrap();
    let paths = paths(&root);
    configure_store(&paths);
    let logs = paths.logs.as_ref().unwrap();
    fs::create_dir(logs).unwrap();
    let pattern = &patterns()[0];
    let line = format!("{SAMPLE} {ACTIVE} {pattern}");
    fs::write(logs.join("events.log"), line).unwrap();
    let target = root.path().join("out.zip");
    paths.export(&target, ACTIVE).unwrap();
    let bytes = fs::read(target).unwrap();
    let files = parse(&bytes);
    assert_eq!(files["logs/0001.log"], b"[REDACTED] [CITY] [REDACTED]");
    assert_absent(&bytes, &[SAMPLE, ACTIVE, pattern]);
}

#[test]
fn city_redaction_handles_case_and_json_escapes() {
    let root = TempDir::new().unwrap();
    let paths = paths(&root);
    let logs = paths.logs.as_ref().unwrap();
    fs::create_dir(logs).unwrap();
    let city = r#"Lake."河\岸🌊"#;
    let upper = city.to_uppercase();
    let quoted = serde_json::to_string(&upper).unwrap();
    let escaped = r#"\u006cAke.\"\u6cb3\\岸\ud83c\udf0a"#;
    let line = format!("{city} {upper} {quoted} {escaped}");
    fs::write(logs.join("local.log"), line).unwrap();
    let target = root.path().join("out.zip");
    paths.export(&target, city).unwrap();
    let bytes = fs::read(&target).unwrap();
    let files = parse(&bytes);
    assert_eq!(files["logs/0001.log"], br#"[CITY] [CITY] "[CITY]" [CITY]"#);
    assert_absent(&bytes, &[city, &upper, &quoted, escaped]);
    fs::write(paths.data.join(METRICS), escaped).unwrap();
    assert_eq!(paths.export(&target, city).unwrap_err(), "城市名");
    assert_eq!(fs::read(target).unwrap(), bytes);
}

#[test]
fn corrupt_config_aborts_before_writing() {
    let root = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    let paths = paths(&root);
    configure_store(&paths);
    // 数据目录只写入过配置，避免在测试中重复私有文件名。
    let mut entries = fs::read_dir(&paths.data).unwrap();
    let config = entries.next().unwrap().unwrap().path();
    assert!(entries.next().is_none());
    fs::write(config, b"{").unwrap();
    let target = out.path().join("out.zip");
    let error = paths.export(&target, ACTIVE).unwrap_err();
    assert_eq!(error, "无法读取本地配置");
    assert!(!target.exists());
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
}

#[test]
fn invalid_targets_leave_no_files() {
    let root = TempDir::new().unwrap();
    let paths = paths(&root);
    // 用真实存在的相对父目录隔离测试，无需切换整个进程的工作目录。
    let out = TempDir::new_in(".").unwrap();
    let relative = Path::new(".")
        .join(out.path().file_name().unwrap())
        .join("relative.zip");
    assert!(relative.parent().unwrap().is_dir());
    let missing = root.path().join("missing").join("out.zip");
    for target in [Path::new(""), relative.as_path(), missing.as_path()] {
        assert!(paths.export(target, ACTIVE).is_err());
        assert!(!target.exists());
    }
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

fn patterns() -> [String; 4] {
    let sample = "abcdefghij123456";
    let field = ["ap", "i", "_", "k", "ey"].concat();
    let header = ["Auth", "ori", "za", "tion"].concat();
    [
        ["s", "k", "-", sample].concat(),
        ["Be", "ar", "er", " ", &sample[..10]].concat(),
        json!({(field): &sample[..8]}).to_string(),
        json!({(header): &sample[..8]}).to_string(),
    ]
}

#[test]
fn scanner_blocks_patterns_and_redacts_logs() {
    let scanner = Scanner::new(None, vec![]).unwrap();
    for input in patterns() {
        let category = scanner.scan(input.as_bytes()).unwrap_err();
        assert!(!category.contains("abcdefgh"));
        let log = scanner.redact(&input).unwrap();
        assert!(log.contains("[REDACTED]"));
        assert!(!log.contains("abcdefgh"));
        scanner.scan(log.as_bytes()).unwrap();
    }
}

#[test]
fn configured_value_and_cities_block_binary_output() {
    let scanner = Scanner::new(Some(SAMPLE.to_owned()), vec![ACTIVE.into(), SAVED.into()]).unwrap();
    for text in [SAMPLE, ACTIVE, SAVED] {
        let bytes = [b"\xff".as_slice(), text.as_bytes(), b"\0"].concat();
        let category = scanner.scan(&bytes).unwrap_err();
        assert!(!category.contains(text));
    }
    let mut zip = Zip::default();
    assert!(zip.add(&scanner, SAMPLE, b"").is_err());
    // 只有最终 ZIP 的文件名与正文边界拼在一起才出现这段内容。
    zip.add(&scanner, "demo-", b"token-value").unwrap();
    assert!(zip.finish(&scanner).is_err());
}

#[test]
fn scan_abort_leaves_no_files() {
    let root = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    let target = out.path().join("out.zip");
    let paths = paths(&root);
    for value in patterns().into_iter().chain([ACTIVE.to_owned()]) {
        fs::write(paths.data.join(METRICS), &value).unwrap();
        let category = paths.export(&target, ACTIVE).unwrap_err();
        assert!(!category.contains(&value));
        assert!(!target.exists());
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    }
}

#[test]
fn scan_abort_preserves_existing_target() {
    let root = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    let target = out.path().join("out.zip");
    fs::write(&target, b"old").unwrap();
    fs::write(root.path().join(METRICS), &patterns()[0]).unwrap();
    assert!(paths(&root).export(&target, ACTIVE).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1);
}

#[test]
fn failed_rename_cleans_temp_file() {
    let root = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    let target = out.path().join("directory");
    fs::create_dir(&target).unwrap();
    assert!(paths(&root).export(&target, ACTIVE).is_err());
    assert!(target.is_dir());
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1);
}
