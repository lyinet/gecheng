# 格城 v0.0.1.0 IPC 与接口确认

本文件是 `v0.0.1.0` 的接口确认定论（架构师，2026-12-13），口径遵循
`docs/tech-architecture.md`（§4.3/§4.4 门禁、§5.2 状态同步、§6.1 Tick 执行顺序、§6.3 状态哈希、§6.4 sim-cli）、
`docs/sim-rules.md`（§5 成长、§6 劳动力/失业/需求、§7 税收与月结、§14 跑批）、`docs/ipc-v0.0.0.4.md`
与 `.worktrees/pm-0010/docs/iterations/v0.0.1.0.md`（产品验收单 §2.3、§8）。
上一版 tag `v0.0.0.4` 已在 `main` 的 `4ba0e73`，本版工作在独立工作树
`.worktrees/arch-0010` 的 `dev/0.0.1.0-arch`（基线 `4ba0e73`）上进行，主目录与 `main` 不动。
版本号由架构师在本分支执行一次 `node scripts/version.mjs bump c` 进为 `0.0.1.0`
（工程三段号 `0.0.1000`），后端、前端、测试、运维从本分支的架构提交切出各自的分支，不再改版本号；
合入本版前先确认 `main` 上已有 tag `v0.0.0.4`，没有就停下说明、不要合入（D-V-22）。
验收单两处待裁决的采纳结论：`ENGINE_RULES_VERSION` 由 1 升 2（§2.4，D-T-48）；
10 年跑批墙钟门禁冻结 **10 秒**（release、本机，§6，合入时补进 tech §4.4）。

## 1. sim-protocol 既有类型不变项

`SimCommand` / `CommandResult` / `CommandErrorCode` 本版**不增删字段、不改形状**。
关键变化只有一处语义放开：`PlaceZoneRect { zone, start, end }` 形状自 v0.0.0.3 已在，
本版起 `zone` 的三个取值（Residential / Commercial / Industrial）**全部生效**——后端删除
`command.rs` 中对商业、工业的 `UnsupportedInVersion{feature: place_zone_commercial/place_zone_industrial}`
拒绝，收费、批量、L 型/矩形边界规则（¥50/格、松手只发 1 条、总价 > 国库走
`InsufficientFunds`、国库 ≤ 0 走 `Bankrupt`）三类一致，不新建指令。
`BulldozeRect` 形状不变，语义本版扩展到商业、工业区划格：连建筑带区划清成空地、
岗位随建筑消失、不退区划费（现有按地块表现场计数岗位的实现天然满足，验收 §2.3-6）。
`SAVE_SCHEMA_VERSION` 本版沿袭为 1（磁盘存档 0.0.6.0 才上线）；`ENGINE_RULES_VERSION` 升至 2（§2.4）。
`HudSnapshot.demand_r/c/i` 类型与位置不变（`i8`，-100..=100 语义不变），本版起三者输出真实需求（§2.1）。

## 2. 本版裁定

### 2.1 E1 关闭、需求与失业率口径（本版最易错，写死）

- **关 E1**：`packages/game-data/rules_profile.json` 里 E1 改为 `enabled: false`（后端做），
  E2、E3、E4 继续开启；`hud_snapshot()` 里 E1 分支（恒 50）随 E1 关闭整体移除，`demand_r`
  改用 §6.3 公式，与成长名额同源。验收条 4 的完整性由门禁保证：入库的 rules_profile 必须是
  E1 关、E2–E4 开，check.mjs 第 7 步「到期仍开启」判失败并点名、解析失败改判失败（运维改脚本，后端关 E1）。
- **公式**（sim-rules §6，本版无 AI 工厂/政策/地价，税率恒为初值 9，故税率项 `-3×(t−9) ≡ 0`，
  但后端仍按公式原式实现、税率从状态读，不把 9 写死进公式分支）：
  劳动力 `L = floor(6P/10)`；有效岗位 `J_eff = J_C + J_I_raw`（C/I 为已落成建筑的岗位合计，现场计数）；
  失业率万分比 `unemployment_bp = L==0 ? 0 : floor(10000×(L−employed)/L)`，`employed = min(L, J_eff)`；
  `D_R = clamp(40 + floor(100×(J_eff−L)/max(L,100)), −100, 100)`；
  `T_C = floor(P/4)`，`D_C = clamp(20 + floor(100×(T_C−J_C)/max(T_C,25)), −100, 100)`；
  `T_I = floor(7P/20)`，`D_I = clamp(20 + floor(100×(T_I−J_I_eff)/max(T_I,25)), −100, 100)`，本版 `J_I_eff = J_I_raw`。
  除法一律**整体 floor**（负数也向 −∞ 取整，Rust 用 `div_euclid`），禁止先除后乘或浮点中转；`clamp` 后截断。
  空城结果：`40/20/20`、失业率 0（验收条 1）。
