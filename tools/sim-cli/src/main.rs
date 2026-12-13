//! 格城 sim-cli 跑批工具（P0-09，tech-architecture §6.4，D-V-13）。
//!
//! 与桌面端共用同一个 `sim-core` 和同一套指令校验器，不另写规则（T8、D-T-18）。
//! 本版有两个子命令：
//!
//! ```text
//! sim-cli run --seed <n> --script <名> --months <n> [--out <csv 文件>]
//! sim-cli bench --seed <n> --script <名> --ticks <n>
//! ```
//!
//! - `--seed <n>`：u64 十进制，编码 `seed[0..8] = n.to_le_bytes()`、其余 24 字节为 0。
//! - `--script <名>`：在 `tools/sim-cli/scripts/<名>.json` 查找（从仓库根运行）。
//!   脚本 schema `{"commands":[{"tick":0,"command":{…}}, …]}`，`tick` 必须非递减。
//! - 逐月在 `state.tick == 300n` 取一行 CSV。列序严格为 sim-rules §14；本版有值的是
//!   `month`、`treasury`、`net`、`population`、`unemployment_bp`、`demand_r`、`demand_c`、`demand_i`
//!   （三项需求与失业率取月末当前状态的实时导出，sim-rules §6.2–§6.3），其余 6 列输出空值。
//! - `bench`：脚本条目必须全部在 tick 0（开局布局，计时开始前全部应用），随后连续 step `<n>` 个 Tick，
//!   逐 Tick 用单调时钟单独计时；stdout 两行 `avg_tick_us=<整数>`、`max_tick_us=<整数>`
//!   （微秒，avg = 总和 ÷ ticks 向下取整），stderr 一行 `state_hash=<64 位小写 hex>`。
//! - 最终状态哈希打到 stderr：`state_hash=<64 位小写 hex>`，另加 `engine_rules_version=<n>`
//!   和 `game_data_hash=<64 位 hex>`（供生成 `tests/golden/s6.json`）。
//! - 退出码：成功 0；用法错误 2；脚本找不到/解析失败/不变量破坏 1。

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::process::ExitCode;
use std::time::Instant;

use sim_core::clock::TICKS_PER_MONTH;
use sim_core::SimEngine;
use sim_protocol::save::ENGINE_RULES_VERSION;
use sim_protocol::types::{HudSnapshot, SimCommand};

const EXIT_OK: u8 = 0;
const EXIT_USAGE: u8 = 2;
const EXIT_RUNTIME: u8 = 1;

const CSV_HEADER: &str = "month,treasury,net,population,unemployment_bp,happiness_avg,demand_r,demand_c,demand_i,power_supply,power_demand,water_supply,water_demand,milestone";

/// 脚本里一条指令：指定 Tick + SimCommand。
#[derive(serde::Deserialize)]
struct ScriptCommand {
    tick: u64,
    command: SimCommand,
}

/// 脚本根结构。
#[derive(serde::Deserialize)]
struct Script {
    commands: Vec<ScriptCommand>,
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|s| s.to_str()) {
        Some("run") => match run_command(&args[1..]) {
            Ok(()) => ExitCode::from(EXIT_OK),
            Err(CliError::Usage(msg)) => {
                eprintln!("用法错误：{msg}");
                ExitCode::from(EXIT_USAGE)
            }
            Err(CliError::Runtime(msg)) => {
                eprintln!("运行错误：{msg}");
                ExitCode::from(EXIT_RUNTIME)
            }
        },
        Some("bench") => match bench_command(&args[1..]) {
            Ok(()) => ExitCode::from(EXIT_OK),
            Err(CliError::Usage(msg)) => {
                eprintln!("用法错误：{msg}");
                ExitCode::from(EXIT_USAGE)
            }
            Err(CliError::Runtime(msg)) => {
                eprintln!("运行错误：{msg}");
                ExitCode::from(EXIT_RUNTIME)
            }
        },
        other => {
            eprintln!(
                "未知子命令：{:?}\n用法：sim-cli run --seed <n> --script <名> --months <n> [--out <csv 文件>]\n      sim-cli bench --seed <n> --script <名> --ticks <n>",
                other
            );
            ExitCode::from(EXIT_USAGE)
        }
    }
}

enum CliError {
    Usage(String),
    Runtime(String),
}

/// 解析后的 `run` 参数。
struct RunArgs {
    seed: u64,
    script: String,
    months: u64,
    out: Option<String>,
}

