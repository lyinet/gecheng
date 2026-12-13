# 格城 v0.0.0.4 IPC 与接口确认

本文件是 `v0.0.0.4` 的接口确认定论（架构师，2026-12-13），口径遵循
`docs/tech-architecture.md`（§5.2 状态同步、§6.1 Tick 执行顺序、§6.3 状态哈希、§6.4 sim-cli）、
`docs/sim-rules.md`（§2、§7 税收与月结、§14 跑批）、`docs/ipc-v0.0.0.3.md`
与 `.worktrees/pm-0004/docs/iterations/v0.0.0.4.md`（产品验收单 §2.3）。
上一版 tag `v0.0.0.3` 已于本确认时打在 `main` 的 `704c200`（含原基点 `788e190`），
本版工作在独立工作树 `.worktrees/arch-0004` 的 `dev/0.0.0.4-arch`（基线 `704c200`）上进行，
主目录与 `main` 不动。版本号由架构师在本分支执行一次 `node scripts/version.mjs bump d`
进为 `0.0.0.4`（工程三段号 `0.0.4`），后端、前端、测试从本分支切出各自的分支，不再改版本号；
合入本版前先确认 `main` 上已有 tag `v0.0.0.3`，没有就停下说明、不要合入（D-V-22）。
本版两处已裁决口径照此执行，不可推翻：负数金额沿用现有 `formatYuan` 绝对值向下取整
（-¥17.20 显示 -¥17），不改已上线显示代码；sim-cli CSV 金额单位为分，`demand_r`
输出内核实际值（E1 下恒为 50）。

## 1. sim-protocol 既有类型不变项

`SimCommand` / `CommandResult` / `CommandErrorCode` 本版**不增删字段、不改形状**。已生效的四条指令
（`PlaceRoadPath` / `PlacePowerLinePath` / `PlaceZoneRect` / `BulldozeRect`）及
`PlaceBuilding` / `SetTaxRates` / `SetBudget` / `AcceptEmergencyAid` 的既有定义照旧，
本版不新开放任何指令。错误码口径不变：合法格总价大于国库走
`InsufficientFunds { needed_cents, available_cents }`；付费建造且国库 ≤ 0 走
`Bankrupt`（不带金额）。国库为负数同样满足 `≤ 0`，故负国库时铺路、画区照旧返
`Bankrupt`，拆除照旧不查国库（现有 `command.rs` 判定不改；验收 1 的负国库链按现行代码可达：
铺 499 格路后国库 ¥100 → 第 1 个月维护 ¥998 → **-¥898** → 铺路/画区 `Bankrupt` →
拆 10 格返 ¥300 → **-¥598**，后端用例须逐条断言）。
`SAVE_SCHEMA_VERSION`、`ENGINE_RULES_VERSION` 本版沿袭先例不升（磁盘存档 0.0.6.0 才上线；
S6 黄金哈希本版首生成，无旧值对齐问题），但须注意本版起 `SimState` 结构新增见 §4 的三个字段，
内存序列化往返须保持一致。

## 2. 本版裁定

### 2.1 Tick 执行序号口径（本版最易错，写死）

以 Tick 执行序号为准：状态 `tick == t` 时执行序号为 t 的 Tick，顺序固定为
**① commands scheduled at t（外部在 `state.tick == t` 时调用 `apply_command` 即属 t 号 Tick）
→ ② 计税累加（用累加时刻的 `population` / 道路数，即指令后、日结前的状态）
→ ③ 日结 K1（`t % 10 == 9`）→ ④ 月结 K2（`t % 300 == 299`，在日结之后）
→ ⑤ `tick += 1`，日期取 `tick_to_date(tick)`**。
现有内核 `step_one_tick` 是「先递增再日结」，后端须重排为上述顺序或等价重排；
现有整日步进用例（10 的倍数步长）在日粒度可观测等价，不应受影响，但后端须全量回归 `cargo test`。
第 n 个月执行序号 `300n−1` 的月结，记录月份为第 n 月
（年月由 `tick_to_date(300(n−1))` 取，如 tick 299 月结记第 1 年 1 月，tick 599 记第 1 年 2 月）。
月结只做 sim-rules §7.3 第 1、2 步（结算国库、记账）：`net = tax_R − upkeep`，国库 `+= net`，
**不夹 0**，写月度记录并设 `last_month_net_cents = net`，滚动保留最近 12 条；第 3–5 步本版不做。

