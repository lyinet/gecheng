//! sim-cli 命令层用例（P0-09）：退出码、CSV 列序与空值、stderr 三行哈希、确定性。
//!
//! 通过 `std::process::Command` 调用已构建的 `sim-cli` 二进制（`CARGO_BIN_EXE_sim-cli`），
//! 从仓库根运行（脚本在 `tools/sim-cli/scripts/`）。断言只用 `== 0` 与 `!= 0` 与具体列值。

use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_sim-cli");

fn repo_root() -> std::path::PathBuf {
    // tools/sim-cli 往上三级即仓库根。
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("定位仓库根")
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(BIN)
        .args(args)
        .current_dir(repo_root())
        .output()
        .expect("执行 sim-cli")
}

fn stderr_hash(output: &std::process::Output) -> Option<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .find_map(|l| l.strip_prefix("state_hash=").map(|s| s.to_string()))
}

#[test]
fn twelve_months_csv_has_header_and_twelve_rows_with_expected_values() {
    let out = run(&[
        "run",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--months",
        "12",
    ]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout.clone()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 13, "表头 1 行 + 12 行数据");
    assert_eq!(
        lines[0],
        "month,treasury,net,population,unemployment_bp,happiness_avg,demand_r,demand_c,demand_i,power_supply,power_demand,water_supply,water_demand,milestone"
    );
    // 第 1 行：人口 400、失业率 500bp、需求 35 / 24 / 25、净 +¥232.68（23268 分）、国库 3823268。
    let row1: Vec<&str> = lines[1].split(',').collect();
    assert_eq!(row1[0], "1");
    assert_eq!(row1[1], "3823268", "第 1 月国库");
    assert_eq!(row1[2], "23268", "第 1 月净收支");
    assert_eq!(row1[3], "400", "第 1 月人口");
    assert_eq!(row1[4], "500", "第 1 月失业率（万分比）");
    assert_eq!(row1[6], "35", "demand_r");
    assert_eq!(row1[7], "24", "demand_c");
    assert_eq!(row1[8], "25", "demand_i");
    for idx in [5, 9, 10, 11, 12, 13] {
        assert_eq!(row1[idx], "", "未实现列 {idx} 为空值");
    }
    // 第 2 行：人口 800、失业率 1666bp、需求 23 / 40 / 34、净 +¥2,069.64（206964 分）。
    let row2: Vec<&str> = lines[2].split(',').collect();
    assert_eq!(row2[2], "206964");
    assert_eq!(row2[3], "800");
    assert_eq!(row2[4], "1666");
    assert_eq!((row2[6], row2[7], row2[8]), ("23", "40", "34"));
    // 第 3–12 行：每月净 +¥2,400（240000 分）；第 12 行国库 ¥64,302.32（6430232 分）。
    for line in &lines[3..=12] {
        let row: Vec<&str> = line.split(',').collect();
        assert_eq!(row[2], "240000");
        assert_eq!(row[3], "800");
    }
    let row12: Vec<&str> = lines[12].split(',').collect();
    assert_eq!(row12[1], "6430232", "第 12 月国库");
    let hash = stderr_hash(&out).expect("stderr 有 state_hash");
    assert_eq!(hash.len(), 64);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("engine_rules_version=2"));
    assert!(err.contains("game_data_hash="));
}

#[test]
fn same_run_twice_is_identical() {
    let args = [
        "run",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--months",
        "24",
    ];
    let a = run(&args);
    let b = run(&args);
    assert_eq!(a.status.code(), Some(0));
    assert_eq!(a.stdout, b.stdout, "两次 CSV 完全一致");
    assert_eq!(stderr_hash(&a), stderr_hash(&b), "两次状态哈希一致");
}

#[test]
fn bench_prints_two_timing_lines_and_state_hash() {
    let out = run(&[
        "bench",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--ticks",
        "3600",
    ]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout.clone()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "stdout 只有两行");
    let avg: u128 = lines[0]
        .strip_prefix("avg_tick_us=")
        .expect("第 1 行 avg_tick_us=")
        .parse()
        .expect("avg 是整数");
    let max: u128 = lines[1]
        .strip_prefix("max_tick_us=")
        .expect("第 2 行 max_tick_us=")
        .parse()
        .expect("max 是整数");
    assert!(max >= avg, "最坏 Tick 不小于平均");
    let hash = stderr_hash(&out).expect("stderr 有 state_hash");
    assert_eq!(hash.len(), 64);
}

#[test]
fn bench_rejects_missing_flag_and_zero_ticks() {
    let missing = run(&["bench", "--seed", "1", "--script", "opening_standard"]);
    assert_ne!(missing.status.code(), Some(0));
    let zero = run(&[
        "bench",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--ticks",
        "0",
    ]);
    assert_ne!(zero.status.code(), Some(0));
}

#[test]
fn unknown_script_fails_nonzero() {
    let out = run(&[
        "run",
        "--seed",
        "1",
        "--script",
        "__no_such_script__",
        "--months",
        "12",
    ]);
    assert_ne!(out.status.code(), Some(0));
}

#[test]
fn bad_months_is_usage_error() {
    let out = run(&[
        "run",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--months",
        "0",
    ]);
    assert_ne!(out.status.code(), Some(0));
}

#[test]
fn missing_flag_is_usage_error() {
    let out = run(&["run", "--seed", "1", "--script", "opening_standard"]);
    assert_ne!(out.status.code(), Some(0));
}

#[test]
fn out_writes_file_and_keeps_stdout_clean() {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("simcity_s1_{}.csv", std::process::id()));
    let path_str = path.to_string_lossy().to_string();
    let out = run(&[
        "run",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--months",
        "3",
        "--out",
        &path_str,
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty(), "--out 时 stdout 不输出 CSV");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.starts_with("month,treasury,net,population"));
    let _ = std::fs::remove_file(&path);
}