fn run_command(args: &[OsString]) -> Result<(), CliError> {
    let parsed = parse_run_args(args)?;

    // 种子：seed[0..8] = n.to_le_bytes()，其余 24 字节为 0（sim-rules §14）。
    let mut seed = [0u8; 32];
    seed[..8].copy_from_slice(&parsed.seed.to_le_bytes());

    let script_path = format!("tools/sim-cli/scripts/{}.json", parsed.script);
    let raw = std::fs::read_to_string(&script_path)
        .map_err(|e| CliError::Runtime(format!("读取脚本 {script_path} 失败：{e}")))?;
    let script: Script = serde_json::from_str(&raw)
        .map_err(|e| CliError::Runtime(format!("解析脚本 {script_path} 失败：{e}")))?;

    // tick 必须非递减。
    for pair in script.commands.windows(2) {
        if pair[1].tick < pair[0].tick {
            return Err(CliError::Runtime(format!(
                "脚本 tick 必须非递减：遇到 {} 后跟 {}",
                pair[0].tick, pair[1].tick
            )));
        }
    }

    let mut engine = SimEngine::new_from_seed(seed).map_err(CliError::Runtime)?;

    // 执行循环：while state.tick < entry.tick { step } → apply_command(entry.command)。
    for entry in &script.commands {
        if entry.tick > engine.state().tick {
            let delta = entry.tick - engine.state().tick;
            engine.step_ticks(delta);
        }
        // 被拒绝的指令不使跑批失败（与回放语义一致）。
        let _ = engine.apply_command(entry.command.clone());
    }

    let target_tick = parsed.months.saturating_mul(TICKS_PER_MONTH);
    let mut rows: Vec<String> = vec![CSV_HEADER.to_string()];

    // 逐 Tick 推进到 target_tick，在每个 300n 处取一行。
    while engine.state().tick < target_tick {
        engine.step_ticks(1);
        let tick = engine.state().tick;
        if tick > 0 && tick % TICKS_PER_MONTH == 0 {
            let month = tick / TICKS_PER_MONTH;
            let hud = engine.hud_snapshot();
            let record = month_record(&engine, month)?;
            // 人口为 u32（已从内核 i32 clamp），这里不可能为负；保留取值以确保逐月读取。
            let _population = hud.population;
            rows.push(csv_row(month, &hud, &record));
        }
    }

    let csv = rows.join("\n") + "\n";
    match parsed.out {
        Some(path) => {
            if !path.is_empty() && path != "-" {
                std::fs::write(&path, csv)
                    .map_err(|e| CliError::Runtime(format!("写 CSV {path} 失败：{e}")))?;
            } else {
                print!("{csv}");
            }
        }
        None => print!("{csv}"),
    }

    let game_data_hash = engine.game_data().game_data_hash.clone();
    eprintln!("state_hash={}", engine.compute_state_hash());
    eprintln!("engine_rules_version={ENGINE_RULES_VERSION}");
    eprintln!("game_data_hash={game_data_hash}");
    Ok(())
}

/// 取第 `month` 个月（1-based）对应的月度记录；该月月结须已发生，且年月一致。
///
/// 月度表滚动保留最近 12 条（时间升序），第 `month` 月的记录就在表的最后一条：
/// 跑到 `tick == 300·month` 时，最新一次月结正是第 `month` 月。
fn month_record(
    engine: &SimEngine,
    month: u64,
) -> Result<sim_protocol::types::MonthRecord, CliError> {
    let records = &engine.state().monthly_records;
    let Some(record) = records.last() else {
        return Err(CliError::Runtime(format!("第 {month} 月没有月度记录")));
    };
    let expected = sim_core::clock::tick_to_date((month - 1) * TICKS_PER_MONTH);
    if record.year != expected.year || record.month != expected.month {
        return Err(CliError::Runtime(format!(
            "第 {month} 月记录年月不一致：记录 {}-{}，期望 {}-{}",
            record.year, record.month, expected.year, expected.month
        )));
    }
    Ok(record.clone())
}