验收边界数字（由上述口径唯一确定，后端用例照此断言）：
第 1 个月住宅税 13,800 居民·Tick（30 人段 300 + 60 段 600 + 90 段 900 + 100 段 12,000，
要求计税在日结前、落成 Tick 当次不计新人口）→ ¥82.80，维护 ¥100，净 **-¥17.20**，
国库 ¥44,482.80；第 2 个月整月 100 人、50 格路 → 税 ¥180、维护 ¥100、净 **+¥80**；
tick 150 铺 1 格路当月计 150 次 → 维护 **¥1.00**；一格路只存活 1 次执行 →
`acc_upkeep += 20,000`，当月维护 0 分，余数 20,000 留下月并进状态哈希。
月中暂停不推进 Tick（壳层假时钟既有口径），月税额不变、月末哈希不变（验收 2）。

### 2.2 金额显示与 CSV 单位（两处已裁决）

负数金额显示沿用现有 `formatYuan` / `formatSignedCurrencyYuan`：绝对值向下取整再加符号，
-1,720 分 →「-¥17」，8,000 分 →「+¥80」，0 →「¥0」，4,448,280 分 →「¥44,482」，
-89,800 分 →「-¥898」。不为显示改已上线代码。sim-cli CSV 金额列（`treasury`、`net`）
单位为分（整数，可负），`demand_r` 输出内核 HUD 有效值（E1 开启 = 50），其余未实现列输出
**空值**（行尾空字段、保留逗号），不填 0。

## 3. 协议新增：MonthRecord 与 HudSnapshot.monthly_records（D-T-47）

新增结构（`crates/sim-protocol/src/types.rs`，派生 Serialize/Deserialize/TS，
三金额字段标 `#[ts(type = "number")]`）：

```rust
pub struct MonthRecord {
    pub year: u32,
    pub month: u8, // 1..=12
    pub residential_tax_cents: i64, // 住宅税（分）
    pub road_upkeep_cents: i64,     // 道路维护（分）
    pub net_cents: i64,             // 税 − 维护（可为负）
}
```

`HudSnapshot` 新增字段 `monthly_records: Vec<MonthRecord>`（置于 `last_month_net_cents` 之后）。
语义定死：**内核维护为时间升序（最早在前）、最多 12 条，月结时 push、超 12 条丢最旧；
前端展示倒序（最新在最上）**；月结前为空数组。理由：状态同步只有 HudSnapshot + 脏地块 +
state_seq 三样（tech §5.2），FullSnapshot 已含 hud 可自动携带，每帧带 ≤12 条小记录开销可忽略，
故**不新增 IPC 命令、不在 StateFrame 顶层单列**。`last_month_net_cents` 语义不变
（最近一次月结 net，月结前 0），本版真正生效。未来列（商业税等）以新增字段方式扩
`MonthRecord`，届时再补决策，本版不预留空字段。
安全整数校验：`HudSnapshot::validate_safe_integers` 逐条校验三金额字段；
`bridge.ts` 的 `validateFullSnapshotSafeIntegers` / `validateStateFrameSafeIntegers`
同步逐条校验（对旧测试助手缺字段对象防御式 `(… ?? [])`）。
架构分支已落脚手架：types.rs、state 的 `hud_snapshot()`、bridge.ts 校验、mock 薄桩默认空表，
并重新生成 `generated.ts`（本版预期漂移，合入前核对无其它漂移）。

## 4. 内核状态新增字段（后端实现逻辑，架构定名与公式）

`SimState` 新增三字段（架构分支已加字段并初始化全零/空，计税与月结逻辑留后端实现）：

- `acc_tax_r: i64`：住宅税累加器分子。每 Tick `acc_R += population × 2000 × tax_r × m_tax`
  （`tax_r` 取状态税率，`m_tax` 本版恒 100）；月结 `tax_R = acc_tax_r.div_euclid(3_000_000)`，
  余数 `rem_euclid` 留存。