- **导出时点定死**：`demand_r/c/i` 与 `unemployment_bp` **不存状态**，由 `hud_snapshot()` 按当前人口与
  现场计数的岗位**实时导出**（同一组纯函数供两处使用）；K1 算开工名额时用**日初快照**（当日开工、落成之前
  的人口与岗位，即与当日计税累加同一份日初状态）套同一公式。背景：验收条 2 的逐日数字
  （第 5–14 次日结每天开工 2 格、第 15–24 次每天落成 2 栋、第 24 次日结后人口 200、劳动力 120、
  失业率 10000bp、D_R=−60、D_C=D_I=100）只有日初口径成立；落成后口径会让首月人口多出一栋、自相矛盾。
  顶栏在日结落成后显示的即当日结后的新值，两种时点不要混用，后端用例须按验收条 2/3 逐日断言锁定。

### 2.2 成长三类化与 ready 清零口径（已模拟验证，写死）

空区划长成建筑的四条件仍为 sim-rules §5.2 原式：4 邻有路、本类需求 > 0、水电可达（E2/E3 视为满足）、
连续 5 天后按本类名额开工，施工 10 天落成 Lv1；任一条件中断当日 `ready_days` **清零**。
本版新增明确口径：**本类需求 ≤ 0 的日子，该类空区划 `ready_days` 清零且当日不计数、不开工**
（此前 E1 下需求恒 50 从未触发，住宅旧代码只在不邻路时清零，本版起三类统一）。
名额 `Q = floor((D+19)/20)`（D ≤ 0 时为 0），**每类各算各的、各用各的当日名额**；
候选排序键 (地价降序, rng_u32 升序, index 升序)，本版无地价退化为 (rng 升序, index 升序)。
RNG 抽取点同步扩展：K1 按行主序对**每个空区划格**（任一类、尚无建筑）抽 1 个 `u32`，
抽取顺序跨类按 index 升序统一排（不得按类分三趟抽），这是唯一抽取点、写死；
因此 RNG 序列相对 v0.0.0.4 变化，黄金轨迹随本版重生成（§8）。
落成当日人口/岗位全开（§5.4），但计税从次 Tick 起（Tick 顺序 沿用 v0.0.0.4：
指令 → 计税累加（日结前状态）→ 日结 K1 → 月结 K2 → tick 递增），验收数字为：
`com_lv1` 8 岗位、`ind_lv1` 12 岗位、居民 10 人/栋，**一律从 `buildings.json` 读**（`jobs`/`residents`），禁止写死第二份。
架构已用独立模拟按本节口径复算验收条 7 的 S1：需求 ≤0 清零是第 2 月净收支 206,964 分
（而非不清零的 211,068 分）的唯一差别来源，口径与 PM 参考值全月一致，S1 只记录不判达标、仍按此校验。

### 2.3 计税三类化（sim-rules §7.2，写死）

每 Tick 在计税累加步（日结前状态）追加两条，与住宅税同构：
`acc_C += 运转商业岗位 × 3000 × tax_c × m_tax`、`acc_I += 运转工业原始岗位 × 3000 × tax_i × m_tax`
（`m_tax` 本版恒 100；岗位数取已落成建筑的 `jobs` 合计现场计数；工业按**原始岗位**计，与是否就业无关）。
月结：`tax_X = acc_X.div_euclid(3_000_000)`（X = R/C/I，各自余数 `rem_euclid` 留存跨月），
`upkeep = acc_up.div_euclid(30_000)`；`net = tax_R + tax_C + tax_I − upkeep`，国库 `+= net` **不夹 0**；
写月度记录并设 `last_month_net_cents = net`（v0.0.0.4 的住宅口径至此扩展，后端须同步改 `run_month_step`）。
验收条 3 的数字由上唯一确定（第 1 月：商业 ¥10.80、工业 ¥16.20、住宅 ¥0、维护 ¥20、净 +¥7.00、国库 ¥48,907；
第 2 月：¥21.60/¥32.40/维护 ¥20、净 +¥34.00；落成后 D_R=60、D_C=−12、D_I=−28），后端用例照此断言。
金额显示沿用已裁决口径：`formatYuan` 绝对值向下取整（¥10.80 显示 ¥10、¥21.60 显示 ¥21、¥16.20 显示 ¥16），
不为显示改已上线代码（验收条 3 真包冒烟即按此写）。