/// CSV 行：month/treasury/net/population/unemployment_bp/demand_r/demand_c/demand_i 有值，其余 6 列为空值。
fn csv_row(month: u64, hud: &HudSnapshot, record: &sim_protocol::types::MonthRecord) -> String {
    // month, treasury, net, population, unemployment_bp, happiness_avg, demand_r,
    // demand_c, demand_i, power_supply, power_demand, water_supply, water_demand, milestone
    let fields: [Option<String>; 14] = [
        Some(month.to_string()),
        Some(hud.treasury_cents.to_string()),
        Some(record.net_cents.to_string()),
        Some(hud.population.to_string()),
        Some(hud.unemployment_bp.to_string()), // unemployment_bp（§6.2 实时导出）
        None,                                  // happiness_avg
        Some(hud.demand_r.to_string()),        // demand_r（§6.3 公式）
        Some(hud.demand_c.to_string()),        // demand_c
        Some(hud.demand_i.to_string()),        // demand_i
        None,                                  // power_supply
        None,                                  // power_demand
        None,                                  // water_supply
        None,                                  // water_demand
        None,                                  // milestone
    ];
    fields
        .iter()
        .map(|f| f.clone().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(",")
}

/// 解析后的 `bench` 参数。
struct BenchArgs {
    seed: u64,
    script: String,
    ticks: u64,
}

/// `bench` 子命令：单 Tick 测时（`docs/ipc-v0.0.1.0.md` §6）。
fn bench_command(args: &[OsString]) -> Result<(), CliError> {
    let parsed = parse_bench_args(args)?;

    let mut seed = [0u8; 32];
    seed[..8].copy_from_slice(&parsed.seed.to_le_bytes());

    let script_path = format!("tools/sim-cli/scripts/{}.json", parsed.script);
    let raw = std::fs::read_to_string(&script_path)
        .map_err(|e| CliError::Runtime(format!("读取脚本 {script_path} 失败：{e}")))?;
    let script: Script = serde_json::from_str(&raw)
        .map_err(|e| CliError::Runtime(format!("解析脚本 {script_path} 失败：{e}")))?;
    for entry in &script.commands {
        if entry.tick != 0 {
            return Err(CliError::Runtime(format!(
                "bench 只接受 tick 0 的开局布局：遇到 tick {}",
                entry.tick
            )));
        }
    }

    let mut engine = SimEngine::new_from_seed(seed).map_err(CliError::Runtime)?;
    for entry in &script.commands {
        let _ = engine.apply_command(entry.command.clone());
    }

    // 逐 Tick 单独计时（不含脚本应用、初始化与任何 IO）。
    let mut total_us: u128 = 0;
    let mut max_us: u128 = 0;
    for _ in 0..parsed.ticks {
        let started = Instant::now();
        engine.step_ticks(1);
        let elapsed = started.elapsed().as_micros();
        total_us += elapsed;
        if elapsed > max_us {
            max_us = elapsed;
        }
    }
    let avg_us = total_us / u128::from(parsed.ticks);

    println!("avg_tick_us={avg_us}");
    println!("max_tick_us={max_us}");
    eprintln!("state_hash={}", engine.compute_state_hash());
    Ok(())
}

fn parse_bench_args(args: &[OsString]) -> Result<BenchArgs, CliError> {
    let mut seed: Option<u64> = None;
    let mut script: Option<String> = None;
    let mut ticks: Option<u64> = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i]
            .to_str()
            .ok_or_else(|| CliError::Usage("参数不是合法 UTF-8".into()))?;
        let take_value = |idx: usize| -> Result<String, CliError> {
            args.get(idx + 1)
                .and_then(|v| v.to_str())
                .map(|s| s.to_string())
                .ok_or_else(|| CliError::Usage(format!("{flag} 缺少取值")))
        };
        match flag {
            "--seed" => {
                let v = take_value(i)?;
                seed = Some(
                    v.parse::<u64>()
                        .map_err(|_| CliError::Usage(format!("--seed 必须是非负整数：{v}")))?,
                );
                i += 2;
            }
            "--script" => {
                script = Some(take_value(i)?);
                i += 2;
            }
            "--ticks" => {
                let v = take_value(i)?;
                let t = v
                    .parse::<u64>()
                    .map_err(|_| CliError::Usage(format!("--ticks 必须是非负整数：{v}")))?;
                if t < 1 {
                    return Err(CliError::Usage("--ticks 必须 ≥ 1".into()));
                }
                ticks = Some(t);
                i += 2;
            }
            other => return Err(CliError::Usage(format!("未知参数：{other}"))),
        }
    }

    Ok(BenchArgs {
        seed: seed.ok_or_else(|| CliError::Usage("缺少 --seed".into()))?,
        script: script.ok_or_else(|| CliError::Usage("缺少 --script".into()))?,
        ticks: ticks.ok_or_else(|| CliError::Usage("缺少 --ticks".into()))?,
    })
}

fn parse_run_args(args: &[OsString]) -> Result<RunArgs, CliError> {
    let mut seed: Option<u64> = None;
    let mut script: Option<String> = None;
    let mut months: Option<u64> = None;
    let mut out: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i]
            .to_str()
            .ok_or_else(|| CliError::Usage("参数不是合法 UTF-8".into()))?;
        let take_value = |idx: usize| -> Result<String, CliError> {
            args.get(idx + 1)
                .and_then(|v| v.to_str())
                .map(|s| s.to_string())
                .ok_or_else(|| CliError::Usage(format!("{flag} 缺少取值")))
        };
        match flag {
            "--seed" => {
                let v = take_value(i)?;
                seed = Some(
                    v.parse::<u64>()
                        .map_err(|_| CliError::Usage(format!("--seed 必须是非负整数：{v}")))?,
                );
                i += 2;
            }
            "--script" => {
                script = Some(take_value(i)?);
                i += 2;
            }
            "--months" => {
                let v = take_value(i)?;
                let m = v
                    .parse::<u64>()
                    .map_err(|_| CliError::Usage(format!("--months 必须是非负整数：{v}")))?;
                if m < 1 {
                    return Err(CliError::Usage("--months 必须 ≥ 1".into()));
                }
                months = Some(m);
                i += 2;
            }
            "--out" => {
                out = Some(take_value(i)?);
                i += 2;
            }
            other => return Err(CliError::Usage(format!("未知参数：{other}"))),
        }
    }

    Ok(RunArgs {
        seed: seed.ok_or_else(|| CliError::Usage("缺少 --seed".into()))?,
        script: script.ok_or_else(|| CliError::Usage("缺少 --script".into()))?,
        months: months.ok_or_else(|| CliError::Usage("缺少 --months".into()))?,
        out,
    })
}
