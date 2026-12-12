use std::fs;
use std::path::PathBuf;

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

    tauri_build::build();
}