### 2.4 ENGINE_RULES_VERSION 由 1 升 2（PM 待裁决采纳，D-T-48）

本版关 E1 并引入需求/岗位/三类计税，模拟规则实质变化，`ENGINE_RULES_VERSION` 1 → **2**，
此后**每次修改模拟规则即加 1**（写进常量注释，架构分支已落）。本版无磁盘存档、S6 黄金轨迹本版重新生成，
无拒读旧档与旧哈希对齐问题；`generated.ts` 中常量同步为 2 属预期漂移。

## 3. 协议新增：MonthRecord 两税字段与 HudSnapshot.unemployment_bp（D-T-48）

`MonthRecord` 在 `residential_tax_cents` 之后、`road_upkeep_cents` 之前插入两字段
（`crates/sim-protocol/src/types.rs`，派生 Serialize/Deserialize/TS，标 `#[ts(type = "number")]`，
单位均为分）：

```rust
pub struct MonthRecord {
    pub year: u32,
    pub month: u8, // 1..=12
    pub residential_tax_cents: i64,     // 住宅税
    pub commercial_tax_cents: i64,      // 商业税（v0.0.1.0 新增）
    pub industrial_tax_cents: i64,      // 工业税（v0.0.1.0 新增）
    pub road_upkeep_cents: i64,         // 道路维护
    pub net_cents: i64,                 // 住宅 + 商业 + 工业 − 道路维护（可为负）
}
```

`net_cents` 语义随之扩展（v0.0.0.4 的「住宅税 − 道路维护」为旧口径，本版起以三税为准；
`last_month_net_cents` 恒等于最近一条记录的 net，不变）。
`HudSnapshot` 在 `population` 之后新增 `unemployment_bp: u32`（万分比 0..=10000，
定名与 sim-cli CSV 列名一致；由当前状态实时导出，见 §2.1），其余字段不变。
安全整数校验同步：`HudSnapshot::validate_safe_integers` 逐条校验新增两税字段；
`bridge.ts` 的 `validateFullSnapshotSafeIntegers` / `validateStateFrameSafeIntegers` 同步逐条校验
（沿用月度记录的 `?? []` 防御式写法）。
架构分支已落脚手架：types.rs 两处新字段与校验、`SimState.acc_tax_c/acc_tax_i` 初始化为 0、
`hud_snapshot()` 里 `unemployment_bp` 暂填 0、`run_month_step` 构造记录时两税暂填 0、
bridge.ts 校验、mock 薄桩默认 `unemployment_bp: 0`（需求三项默认仍 0，只注入不计算），
并重新生成 `generated.ts`（本版预期漂移含新字段与 `ENGINE_RULES_VERSION = 2`，合入前核对无其它漂移）。
后端实现时把脚手架两处 0 换成真实导出/结算，不需要再改协议形状。

## 4. 内核状态新增字段（后端实现逻辑，架构定名与公式）

`SimState` 新增两字段（架构分支已加字段并初始化 0，计税逻辑留后端）：

- `acc_tax_c: i64`：商业税累加器分子。每 Tick `acc_C += 运转商业岗位 × 3000 × tax_c × m_tax`；
- `acc_tax_i: i64`：工业税累加器分子。每 Tick `acc_I += 运转工业原始岗位 × 3000 × tax_i × m_tax`。

