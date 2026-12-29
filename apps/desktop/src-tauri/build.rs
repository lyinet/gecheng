use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!value.is_empty()).then_some(value)
}

fn short_commit(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() < 12 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(value[..12].to_ascii_lowercase())
}

fn git_commit() -> String {
    println!("cargo:rerun-if-env-changed=SIMCITY_GIT_COMMIT");
    if let Some(commit) = std::env::var("SIMCITY_GIT_COMMIT")
        .ok()
        .and_then(|value| short_commit(&value))
    {
        return commit;
    }

    // 兼容独立工作树。切换分支会改变 HEAD，同一分支提交会改变对应引用。
    if let Some(head) = git(&["rev-parse", "--git-path", "HEAD"]) {
        println!("cargo:rerun-if-changed={head}");
        if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
            if let Some(path) = git(&["rev-parse", "--git-path", &branch]) {
                println!("cargo:rerun-if-changed={path}");
            }
            if let Some(path) = git(&["rev-parse", "--git-path", "packed-refs"]) {
                if std::path::Path::new(&path).is_file() {
                    println!("cargo:rerun-if-changed={path}");
                }
            }
        }
    }
    git(&["rev-parse", "--short=12", "HEAD"])
        .and_then(|value| short_commit(&value))
        .unwrap_or_else(|| "unknown".into())
}

fn main() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let version_path = manifest_dir
        .join("..")
        .join("..")
        .join("..")
        .join("VERSION");
    println!("cargo:rerun-if-changed={}", version_path.display());

    let raw_version = fs::read_to_string(&version_path)
        .expect("读取仓库根目录 VERSION 文件失败")
        .trim()
        .to_string();

    let parts: Vec<u32> = raw_version
        .split('.')
        .map(|s| s.parse::<u32>().expect("VERSION 四段版本号必须为非负整数"))
        .collect();
    assert_eq!(
        parts.len(),
        4,
        "VERSION 必须为四段格式（如 0.0.0.1），实际为: {raw_version}"
    );
    let semver = format!("{}.{}.{}", parts[0], parts[1], parts[2] * 10 + parts[3]);

    // 注入展示版本号与三段工程版本号供运行时使用（不进入 sim-core 状态与哈希）
    println!("cargo:rustc-env=SIMCITY_DISPLAY_VERSION={raw_version}");
    println!("cargo:rustc-env=SIMCITY_SEMVER={semver}");
    println!("cargo:rustc-env=SIMCITY_GIT_COMMIT={}", git_commit());

    tauri_build::build();
}
