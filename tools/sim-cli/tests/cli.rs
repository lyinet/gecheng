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

fn check_s6(output: &std::process::Output, month: &str) {
    let golden: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/golden/s6.json")).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let version = format!("engine_rules_version={}", golden["engineRulesVersion"]);
    let hash = format!(
        "game_data_hash={}",
        golden["gameDataHash"].as_str().unwrap()
    );
    assert!(stderr.lines().any(|line| line == version));
    assert!(stderr.lines().any(|line| line == hash));
    assert_eq!(stderr_hash(output).unwrap(), golden["hash_by_month"][month]);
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
    assert_eq!(row1[1], "2800968", "第 1 月国库含 MS1、MS2 奖励");
    assert_eq!(row1[2], "-34032", "第 1 月净收支");
    assert_eq!(row1[3], "360", "第 1 月人口");
    assert_eq!(row1[4], "0", "第 1 月失业率");
    assert_eq!(row1[5], "80", "第 1 月综合满意度");
    assert_eq!(row1[6], "45", "demand_r");
    assert_eq!(row1[7], "13", "demand_c");
    assert_eq!(row1[8], "15", "demand_i");
    assert_eq!(row1[9], "1000", "power_supply");
    assert_eq!(row1[10], "152", "power_demand");
    assert_eq!(row1[11], "600", "water_supply");
    assert_eq!(row1[12], "114", "water_demand");
    assert_eq!(row1[13], "3", "首月已达成 MS1、MS2");
    // 第 2 行起城市已稳定在 800 名常住人口、300 电力需求和 220 用水需求。
    let row2: Vec<&str> = lines[2].split(',').collect();
    assert_eq!(row2[1], "3450632", "第 2 月国库再计入 MS3 奖励");
    assert_eq!(row2[2], "149664");
    assert_eq!(row2[3], "800");
    assert_eq!(row2[13], "7", "次月累计达成 MS1–MS3");
    assert_eq!(row2[4], "1666", "第 2 月失业率 16.66%");
    assert_eq!(row2[5], "66", "第 2 月综合满意度");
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
    assert_eq!(row12[1], "5277632", "第 12 月国库");
    check_s6(&out, "12");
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
    check_s6(&a, "120");

    let text = String::from_utf8(a.stdout.clone()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 121, "表头 + 120 行");
    let last: Vec<&str> = lines[120].split(',').collect();
    assert_eq!(last[0], "120");
    assert_eq!(last[1], "25009232", "S6 第 120 月国库");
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
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[test]
fn bench_rejects_mid_run_commands() {
    let out = run(&[
        "bench",
        "--seed",
        "1",
        "--script",
        "bankrupt_recover",
        "--ticks",
        "1",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("tick 300"));
    assert!(out.stdout.is_empty());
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

/// S3–S5 从真实开局建造，不能靠修改存档、忽略部分拒绝或提前领取援助造出场景。
#[derive(serde::Deserialize)]
struct ScriptStep {
    tick: u64,
    command: sim_protocol::types::SimCommand,
}

fn finance_opening(name: &str) -> (sim_core::SimEngine, Vec<ScriptStep>) {
    use sim_protocol::types::SimCommand;

    #[derive(serde::Deserialize)]
    struct Scenario {
        commands: Vec<ScriptStep>,
    }

    let script = repo_root().join(format!("tools/sim-cli/scripts/{name}.json"));
    let scenario: Scenario = serde_json::from_slice(&std::fs::read(script).unwrap()).unwrap();
    let mut seed = [0; 32];
    seed[0] = 1;
    let mut engine = sim_core::SimEngine::new_from_seed(seed).unwrap();
    let mut steps = scenario.commands.into_iter().peekable();
    while let Some(step) = steps.next_if(|s| s.tick == 0) {
        assert!(matches!(
            step.command,
            SimCommand::PlaceRoadPath { .. }
                | SimCommand::PlacePowerLinePath { .. }
                | SimCommand::PlaceBuilding { .. }
                | SimCommand::PlaceZoneRect { .. }
        ));
        let (result, _) = engine.apply_command(step.command);
        assert!(result.ok && result.rejected_tiles.is_empty(), "{result:?}");
    }
    (engine, steps.collect())
}

/// 用种子 1 重跑两次 CLI，并与直接驱动内核的月结和终态交叉核对。
fn check_finance_run(name: &str, engine: &sim_core::SimEngine) {
    let state = engine.state();
    let months = state.tick / sim_core::clock::TICKS_PER_MONTH;
    let count = months.to_string();
    let args = ["run", "--seed", "1", "--script", name, "--months", &count];
    let out = run(&args);
    let again = run(&args);
    for result in [&out, &again] {
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(stderr_hash(result).unwrap(), engine.compute_state_hash());
    }
    assert_eq!(out.stdout, again.stdout);
    let csv = String::from_utf8(out.stdout).unwrap();
    let rows = csv.lines().skip(1).collect::<Vec<_>>();
    assert_eq!(rows.len(), months as usize);
    for (i, row) in rows.iter().enumerate() {
        let fields = row.split(',').collect::<Vec<_>>();
        assert_eq!(fields[0], (i + 1).to_string());
        assert_eq!(fields[2], state.monthly_records[i].net_cents.to_string());
        if i + 1 == rows.len() {
            assert_eq!(fields[1], state.treasury_cents.to_string());
            assert_eq!(fields[3], state.population.to_string());
        }
    }
}

#[test]
fn s3_opening_poor_survives_twelve_months_without_an_aid_offer() {
    let (mut engine, steps) = finance_opening("opening_poor");
    assert!(steps.is_empty());
    let mut first_bankruptcy = None;
    for tick in 0..=12 * sim_core::clock::TICKS_PER_MONTH {
        if tick != 0 {
            engine.step_ticks(1);
        }
        assert!(!engine.emergency_aid_available(), "tick {tick}");
        if engine.is_bankrupt() {
            first_bankruptcy.get_or_insert(tick);
        }
    }
    // 防止空城或正常供水的布局也能靠“没有援助”通过。
    assert!(engine.state().population > 0);
    assert!(engine.hud_snapshot().water_outage);
    eprintln!("S3 首次破产 Tick：{first_bankruptcy:?}");
    check_finance_run("opening_poor", &engine);
}

#[test]
fn s4_bankrupt_recover_profits_with_only_taxes_and_budget_cuts() {
    use sim_core::clock::TICKS_PER_MONTH;
    use sim_protocol::types::SimCommand;

    let (mut engine, steps) = finance_opening("bankrupt_recover");
    assert!(!engine.is_bankrupt());
    engine.step_ticks(TICKS_PER_MONTH);
    // 首月结算后余额为 −71,760 分，MS1 奖励使国库转正，月报仍记亏损。
    assert_eq!(engine.state().population, 240);
    assert_eq!(engine.state().milestone_mask, 0b0001);
    assert_eq!(engine.state().last_month_net_cents, -171_760);
    assert_eq!(engine.state().treasury_cents, 28_240);
    assert!(!engine.is_bankrupt());
    // 短跑必须停在首月发奖后，不能越界执行次月调参。
    check_finance_run("bankrupt_recover", &engine);

    for step in steps {
        assert_eq!(step.tick, engine.state().tick);
        match step.command {
            SimCommand::SetTaxRates { .. } => {}
            SimCommand::SetBudget { power, water } => {
                assert!(power.is_none_or(|p| p < engine.state().budget_power));
                assert!(water.is_none_or(|w| w < engine.state().budget_water));
            }
            other => panic!("禁止的自救指令：{other:?}"),
        }
        let (result, _) = engine.apply_command(step.command);
        assert!(result.ok, "{result:?}");
    }
    let city = engine.state();
    assert_eq!((city.tax_r, city.tax_c, city.tax_i), (12, 12, 12));
    assert_eq!((city.budget_power, city.budget_water), (25, 25));
    engine.step_ticks(3 * TICKS_PER_MONTH);
    assert!(engine.state().monthly_records[1..]
        .iter()
        .any(|m| m.net_cents > 0));
    check_finance_run("bankrupt_recover", &engine);
}

#[test]
fn committed_fullbuild_fixture_matches_current_versions_and_loads() {
    use std::path::Path;

    use sim_core::game_data::GameData;
    use sim_core::preset_maps::COASTAL_PLAIN;
    use sim_core::save::{decode_envelope, ENGINE_RULES_VERSION, SAVE_SCHEMA_VERSION};
    use sim_protocol::types::{TerrainKind, TileOccupancy};

    // §10.5 只读仓库夹具，版本不符时由开发者显式重新生成。
    let fixture_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fullbuild.simsave");
    let bytes = std::fs::read(fixture_path).expect("读取满建夹具");
    let saved = decode_envelope(&bytes).expect("满建夹具须通过完整读档校验");
    let data = GameData::load_embedded().unwrap();
    assert_eq!(saved.header.schema_version, SAVE_SCHEMA_VERSION);
    assert_eq!(saved.header.engine_rules_version, ENGINE_RULES_VERSION);
    assert_eq!(saved.header.game_data_hash, data.game_data_hash);

    let state = saved.engine.state();
    assert_eq!(state.map_id, COASTAL_PLAIN);
    assert_eq!(state.milestone_mask, 15);
    let mut buildable = 0;
    let mut occupied = 0;
    let mut zones = [0; 3];
    for tile in &state.tiles {
        if tile.terrain == TerrainKind::Plain {
            buildable += 1;
            if tile.occupancy != TileOccupancy::Empty {
                occupied += 1;
            }
        }
        if let Some(zone) = tile.zone {
            assert_eq!(tile.occupancy, TileOccupancy::Building);
            assert_eq!(tile.level, 3, "区划格 {}", tile.index);
            zones[zone as usize] += 1;
        }
    }
    assert!(buildable > 0 && occupied * 10 >= buildable * 9);
    assert!(!zones.contains(&0));

    // 2×2 设施只数锚点，运转状态由内核恢复后的实际岗位和供给核对。
    let count = |id: &str| {
        state
            .tiles
            .iter()
            .filter(|t| t.is_anchor && t.def_id.as_deref() == Some(id))
            .count()
    };
    assert_eq!(count("ai_compute_center"), 2);
    assert_eq!(count("ai_auto_factory"), 2);
    for id in ["power_coal_s", "water_tower_s", "park_small"] {
        assert!(count(id) > 0, "缺少设施 {id}");
    }
    let hud = saved.engine.hud_snapshot();
    assert_eq!(hud.jobs_ai, 60);
    assert!(!hud.power_outage && !hud.water_outage);
}

#[test]
fn resume_and_bench_use_the_saved_tick_and_leave_the_source_intact() {
    use std::fs;

    let dir = std::env::temp_dir().join(format!("gecheng-cli-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("nested/opening.simsave");
    let file = path.to_str().unwrap();
    let first = run(&[
        "run",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--months",
        "1",
        "--save-out",
        file,
    ]);
    assert!(first.status.success());
    let original = fs::read(&path).unwrap();
    let saved = sim_core::save::decode_envelope(&original).unwrap();
    assert_eq!(saved.engine.state().tick, 300);
    assert_eq!(
        stderr_hash(&first).unwrap(),
        saved.engine.compute_state_hash()
    );

    let resumed = run(&["run", "--from", file, "--months", "1"]);
    let direct = run(&[
        "run",
        "--seed",
        "1",
        "--script",
        "opening_standard",
        "--months",
        "2",
    ]);
    assert!(resumed.status.success() && direct.status.success());
    let csv = String::from_utf8_lossy(&resumed.stdout);
    let direct_csv = String::from_utf8_lossy(&direct.stdout);
    assert_eq!(csv.lines().count(), 2);
    assert!(csv.lines().nth(1).unwrap().starts_with("2,"));
    assert_eq!(csv.lines().nth(1), direct_csv.lines().nth(2));
    assert_eq!(stderr_hash(&resumed), stderr_hash(&direct));

    for (unit, count) in [("--ticks", "300"), ("--months", "1")] {
        let timed = run(&["bench", "--from", file, unit, count]);
        assert!(timed.status.success());
        assert_eq!(stderr_hash(&timed), stderr_hash(&direct));
        assert!(timed.stdout.starts_with(b"avg_tick_us="));
    }
    let timed = run(&["save-bench", "--from", file, "--runs", "2"]);
    assert!(timed.status.success());
    let report = String::from_utf8(timed.stdout).unwrap();
    let mut lines = report.lines();
    for operation in ["save", "load"] {
        let mut duration = |stat: &str| {
            lines
                .next()
                .unwrap()
                .strip_prefix(&format!("{operation}_{stat}_us="))
                .unwrap()
                .parse::<u128>()
                .unwrap()
        };
        assert!(duration("p95") <= duration("max"));
    }
    assert!(lines.next().is_none());
    assert_eq!(fs::read(&path).unwrap(), original);
    let broken = dir.join("truncated.simsave");
    fs::write(&broken, &original[..original.len() - 1]).unwrap();
    let file = broken.to_str().unwrap();
    let bad = run(&["run", "--from", file, "--months", "1"]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(bad.stdout.is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ambiguous_sources_and_invalid_durations_are_usage_errors() {
    for args in [
        &["run", "--from", "a", "--seed", "1", "--months", "1"][..],
        &["bench", "--from", "a", "--ticks", "2", "--months", "1"],
        &["bench", "--from", "a", "--months", "0"],
        &["save-bench", "--from", "a", "--runs", "0"],
        &["generate-fullbuild"],
    ] {
        assert_eq!(run(args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn s5_compute_payback_uses_actual_operating_ticks_and_upkeep() {
    use sim_core::clock::TICKS_PER_MONTH;
    use sim_protocol::types::{SimCommand, TileCoord};

    let (mut city, steps) = finance_opening("opening_standard");
    assert!(steps.is_empty());
    city.step_ticks(2 * TICKS_PER_MONTH);
    assert_ne!(city.state().milestone_mask & 2, 0);
    // 同一月初分出对照组，只少建一座中心。两组同步调拨款，隔离月报中的新增维护费。
    let mut control = sim_core::SimEngine::from_state(city.state().clone()).unwrap();
    let (built, _) = city.apply_command(SimCommand::PlaceBuilding {
        def_id: "ai_compute_center".into(),
        anchor: TileCoord { x: 51, y: 10 },
        rotation: 0,
    });
    assert!(built.ok && built.rejected_tiles.is_empty(), "{built:?}");
    assert_eq!(built.total_cost_cents, 1_500_000);
    let data = city.game_data();
    let plant = data.find_building("power_coal_s").unwrap();
    let center = data.find_building("ai_compute_center").unwrap();
    assert_eq!(plant.cost_cents, 800_000);
    assert_eq!(plant.monthly_upkeep_cents, 40_000);
    assert_eq!((-center.power_delta, plant.power_delta), (450, 1_000));
    let draw = i64::from(-center.power_delta);
    let share = |cents: i64| cents * draw / i64::from(plant.power_delta);
    let invested = built.total_cost_cents + share(plant.cost_cents);
    let upkeep_share = share(plant.monthly_upkeep_cents);
    assert_eq!((invested, upkeep_share), (1_860_000, 18_000));

    for (power, water) in [(100, 100), (44, 100), (100, 0)] {
        for engine in [&mut city, &mut control] {
            let (result, _) = engine.apply_command(SimCommand::SetBudget {
                power: Some(power),
                water: Some(water),
            });
            assert!(result.ok, "{result:?}");
        }
        control.step_ticks(TICKS_PER_MONTH);
        let mut running = 0;
        for _ in 0..TICKS_PER_MONTH {
            city.step_ticks(1);
            running += u64::from(city.hud_snapshot().jobs_ai == 20);
        }
        let hud = city.hud_snapshot();
        assert_eq!(hud.power_outage, power == 44);
        assert_eq!(hud.water_outage, water == 0);
        let record = city.state().monthly_records.last().unwrap();
        let baseline = control.state().monthly_records.last().unwrap();
        let upkeep = record.road_upkeep_cents - baseline.road_upkeep_cents;
        assert_eq!(upkeep, 50_000);
        let net = record.ai_tax_cents - upkeep - upkeep_share * i64::from(power) / 100;
        if (power, water) == (100, 100) {
            assert_eq!(running, TICKS_PER_MONTH);
            assert_eq!((record.ai_tax_cents, net), (150_000, 82_000));
            assert!(invested >= 12 * net);
            let months = invested * 100 / net;
            assert_eq!(months, 2268);
            eprintln!("S5 running_ticks={running}/{TICKS_PER_MONTH} net_cents={net}");
            eprintln!("payback_months={}.{:02}", months / 100, months % 100);
        } else {
            assert_eq!((running, record.ai_tax_cents), (0, 0));
            assert!(net < 0, "停产仍付维护费，无法回本");
        }
    }
}