三类计时器口径：后端可把住宅专用 `res_timers` 泛化为三类共用结构（如按 index 一张表加类别），
也可三类各一张 map——内部形状不进协议，但须满足：全部**入档、入哈希**（§5）、拆除时对应格计时清零、
连续 5 天/施工 10 天的外部行为与 §2.2 一字不差。岗位与人口计数以地块表现场计数为准
（落成建筑的 `jobs`/`residents` 从 game-data 读）；如用缓存计数，须与地块表严格一致并随拆除即时更新。
中间量用 i128 计算后 checked 转 i64，溢出按不可达缺陷处理（同 v0.0.0.4 口径）。

## 5. 状态哈希新增编码（后端实现，顺序定死）

哈希整体的第一段仍是 `ENGINE_RULES_VERSION`（现为 2），本版起所有哈希与 v0.0.0.4 不可比、黄金轨迹重生成。
财政段顺序定死为：`acc_tax_r`、`acc_tax_c`、`acc_tax_i`、`acc_upkeep`（各 i64 LE）→
`monthly_records` 长度（u32 LE）+ 逐条（`year` u32 LE、`month` u8、`residential/commercial/industrial/upkeep/net`
五金额各 i64 LE，顺序与 `MonthRecord` 字段序一致）。
计时器段补入（现行代码 `res_timers` 未入哈希，本版一并补齐，属 D-T-13「覆盖所有影响未来模拟的状态」）：
在地块段全部写完之后追加——计时器条数（u32 LE）+ 按地块 index 升序逐条
（index u16 LE、类别 u8 = `ZoneKind as u8`、`ready_days` u16 LE、`construct_days` u16 LE）；
无计时条目的格不写。需求与失业率不存状态、由地块与人口确定性导出，**不单独入哈希**。
回放与内存往返须覆盖三累加器余数、月度表、三类计时器，哈希不变（tech §6.3）。

## 6. sim-cli 接口（后端实现；验收条 4、5、7）

`run` 子命令形状、退出码、stdout 纯 CSV / stderr `state_hash=` 的口径沿用 v0.0.0.4 不变。
本版变化三处：

- **CSV 三列新有值**：列序不变（sim-rules §14），`unemployment_bp`、`demand_c`、`demand_i`
  本版起输出内核 HUD 有效值（月末当前状态实时导出，与 §2.1 同源），`demand_r` 语义随 E1 关闭改为公式值；
  其余未实现列（`happiness_avg`、`power_*`、`water_*`、`milestone`）仍输出空值。金额列单位为分不变。
- **`opening_standard.json` 补全**（后端更新脚本，验收条 7）：保留 v0.0.0.4 三条
  （路 (10,10)–(49,10)、两侧 y=9/y=11 各 40 格住宅），tick 0 再加三条：
  路 (10,20)–(29,20) `horizontal_first`、商业区划 (10,19)–(29,19)、工业区划 (10,21)–(29,21)。
  合计 60 格路、120 格区划，花 ¥12,000，开局国库 ¥38,000。S1 逐行参考（只记录不判达标）：
  第 1 行人口 400、失业率 500bp、需求 35/24/25、净 +23268、国库 3823268；
  第 2 行人口 800、失业率 1666bp、需求 23/40/34、净 +206964；
  第 3–12 行人口 800、每月净 +240000（住宅 ¥1,440 + 商业 ¥432 + 工业 ¥648 − 维护 ¥120）、
  第 12 行国库 6430232；S6 第 120 行国库 32350232。架构按 §2 口径逐月复算一致（含第 2 月的清零差别），
  测试首跑以此核对、偏差先查口径再改参考值并写迭代记录。
- **新增 `bench` 子命令**（单 Tick 测时，命令形式架构定死）：

  ```
  sim-cli bench --seed <n> --script <名> --ticks <n>
  ```

  初始化与脚本应用同 `run`（脚本条目 tick 必须为 0 的开局布局，在计时开始前全部应用）；
  随后从当前状态连续 step `<n>` 个 Tick，**逐 Tick** 用单调时钟单独计时（每 Tick 起止差分别记录，
  不含脚本应用、初始化与任何 IO）。输出：stdout 纯文本两行 `avg_tick_us=<整数>`、`max_tick_us=<整数>`
  （微秒，avg = 总和 ÷ ticks 向下取整）；stderr 一行 `state_hash=<64 位小写 hex>`（终态哈希，同 run 口径）。
  退出码、参数错误处理同 `run`。门禁（release、本机）：以 `opening_standard` 跑 1 游戏年
  （`--ticks 3600`）测，**平均 ≤ 2000 us、最坏 ≤ 8000 us**，full 档由 check.mjs 调用本命令解析两行判定；
  10 年跑批（`run --months 120`，seed 1，opening_standard）墙钟由 check.mjs 量测进程全程，
  **≤ 10 秒**判过（本版冻结值，tech §4.4 合入时补写，D-T-22/D-T-48）。
  S6 黄金轨迹本版重生成：`tests/golden/s6.json` 由测试在合入时按既有三次运行取法组装
  （`engineRulesVersion` 此时为 2），架构分支不重生成（预期与现行 s6.json 不一致，属本版正常变化）。