- `acc_upkeep: i64`：维护费累加器。每 Tick `acc_up += road_count × monthly_upkeep_cents × b`
  （`b` 本版恒 100；200 = 道路 `monthly_upkeep_cents` 从 game-data 读，禁止写死第二份；
  road_count 以地块表 `occupancy == Road` 现场计数为准，如用缓存计数须与地块表一致）；
  月结 `upkeep = acc_upkeep.div_euclid(30_000)`，余数留存。
- `monthly_records: Vec<MonthRecord>`：月结 push，超 12 条 `remove(0)` 丢最旧。

中间量用 i128 计算后 checked 转 i64；本版上限下不溢出（人口 ≤ 40960、道路 ≤ 4096），
溢出按不可达缺陷处理（触发即 panic，由 sim-cli 非零退出兜底）。
`hud_snapshot()` 输出 `monthly_records` 克隆；`demand_r` 改为 E1 开启时取
`growth::E1_DEMAND_R`（50）、否则 0，与 growth 的 quota 输入同源（架构分支已落此一行输出；
§6.3 需求公式上线时随 E1 移除整体替换）。

## 5. 状态哈希新增编码

在财政段 `last_month_net_cents` 之后追加（顺序定死）：`acc_tax_r`（i64 LE）、
`acc_upkeep`（i64 LE）、`monthly_records` 长度（u32 LE）+ 逐条（`year` u32 LE、`month` u8、
三金额各 i64 LE）。回放须能跨月结重演：同种子同指令流跨 2 个月回放 2 次、每次月结后
哈希一致；内存往返覆盖累加器余数与月度表、哈希不变（tech §6.3）。

## 6. sim-cli 接口（后端实现；验收 3、4）

`tools/sim-cli` 纳入 cargo workspace，包名自定、二进制名 `sim-cli`，依赖 sim-core /
sim-protocol / serde_json（workspace 依赖，**不引入 clap**，手工解析参数），与桌面端共用
sim-core 与校验器。本版**只做一个子命令**：

```
sim-cli run --seed <n> --script <名> --months <n> [--out <csv 文件>]
```

- `--seed <n>`：u64 十进制，编码 `seed[0..8] = n.to_le_bytes()`、其余 24 字节为 0
  （n=1 即种子 1：第 1 字节为 1、其余为 0，sim-rules §14）；用 `SimEngine::new_from_seed`
  初始化（`city_id` 由种子派生）。
- `--script <名>`：在 `tools/sim-cli/scripts/<名>.json` 查找（从仓库根运行）。
  脚本 schema：`{"commands":[{"tick":0,"command":{…}}, …]}`，字段名 `tick` / `command`，
  command 形状与 ReplayEntry 中 command 的 serde 标签形式一致，
  如 `{"type":"PlaceRoadPath","start":{"x":10,"y":10},"end":{"x":49,"y":10},"bend":"horizontal_first"}`。
  `tick` 必须非递减（乱序、负数、解析失败非零退出）；条目按 tick 先后、文件内顺序应用；
  被拒绝的指令**不**使跑批失败（与回放语义一致）。
- 执行循环：`while state.tick < entry.tick { step }` → `apply_command(entry.command)` →
  全部条目后 step 至 `state.tick == months × 300`。逐月在 `state.tick == 300n` 时取一行：
  该月记录须存在且 year/month 与第 n 月一致（不一致即错误退出）；`treasury` 取状态国库，
  `net` 取该月记录 `net_cents`，`population` 取月结后状态人口；每行校验人口 ≥ 0。
- CSV 列序严格为 sim-rules §14：`month, treasury, net, population, unemployment_bp,
  happiness_avg, demand_r, demand_c, demand_i, power_supply, power_demand, water_supply,
  water_demand, milestone`。`month` 为 1..=months 序号；`treasury`、`net` 为分；
  `population`、`demand_r`（E1 = 50）为内核有效值；其余 9 列
  （`unemployment_bp`、`happiness_avg`、`demand_c`、`demand_i`、`power_supply`、
  `power_demand`、`water_supply`、`water_demand`、`milestone`）输出**空值**。
