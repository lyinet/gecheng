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
//! - 逐月在 `state.tick == 300n` 取一行 CSV。列序严格为 sim-rules §14，
//!   水电供需取月末值，仅 `happiness_avg`、`milestone` 留空。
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
use sim_protocol::types::{MonthRecord, SimCommand};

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

#[derive(Debug)]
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

    let csv = run_months(&mut engine, script, parsed.months)?;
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

fn run_months(engine: &mut SimEngine, script: Script, months: u64) -> Result<String, CliError> {
    let target_tick = months.saturating_mul(TICKS_PER_MONTH);
    let mut rows = vec![CSV_HEADER.to_string()];
    let mut commands = script.commands.into_iter().peekable();

    // tick t 的指令在完成 t 步后、下一步之前按脚本顺序执行。
    // 因此月末先采样，再应用次月的调参；不执行请求时段之外的指令。
    while engine.state().tick < target_tick {
        while let Some(entry) = commands.next_if(|entry| entry.tick == engine.state().tick) {
            // 被拒绝的指令不使跑批失败（与回放语义一致）。
            let _ = engine.apply_command(entry.command);
        }
        engine.step_ticks(1);
        let tick = engine.state().tick;
        if tick > 0 && tick.is_multiple_of(TICKS_PER_MONTH) {
            let month = tick / TICKS_PER_MONTH;
            let record = month_record(engine, month)?;
            rows.push(csv_row(month, engine, &record));
        }
    }

    Ok(rows.join("\n") + "\n")
}

/// 取第 `month` 个月（1-based）对应的月度记录；该月月结须已发生，且年月一致。
///
/// 月度表滚动保留最近 12 条（时间升序），第 `month` 月的记录就在表的最后一条：
/// 跑到 `tick == 300·month` 时，最新一次月结正是第 `month` 月。
fn month_record(engine: &SimEngine, month: u64) -> Result<MonthRecord, CliError> {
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

/// CSV 行：月末已实现字段全部输出，供需字段沿用现有协议占位列。
fn csv_row(month: u64, engine: &SimEngine, record: &MonthRecord) -> String {
    let hud = engine.hud_snapshot();
    let water = engine.water_grid();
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
        Some(hud.power_supply.to_string()),    // power_supply
        Some(hud.power_demand.to_string()),    // power_demand
        Some(water.water_supply.to_string()),  // water_supply
        Some(water.water_demand.to_string()),  // water_demand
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_script_still_closes_the_requested_month() {
        let mut engine = SimEngine::new_from_seed([0; 32]).unwrap();
        let csv = run_months(&mut engine, Script { commands: vec![] }, 1).unwrap();
        assert_eq!(engine.state().tick, TICKS_PER_MONTH);
        assert_eq!(csv.lines().count(), 2);
        assert!(csv.lines().nth(1).unwrap().starts_with("1,5000000,0,0,"));
    }

    #[test]
    fn run_samples_before_boundary_commands_and_stops_at_the_requested_close() {
        let mut engine = SimEngine::new_from_seed([0; 32]).unwrap();
        let script = serde_json::from_value(serde_json::json!({"commands": [
            {"tick": 0, "command": {"type": "PlaceBuilding", "def_id": "power_coal_s",
                "anchor": {"x": 4, "y": 8}, "rotation": 0}},
            {"tick": 150, "command": {"type": "SetBudget", "power": 60}},
            {"tick": 150, "command": {"type": "SetBudget", "power": 40}},
            {"tick": 150, "command": {"type": "SetBudget", "power": 101}},
            {"tick": 300, "command": {"type": "SetBudget", "power": 100}},
            {"tick": 600, "command": {"type": "SetBudget", "power": 10}},
            {"tick": 601, "command": {"type": "SetBudget", "power": 20}}
        ]}))
        .unwrap();
        let csv = run_months(&mut engine, script, 2).unwrap();
        let rows: Vec<_> = csv
            .lines()
            .skip(1)
            .map(|r| r.split(',').collect::<Vec<_>>())
            .collect();
        assert_eq!(rows.len(), 2);
        // 同 Tick 最后一次合法拨款为 40%，越界提交被拒绝。首月维护 400 × (1 + 0.4) / 2。
        assert_eq!((rows[0][2], rows[0][9]), ("-28000", "400"));
        assert_eq!((rows[1][2], rows[1][9]), ("-40000", "1000"));
        assert_eq!(engine.state().tick, 600);
        assert_eq!(engine.state().budget_power, 100);
        assert_eq!(
            engine.state().command_seq,
            5,
            "拒绝也记流水，终点及以后的指令不执行"
        );
    }
}
