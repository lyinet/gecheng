//! sim-cli 命令层用例（P0-09）：退出码、CSV 列序与空值、stderr 三行哈希、确定性。
//!
//! v0.0.1.0 起 `unemployment_bp` 与 `demand_c/demand_i` 有真实值、`demand_r` 改为公式值
//! （空城 40）；S1 参考值按验收单 §2.3 第 7 条更新，并新增 `bench` 子命令用例与
//! 10 年跑批（`run --months 120`）确定性用例。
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
    for line in &lines[1..] {
        assert_eq!(line.split(',').count(), 14, "月报列数应与表头一致");
    }
    // 第 1 行：新增 31 格道路连通两片区，一座水塔供水。建造多扣 510000 分，月维护多扣 16200 分。
    let row1: Vec<&str> = lines[1].split(',').collect();
    assert_eq!(row1[0], "1");
    assert_eq!(row1[1], "2400968", "第 1 月国库");
    assert_eq!(row1[2], "-34032", "第 1 月净收支");
    assert_eq!(row1[3], "360", "第 1 月人口");
    assert_eq!(row1[4], "0", "第 1 月失业率");
    assert_eq!(row1[6], "45", "demand_r");
    assert_eq!(row1[7], "13", "demand_c");
    assert_eq!(row1[8], "15", "demand_i");
    assert_eq!(row1[9], "1000", "power_supply");
    assert_eq!(row1[10], "152", "power_demand");
    assert_eq!(row1[11], "600", "water_supply");
    assert_eq!(row1[12], "114", "water_demand");
    for idx in [5, 13] {
        assert_eq!(row1[idx], "", "未实现列 {idx} 为空值");
    }
    // 第 2 行起城市已稳定在 800 名常住人口、300 电力需求和 220 用水需求。
    let row2: Vec<&str> = lines[2].split(',').collect();
    assert_eq!(row2[1], "2550632");
    assert_eq!(row2[2], "149664");
    assert_eq!(row2[3], "800");
    assert_eq!(row2[4], "1666", "第 2 月失业率 16.66%");
    assert_eq!((row2[6], row2[7], row2[8]), ("23", "40", "34"));
    assert_eq!(&row2[9..13], &["1000", "300", "600", "220"]);
    let row3: Vec<&str> = lines[3].split(',').collect();
    assert_eq!(row3[2], "182700", "第 3 月起含设施维护费");
    // 第 3–12 行：月净收支和人口保持稳定。
    for line in &lines[3..=12] {
        let row: Vec<&str> = line.split(',').collect();
        assert_eq!(row[2], "182700");
        assert_eq!(row[3], "800");
        assert_eq!(&row[9..13], &["1000", "300", "600", "220"]);
    }
    let row12: Vec<&str> = lines[12].split(',').collect();
    assert_eq!(row12[1], "4377632", "第 12 月国库");
    let hash = stderr_hash(&out).expect("stderr 有 state_hash");
    assert_eq!(hash.len(), 64);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.lines().any(|line| line == "engine_rules_version=4"));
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

/// 验收 5/7：10 年跑批（120 个月）两次 CSV 与哈希一致，末日国库 S6 参考值。
#[test]
fn ten_year_run_twice_is_identical() {
    let args = [
        "run",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--months",
        "120",
    ];
    let started = std::time::Instant::now();
    let a = run(&args);
    let elapsed = started.elapsed();
    assert_eq!(a.status.code(), Some(0));
    let b = run(&args);
    assert_eq!(a.stdout, b.stdout, "两次 120 月 CSV 完全一致");
    assert_eq!(stderr_hash(&a), stderr_hash(&b), "两次终态哈希一致");

    let text = String::from_utf8(a.stdout.clone()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 121, "表头 + 120 行");
    let last: Vec<&str> = lines[120].split(',').collect();
    assert_eq!(last[0], "120");
    assert_eq!(last[1], "24109232", "S6 第 120 月国库");
    assert_eq!(last[2], "182700", "第 120 月净收支");
    assert_eq!(last[3], "800", "第 120 月人口");
    assert_eq!(&last[9..13], &["1000", "300", "600", "220"]);
    eprintln!("120 个月跑批墙钟（调试构建）: {elapsed:?}；release ≤10s 由 check.mjs 判定");
}

#[test]
fn bench_reports_avg_and_max_microseconds_and_is_deterministic() {
    let args = [
        "bench",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--ticks",
        "3600",
    ];
    let a = run(&args);
    let b = run(&args);
    assert_eq!(a.status.code(), Some(0), "bench 应退出 0");
    let stdout = String::from_utf8(a.stdout.clone()).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "stdout 只有 avg/max 两行纯文本");
    let avg: u64 = lines[0]
        .strip_prefix("avg_tick_us=")
        .expect("第一行 avg_tick_us=")
        .parse()
        .expect("avg 为整数");
    let max: u64 = lines[1]
        .strip_prefix("max_tick_us=")
        .expect("第二行 max_tick_us=")
        .parse()
        .expect("max 为整数");
    assert!(avg > 0, "3600 Tick 的平均耗时应为正");
    assert!(max >= avg, "最坏 Tick ≥ 平均");
    assert_eq!(
        stderr_hash(&a).expect("stderr 有 state_hash").len(),
        64,
        "bench 终态哈希为 64 位 hex"
    );
    // 计时值每次不同，但同参数终态哈希必须一致。
    assert_eq!(stderr_hash(&a), stderr_hash(&b));
    let b_out = String::from_utf8(b.stdout).unwrap();
    let b_lines: Vec<&str> = b_out.lines().collect();
    assert_eq!(b_lines.len(), 2);
    assert!(b_lines[0].starts_with("avg_tick_us=") && b_lines[1].starts_with("max_tick_us="));
}

#[test]
fn bench_missing_or_bad_ticks_is_usage_error() {
    let missing = run(&["bench", "--seed", "1", "--script", "opening_standard"]);
    assert_ne!(missing.status.code(), Some(0), "缺 --ticks 应报错");
    let zero = run(&[
        "bench",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--ticks",
        "0",
    ]);
    assert_ne!(zero.status.code(), Some(0), "--ticks 0 应报错");
    let bad_script = run(&[
        "bench",
        "--seed",
        "1",
        "--script",
        "__no_such_script__",
        "--ticks",
        "10",
    ]);
    assert_ne!(bad_script.status.code(), Some(0), "未知脚本应报错");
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