- 输出与哈希：`--out` 时 CSV（含表头）只写文件、stdout 不输出 CSV；无 `--out` 时 CSV 进
  stdout，stdout 永远是纯 CSV。最终状态哈希（`compute_state_hash()`）在全部情况下打到
  **stderr** 一行 `state_hash=<64 位小写 hex>`。成功退出码 0；用法错误（缺参/未知参/
  months<1/seed 非数字或溢出）非零（建议 2）；脚本找不到/解析失败/不变量破坏/溢出 panic
  非零（建议 1）；测试只断言 `== 0` 与 `!= 0`。
- 12/60/120 月末哈希取法定死：以 `--months 12`、`--months 60`、`--months 120` 三次运行
  各自 stderr 的最终 `state_hash` 组装 `tests/golden/s6.json`（同种子同脚本前缀确定性
  保证等价于 120 月内截取），不新增取哈希参数。s6.json 字段定名：
  `{"seed":1,"script":"opening_standard","hash_by_month":{"12":"…","60":"…","120":"…"},
  "engineRulesVersion":1,"gameDataHash":"…","scriptSha256":"<opening_standard.json 字节 SHA-256>"}`；
  `engineRulesVersion` 取 `sim_protocol::save::ENGINE_RULES_VERSION`，`gameDataHash` 取
  `engine.game_data().game_data_hash`，脚本哈希由测试对文件字节算 sha256。
- `opening_standard.json` 内容（PM 已定）：tick 0 三条：`PlaceRoadPath` (10,10)–(49,10)
  `horizontal_first`；`PlaceZoneRect residential` (10,9)–(49,9)；`PlaceZoneRect residential`
  (10,11)–(49,11)，合计 ¥8,000，之后不再操作。规则核对：S1 第 1 行人口 480、净 +¥136
  （税 ¥216 − 维护 ¥80），第 2 行人口 800、净 +¥1,247.80，第 3–12 行人口 800、净各 +¥1,360，
  第 12 行国库 ¥56,983.80；S6 第 120 行人口 800、国库 ¥203,863.80。10 年墙钟用时原样记进
  迭代记录 §6，不判达标。

## 7. 前端 testid（新增名单，架构定；验收 6）

顶栏 `hud-net-income` 照帧显示 `last_month_net_cents`（首次月结前 ¥0），既有 testid 不变。
新增：`finance-entry`（顶栏财政入口按钮，点击打开抽屉，纯前端状态，不发 IPC、不影响倍速/回放）、
`finance-drawer`（抽屉容器，340px，布局流内占位、canvas 随之变窄，关闭时不渲染）、
`finance-close`（关闭按钮）、`finance-table`（月度表格，4 列头：月份/住宅税/道路维护/净收支）、
`finance-empty`（空表提示「还没有月结记录」时渲染；空表时不渲染数据行）、
`finance-row`（每行重复，带 `data-year` / `data-month` 属性供断言）。
单元格按列序：月份文本 `第 ${year} 年 ${month} 月`（照记录的 year/month，不自算）；
税/维护用 `formatYuan`，净用 `formatSignedCurrencyYuan`（现有函数，裁决口径见 §2.2）；
**三数照记录原样显示不重算**（验收 6 对不上的注入值 ¥123/¥45/+¥999 须照原样显示，前端不相减）。
展示倒序、最多 12 行。画布占比口径：抽屉打开、1440×760、顶栏高 ≤48px 时画布宽 1100，
面积比 ≈71.5% ≥ 70%。浏览器薄桩只注入不计算，默认 HUD 的 `monthly_records` 为空数组。

## 8. 版本、分支纪律与遗留

架构分支已 `bump d` 进位（VERSION + Cargo.toml + package.json + apps/desktop/package.json +
tauri.conf.json，以及构建同步的 Cargo.lock，如有）。后端实现 §4/§5/§6 与 Tick 重排，
前端实现 §7 抽屉，测试按验收单四层写用例并首跑 S1/S6、生成 s6.json。各角色从
`dev/0.0.0.4-arch` 的架构提交切分支。后端切分支基点、前端切分支基点、测试切分支基点
在各角色收尾报告中写明。合入 v0.0.0.4 时由架构代提交 PM docs
（`docs/iterations/v0.0.0.4.md` 与 `decisions.md` 的 D-V-24 及 §6 试玩行两处 hunk——
架构分支只加了 D-T-47 一行，不带 PM 改动），合入前确认 `main` 上已有 tag `v0.0.0.3`。