## 7. 前端 testid（新增名单，架构定；验收条 6）

既有 testid（`tool-zone-residential`、`hud-treasury/population/net-income/date/version`、
`finance-entry/drawer/close/table/row/empty` 等）不变，新增八个：

- `tool-zone-commercial`、`tool-zone-industrial`：建造浮岛上与住宅区划并列的两个工具按钮
  （涂刷同住宅：¥50/格、松手只发 1 条 `PlaceZoneRect`、4×4 扣 ¥800；三类区划底色不同，落成用
  `com_lv1`/`ind_lv1` 外观；轻确认拆除计数包含商业/工业区划格）。
- `hud-demand-r`、`hud-demand-c`、`hud-demand-i`：顶栏 RCI 三柱需求（照帧 `demand_r/c/i` 显示，-100..100）。
- `hud-unemployment`：顶栏失业率。数值换算定死：文本为 bp 向下取整到 1 位小数的百分数
  （500bp → `5.0%`，1666bp → `16.6%`，10000bp → `100.0%`，0 → `0.0%`），前端纯函数实现、不改已上线显示代码。
- `finance-col-commercial-tax`、`finance-col-industrial-tax`：财政抽屉月度表新增两列表头
  （六列：月份、住宅税、商业税、工业税、道路维护、净收支；数据单元格照 `MonthRecord` 原样显示不重算，
  金额格式沿用 `formatYuan`/`formatSignedCurrencyYuan` 的裁决口径；展示倒序不变）。
浏览器薄桩只注入不计算：默认 HUD 的 `unemployment_bp` 为 0，注入帧三柱与失业率原样透传。
商业/工业工具选中态、画布渲染、三类底色属前端实现细节，验收以 testid 与帧显示为准。

## 8. 版本、分支纪律与遗留

架构分支已 `bump c` 进位（VERSION + Cargo.toml + package.json + apps/desktop/package.json +
tauri.conf.json，以及构建同步的 Cargo.lock，如有）。后端实现 §2/§4/§5/§6 并关 E1、更新
`opening_standard.json`；前端实现 §7 工具/三柱/失业率/财政新列；运维把 check.mjs 第 7 步的
rules_profile 解析失败改判失败、给「到期仍开启」判断补 node 单测（用临时副本验证 E1 仍开时失败点名，
不提交临时副本），full 档接入 bench 与 10 秒量测；测试按验收单四层写用例、更新助手对象新字段、
合入时重生成 S6。各角色从 `dev/0.0.1.0-arch` 的架构提交切分支
（后端 `dev/0.0.1.0-backend`、前端 `dev/0.0.1.0-frontend`、测试与运维同理由各自工作树/分支注明基点），
在各角色收尾报告中写明。
合入 v0.0.1.0 时由架构代提交 PM 的 5 个文件（`docs/iterations/v0.0.1.0.md` 新增，以及
`roadmap.md`、`final-plan.md`、`product-plan.md` §9、`decisions.md` 的 D-V-24 来源列与 D-V-25 等处——
架构分支只加了 D-T-48 一行，不带 PM 改动；且注意 PM 工作树里旧的 `iterations/v0.0.0.4.md` 基点较旧，
代提交时**不要**用它覆盖 main 已打包收尾的版本），合入前确认 `main` 上已有 tag `v0.0.0.4`；
同一步由架构把 10 秒门禁值补写 `docs/tech-architecture.md` §4.4。
遗留：架构分支上黄金轨迹相关测试（旧 s6.json、`engineRulesVersion=1` 断言）预期失败，属本版规则升版的
正常后果，合入时随脚本与 s6.json 更新一并收敛；除此之外架构分支的 workspace 测试须全绿才提交。
