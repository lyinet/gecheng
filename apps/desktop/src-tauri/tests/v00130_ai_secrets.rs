//! 本机 AI 密钥的文件权限、对外视图和存档隔离（D-T-44）。

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use gecheng_desktop_lib::ai_secrets::{AiSecretsError, AiSecretsStore};
use gecheng_desktop_lib::save_repository::{
    scan_forbidden_keys, LocalSaveRepository, SaveRepository, DEFAULT_SLOT,
};
use serde_json::json;
use sim_core::{save::SaveMetadata, SimEngine};
use sim_protocol::types::{
    AiConfigUpdateRequest, AiConfigView, AiProviderConfig, AiProviderPreset,
};

const KEY: &str = "sk-gecheng-local-only-test-130";

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gecheng-ai-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn store(&self) -> AiSecretsStore {
        AiSecretsStore::new(&self.0)
    }

    fn key_file(&self) -> PathBuf {
        self.0.join(if cfg!(debug_assertions) {
            "ai-secrets.dev.json"
        } else {
            "ai-secrets.json"
        })
    }

    fn assert_only_key_file(&self) {
        let files: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files, [self.key_file()]);
    }

    #[cfg(unix)]
    fn mode(&self) -> u32 {
        fs::metadata(self.key_file()).unwrap().permissions().mode() & 0o7777
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn request(key: Option<&str>) -> AiConfigUpdateRequest {
    AiConfigUpdateRequest {
        config: AiProviderConfig {
            enabled: true,
            ..AiProviderConfig::default()
        },
        api_key: key.map(str::to_owned),
    }
}

fn assert_public(result: &(AiConfigView, Option<&str>), configured: bool) {
    let (view, _) = result;
    assert_eq!(view.key_configured, configured);
    assert!(!format!("{result:?}").contains(KEY));
    let value = json!(view);
    let display = format!("{value}");
    assert!(!display.contains(KEY));
    assert!(!display.contains("api_key"));
    assert_eq!(value["key_configured"], json!(configured));
}

fn assert_safe_error(error: &AiSecretsError) {
    assert!(!format!("{error:?}").contains(KEY));
    assert!(!format!("{error}").contains(KEY));
}

#[test]
fn missing_file_returns_defaults_without_creating_anything() {
    let dir = TestDir::new("missing");
    let result = dir.store().load_view().unwrap();
    assert_public(&result, false);
    assert!(result.1.is_none());
    let config = result.0.config;
    assert_eq!(config, AiProviderConfig::default());
    assert!(!config.enabled);
    assert_eq!(config.preset, AiProviderPreset::Deepseek);
    assert_eq!(config.daily_limit, 50);
    assert!(fs::read_dir(&dir.0).unwrap().next().is_none());
}

#[test]
fn save_creates_only_the_private_build_specific_file_and_returns_safe_views() {
    let dir = TestDir::new("save");
    let saved = dir.store().save(request(Some(KEY))).unwrap();
    assert_public(&saved, true);
    assert!(saved.1.is_none());
    dir.assert_only_key_file();
    #[cfg(unix)]
    assert_eq!(dir.mode(), 0o600);

    let loaded = dir.store().load_view().unwrap();
    assert_public(&loaded, true);
    assert_eq!(loaded, saved);
}

#[test]
fn config_only_update_keeps_the_original_key_until_cleared() {
    let dir = TestDir::new("clear");
    let store = dir.store();
    store.save(request(Some(KEY))).unwrap();
    let mut update = request(None);
    update.config.model = "deepseek-reasoner".into();
    update.config.daily_limit = 91;
    let expected = update.config.clone();
    let saved = store.save(update).unwrap();
    assert_public(&saved, true);
    assert_eq!(saved.0.config, expected);

    let path = dir.key_file();
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(stored["api_key"] == KEY);
    let reloaded = dir.store().load_view().unwrap();
    assert_public(&reloaded, true);
    assert_eq!(reloaded.0.config, expected);

    let cleared = store.clear_key().unwrap();
    assert_public(&cleared, false);
    assert_eq!(cleared.0.config, expected);
    let contents = fs::read_to_string(path).unwrap();
    assert!(!contents.contains(KEY));
    assert!(!contents.contains("api_key"));
    assert_eq!(dir.store().load_view().unwrap(), cleared);
    dir.assert_only_key_file();
}

#[test]
fn invalid_updates_leave_the_file_unchanged() {
    let dir = TestDir::new("invalid");
    let store = dir.store();
    store.save(request(Some(KEY))).unwrap();
    let path = dir.key_file();
    let before = fs::read(&path).unwrap();
    for key in ["", " \t\n\u{3000}"] {
        let mut update = request(Some(key));
        update.config.enabled = false;
        let error = store.save(update).unwrap_err();
        assert_safe_error(&error);
        assert!(matches!(error, AiSecretsError::InvalidKey));
        assert!(fs::read(&path).unwrap() == before);
    }

    let mut update = request(Some(KEY));
    update.config.daily_limit = 201;
    let error = store.save(update).unwrap_err();
    assert_safe_error(&error);
    assert!(matches!(error, AiSecretsError::InvalidDailyLimit));
    assert!(fs::read(path).unwrap() == before);
    dir.assert_only_key_file();
}

#[test]
fn malformed_file_errors_do_not_echo_the_offending_value() {
    let dir = TestDir::new("corrupt");
    let store = dir.store();
    store.save(request(Some(KEY))).unwrap();
    // 让解析器在含密钥的字符串处报告类型错误，覆盖错误链泄漏原文的风险。
    let invalid = json!({"config": KEY, "api_key": KEY});
    fs::write(dir.key_file(), invalid.to_string()).unwrap();
    for error in [
        store.load_view().unwrap_err(),
        store.save(request(None)).unwrap_err(),
        store.clear_key().unwrap_err(),
    ] {
        assert_safe_error(&error);
        assert!(matches!(error, AiSecretsError::InvalidFile));
    }
}

#[cfg(unix)]
#[test]
fn reading_repairs_wide_permissions_once_and_preserves_narrower_ones() {
    let dir = TestDir::new("permissions");
    let store = dir.store();
    store.save(request(Some(KEY))).unwrap();
    let path = dir.key_file();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

    let repaired = store.load_view().unwrap();
    assert_public(&repaired, true);
    let warning = repaired.1.expect("应提示密钥文件权限已修复");
    assert!(!warning.is_empty());
    assert!(!warning.contains(KEY));
    assert_eq!(dir.mode(), 0o600);
    assert!(store.load_view().unwrap().1.is_none());

    fs::set_permissions(path, fs::Permissions::from_mode(0o400)).unwrap();
    let narrower = store.load_view().unwrap();
    assert_public(&narrower, true);
    assert!(narrower.1.is_none());
    assert_eq!(dir.mode(), 0o400);
}

#[test]
fn the_other_builds_key_file_is_ignored() {
    let dir = TestDir::new("builds");
    dir.store().save(request(Some(KEY))).unwrap();
    let other_file = if cfg!(debug_assertions) {
        "ai-secrets.json"
    } else {
        "ai-secrets.dev.json"
    };
    fs::rename(dir.key_file(), dir.0.join(other_file)).unwrap();
    let loaded = dir.store().load_view().unwrap();
    assert_public(&loaded, false);
    assert!(loaded.1.is_none());
    assert!(!dir.key_file().exists());
}

#[test]
fn save_payload_scanner_rejects_the_local_secrets_file() {
    let dir = TestDir::new("forbidden");
    dir.store().save(request(Some(KEY))).unwrap();
    let bytes = fs::read(dir.key_file()).unwrap();
    let key = KEY.as_bytes();
    assert!(bytes.windows(key.len()).any(|window| window == key));
    assert!(scan_forbidden_keys(&bytes).is_err());
}

#[test]
fn city_save_stays_isolated_from_local_secrets_after_load_and_resave() {
    let dir = TestDir::new("save-isolation");
    let saves = dir.0.join("saves");
    fs::create_dir(&saves).unwrap();
    dir.store().save(request(Some(KEY))).unwrap();

    let assert_isolated = || {
        let bytes = fs::read(saves.join("slot-1.simsave")).unwrap();
        for text in [KEY, "api_key", "ai-secrets"] {
            let needle = text.as_bytes();
            assert!(!bytes.windows(needle.len()).any(|part| part == needle));
        }
        scan_forbidden_keys(&bytes).unwrap();

        let path = dir.key_file();
        assert!(path.is_file());
        assert!(fs::read_to_string(path).unwrap().contains(KEY));
    };

    let mut city = SimEngine::new_with_seed([6; 32], "city-6").unwrap();
    let meta = SaveMetadata {
        city_name: "滨水新城".into(),
        updated_at: 1_800_000_000_000,
        display_version: "0.0.6.0".into(),
        map_preset: "plain".into(),
    };
    LocalSaveRepository::new(&saves)
        .save(DEFAULT_SLOT, &city, &meta)
        .unwrap();
    assert_isolated();

    let loaded = LocalSaveRepository::new(&saves).load(DEFAULT_SLOT).unwrap();
    city.replace_city(loaded.engine);
    LocalSaveRepository::new(&saves)
        .save(DEFAULT_SLOT, &city, &loaded.metadata)
        .unwrap();
    assert_isolated();
}
