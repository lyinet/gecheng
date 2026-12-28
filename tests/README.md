# 格城测试用例说明（测试工程师）

本目录是各版本的自动化测试，按 `tech-architecture.md` §10 分层，接进 `pnpm check` 第 5 / 9 / 10 步。

## v0.0.4.0 财政面板与破产自救（开发中）

[路线图](../docs/roadmap.md) 的第 5 项仍缺“重开城市”。当前可领取或继续，继续后可从抽屉再打开。九个 HUD 字段、维护费合计、全量快照别名和同值不出帧的约定见 [财政 IPC 补充](../docs/ipc-v0.0.4.0.md)。

### S3、S4 跑批

从仓库根运行，脚本在 `tools/sim-cli/scripts/<名>.json`。CSV 的国库与净额单位为分。以下数据使用种子 1，按 [规则 §14](../docs/sim-rules.md) 从首跑版本起判定。

```sh
cargo run -q -p sim-cli -- run --seed 1 --script opening_poor --months 12
cargo run -q -p sim-cli -- run --seed 1 --script bankrupt_recover --months 4
cargo test -p sim-cli --test cli -- s3_ s4_ --nocapture
```

| 场景 | 开局与操作 | 判定及实测（元） |
| --- | --- | --- |
| S3 `opening_poor` | 两条各 55 格的路分隔住宅与工商区，各有一座电站，只有住宅侧有水塔 | 逐 Tick 检查 12 个月均无援助资格，另记是否破产。200 人，首月净 −994，之后每月 −760，第 12 月余额 10,246，未破产。通过 |
| S4 `bankrupt_recover` | 两条路、四座电站、两座水塔、40 格区划。第 1 月结算后（Tick 300）三税从 9% 调至 12%，水电拨款从 100% 降至 25% | 第 1 月有 240 人，国库 −717.60。只允许调税和降拨款，随后 3 个月内须有盈利月。第 2–4 月净额各 +482，第 3 月国库转正。通过 |

`tools/sim-cli/tests/cli.rs` 断言开局指令全部接受、S3 期末有人口且仍有缺水建筑、每个场景两次 CLI 的 CSV 和状态哈希相同，并与直接驱动内核的月报净额和哈希核对。S4 还验证 1 个月的短跑停在自救前。完整门禁的 Rust 测试已包含两项，设置 `SIMCITY_SIMCLI_CMD="cargo test -p sim-cli --test cli"` 可在 F1 再跑 CLI 测试。S6 黄金轨迹另由 `v0020_power_grid.rs` 校验。

### 交互与协议

- `crates/sim-core/tests/v0040_finance_core.rs` 覆盖按 Tick 计税、拨款与产能、预警、破产、援助、存读档和回放。`tests/unit/v0040-finance-ui.test.ts` 覆盖滑块和援助的回执时序。
- `pnpm exec playwright test v0040-finance` 覆盖跨年月报、五项滑块、拒绝回退、破产时的建造与拆除、援助领取及 Esc。Mock 不计算财政结果，`emitFrame` 和 `presetRefundOnNextDispatch` 接受 `finance` 下的蛇形字段覆盖，默认三税各 9、水电各 100、四个状态均为假。
- 按 [浏览器验收](../docs/browser-acceptance.md) 启动 `sim_http`，设置 `SIMCITY_BROWSER_HTTP=1` 可同时验证真内核下的调税、快照与重复提交。独立检查测试类型用 `pnpm exec tsc -p tests/tsconfig.json`。

## v0.0.1.0（当前版本：商业/工业区划、岗位与失业率、RCI 需求、三类计税）

| 路径 | 层 | 覆盖 |
| :--- | :--- | :--- |
| `crates/sim-core/tests/v0010_acceptance.rs` | Rust 集成 | 验收 1/2/3/6/7 内核部分：空城需求 40/20/20、失业率 0；20 格住宅第 5–14 日每天开工 2 格、第 15–24 日每天落成 2 栋、第 24 日人口 200 / 失业率 10000bp / D_R=−60；30 格变体只落成 26 栋、剩 4 格清零；三类名额各算各的（2/1/1）；商业/工业落成后岗位 8/12 与需求 60/−12/−28；第 1 月商业税 ¥10.80、工业税 ¥16.20、净 +¥7.00，第 2 月 ¥21.60/¥32.40、净 +¥34.00；商业税余数跨月留存并入哈希/存档；三区划工具 4×4 扣 ¥800 与资金边界；拆商业/工业后需求回落、当月两税 0；三类计时器与三累加器回放/往返 |
| `crates/sim-core/tests/v0003_acceptance.rs` | Rust 集成（按 E1 关闭重写） | 每日名额 3 → 2：第 5/6/7 日各开 2 格、第 15/16/17 日人口 20/40/60；原「商业/工业不支持」用例移除，移交 v0010 |
| `crates/sim-core/tests/v0004_acceptance.rs` | Rust 集成（按 E1 关闭重算） | 第 1 月住宅税 ¥82.80 → ¥78.00、净 −¥17.20 → −¥22.00、国库 ¥44,478.00；第 2 月净 +¥80、国库 ¥44,558.00；月度记录扩为六字段 |
| `apps/desktop/src-tauri/tests/v0004_shell.rs` | 壳层 cargo | 月中暂停验收不变；月度记录断言补商业/工业税两列（本城均为 0） |
| `tools/sim-cli/tests/cli.rs` | Rust 命令层 | S1 新参考值（第 1 行 400/500bp/35/24/25/23268/3823268；第 2 行 800/1666bp/23/40/34/206964；第 12 行国库 6430232）；10 年跑批两次一致（第 120 行国库 32350232）；`bench` 两行输出、终态哈希、参数错误 |
| `tests/unit/v0010-frontend.test.ts` | 前端单测（测试先行契约） | `formatUnemploymentBp`（0→0.0%、500→5.0%、1666→16.6%、3589→35.8%、10000→100.0%，向下取整）；`demandBarRatio`（−100..100 → 0..1、0 在中点 0.5）；`FINANCE_COLUMN_LABELS` 六列顺序；三种区划底色互异、`com_lv1`/`ind_lv1` 按 def_id 选外观、施工中统一脚手架 |
| `tests/unit/v0004-finance.test.ts`、`v0004-fmt.test.ts`、`bridge-safety.test.ts` | 前端单测 | 月度记录六字段、排序保留商业/工业税原值；HudSnapshot 的新 `unemployment_bp`；桥接校验覆盖两税字段越界 |
| `tests/e2e/specs/v0010-hud.spec.ts` | 薄桩浏览器 | 顶栏三柱照帧透传（40/20/20、−60/100/100）；失业率 0.0%/5.0%/16.6%/100.0% |
| `tests/e2e/specs/v0003-zone.spec.ts` | 薄桩浏览器 | 商业/工业工具选中态互斥、拖框只发 1 条 PlaceZoneRect（两角与预览价）、`com_lv1`/`ind_lv1` 1 与 100 栋 DrawCall 不变、实例数增加 |
| `tests/e2e/specs/v0003-bulldoze-zone.spec.ts` | 薄桩浏览器 | 轻确认拆除计数包含商业/工业区划格 |
| `tests/e2e/specs/v0004-finance.spec.ts` | 薄桩浏览器 | 财政表六列表头与固定列序、六列照记录原样显示（¥123/¥67/¥89/¥45/+¥999 不重算）、倒序 12 行、新帧替换；顶栏上月净收支照帧 |
| `tests/e2e/support.ts` | 浏览器助手 | `MonthRecordLike` 六字段；`zoneTile` 可选 residential/commercial/industrial；`emitFrame` 支持注入 `unemploymentBp` 与 `demandR/C/I` |
| `tests/smoke/v0.0.1.0.md` | 真包冒烟清单 | 运维执行，测试核对 |

### 待补跑（后端/前端实现落地、合入 main 后按验收单第 5、7 条执行）

以下各项本分支只写好了命令与预期，结果由架构师在 main 合入后补跑并引用，写进迭代记录 §6：

1. **S1 首跑**（只记录，不判达标）：`cargo build --release` 后
   `target/release/sim-cli run --seed 1 --script opening_standard --months 12`。
   预期退出码 0；表头 1 行 + 12 行数据；第 1 行人口 400、失业率 500、需求 35/24/25、
   净 23268、国库 3823268；第 2 行人口 800、失业率 1666、需求 23/40/34、净 206964；
   第 3–12 行每月净 240000；第 12 行国库 6430232；其余 6 列（happiness_avg、power_*、
   water_*、milestone）为空。
2. **S6 两次运行**：同一条命令改用 `--months 120`（release）跑两次，退出码都 0，
   CSV 与 stderr `state_hash=` 相同；第 120 行人口 800、国库 32350232；记录墙钟（不判达标）。
3. **`tests/golden/s6.json` 重生成**（合入时由测试执行）：三次 `--months 12/60/120`，
   取 stderr 的 `state_hash=`、`engine_rules_version=`（本版为 2）、`game_data_hash=`，
   按接口文档 §6 字段名组装；`scriptSha256` 对补全后的 `opening_standard.json` 字节计算。
   现行 s6.json 仍是 v0.0.0.4 的旧值，合入前不得当作本版黄金轨迹。
4. **门禁 full 档接线**：`bench --seed 1 --script opening_standard --ticks 3600` 平均 ≤ 2000 us、
   最坏 ≤ 8000 us；`run --months 120` 进程墙钟 ≤ 10 秒；由运维接入 check.mjs 后在 main 实跑。
5. **E2E 实际执行**：前端落地后 `pnpm exec playwright test`（1440×760），四层用例全绿；
   本分支沙箱禁绑 127.0.0.1:1420，只做了 `--list` 收集（本分支 55 条 / 9 个文件；
   合入 main 后叠加 `browser-http.spec.ts` 的 3 条真内核模板，未设环境变量时自动跳过）。
6. **main full 档**：`pnpm check` 全绿，结果引用架构师在 main 上的门禁输出。

### 后端自持旧用例（不在本目录，由后端按 §6.3 重写）

- `crates/sim-core/tests/v0003_growth.rs`：名额 3 的两条（`daily_quota_limits_three_starts`、
  `quota_growth_population_30_then_60`）与「商业/工业仍不支持」需按新口径改写/移除。
- `crates/sim-core/tests/v0004_monthly.rs`：第 1 月 13,800 居民·Tick / ¥82.80 / −¥17.20 的
  期望改为 13,000 / ¥78.00 / −¥22.00（第 2 月不变）。

月结数值一律由内核用例覆盖，浏览器薄桩只注入不计算（D-T-16）。前端纯函数在 `packages/renderer`
内实现并经 `@gecheng/renderer` 具名导出；`formatUnemploymentBp`、`demandBarRatio`、
`FINANCE_COLUMN_LABELS` 为测试先行契约，前端实现后本文件与用例同步收敛。

## v0.0.0.4（历史：月结计税、月度收支表、S1/S6 跑批）

| 路径 | 层 | 覆盖 |
| :--- | :--- | :--- |
| `crates/sim-core/tests/v0004_acceptance.rs` | Rust 集成 | 验收 1 全链（v0.0.1.0 关 E1 后期望值已重算，见本页 v0.0.1.0 表）；tick 150 补 1 格路当月维护 ¥1.00；1 格路只活 1 Tick 时月费 0 分、余数 20,000 跨月并进状态哈希；13 个月后表 12 行；国库可为负；跨 2 个月回放、内存往返 |
| `apps/desktop/src-tauri/tests/v0004_shell.rs` | 壳层 cargo | 验收 2：假时钟 1x 跑到 tick 440 暂停 5 分钟（0 Tick、国库/上月净收支/日期不动），继续跑完第 2 个月；第 2 个月税 ¥180、净 +¥80，月末状态哈希与不暂停对照组相同（v0.0.1.0 起记录含两税列） |
| `tests/unit/v0004-fmt.test.ts` | 前端单测 | `formatYuan` 显示口径（负数绝对值向下取整）；`formatMonthLabel`；`selectRecentMonthlyRecords` 倒序与 12 行上限 |
| `tests/e2e/specs/v0004-finance.spec.ts` | 薄桩浏览器 | 财政抽屉开关/340 px/画布 ≥ 70%、空表提示、照记录原样显示、倒序 12 行；v0.0.1.0 起扩为六列 |
| `tests/smoke/v0.0.0.4.md` | 真包冒烟清单 | 运维执行，测试核对 |

该版待补跑项已随 v0.0.0.4 发版完成（见提交 `ac5490e` 与迭代记录 §6）；S1/S6 参考值已被
v0.0.1.0 的新口径取代，不再沿用。

## v0.0.0.3（历史：住宅区划、倍速与暂停）

| 路径 | 层 | 覆盖 |
| :--- | :--- | :--- |
| `crates/sim-core/tests/v0003_acceptance.rs` | Rust 集成 | 15 日成长与第 5/14/15 日边界、开工名额 3、E4 不升级、断邻清零、无路/斜角不开工、日历 tick 400/3600、区划批量扣款与冲突、商业/工业不支持、4,096 上限、拆区划人口/计数器/不退费、成长回放与内存往返 |
| `apps/desktop/src-tauri/tests/v0003_shell.rs` | 壳层 cargo | 假时钟注入 `SimService::new_with_clock`；暂停/1x/2x/4x 走 10 秒为 0/100/200/400 Tick；余量结转、切速不补算、恢复不补算暂停时间 |
| `tests/unit/v0003-build-math.test.ts` | 前端单测 | `previewZoneCost`（¥50/格、冲突/非平地/越界跳过）、`resolveTileVisualKind`（空地/道路/区划/施工/建筑与标记优先级）、`formatGameDate`、`formatPopulation`、`resolveSpaceToggleSpeed`、区划计入 `needsBulldozeConfirm`；经 `@gecheng/renderer` 具名导出引入 |
| `tests/e2e/specs/v0003-zone.spec.ts` | 薄桩浏览器 | 住宅区划 1 条 PlaceZoneRect、预览价与冲突格、资金不足提示、人口照帧显示、1/100 栋住宅 DrawCall 与实例数 |
| `tests/e2e/specs/v0003-speed.spec.ts` | 薄桩浏览器 | 默认暂停、点 4x 只切一次、注入帧改高亮、Space 记忆、日期照帧、暂停时照常发建造指令 |
| `tests/e2e/specs/v0003-bulldoze-zone.spec.ts` | 薄桩浏览器 | 5 格空区划先确认/取消/确认、4 格直接拆 |
| `tests/smoke/v0.0.0.3.md` | 真包冒烟清单 | 运维执行，测试核对 |

前端纯函数统一在 `packages/renderer/src/build-math.ts`，经 `@gecheng/renderer` 具名导出；四层都已就位。

## v0.0.0.2（历史：拖拽铺路与推土机）

| 路径 | 层 | 覆盖 |
| :--- | :--- | :--- |
| `crates/sim-core/tests/v0002_acceptance.rs` | Rust 集成 | L 型拖拽扣款与掩码 2/10/12/5/1、方向无关、冲突格跳过与十字 15、4,096 格上限、资金不足/破产、拆 10 格返 ¥300、拆 4 格返 ¥120、掩码更新、国库 ¥0 可拆、回放确定性 |
| `tests/unit/v0002-contracts.test.ts` | 前端单测 | `getFpsStats` 的 p95FrameMs/drawCalls/instanceCount；负费用（返还）安全整数复核；薄桩对拖拽与 BulldozeRect 的透传 |
| `tests/unit/v0002-build-math.test.ts` | 前端单测 | `expandRoadPath`（单格/直线/L 两种 bend/反向）、`previewRoadCost`（边界、冲突、非平原、越界、余额与差额）、`needsBulldozeConfirm`（≥5 格、2×2 核心设施、普通建筑）、`formatShortfall`、`selectRoadSliceIndex` 0–15；经 `@gecheng/renderer` 具名导出引入 |
| `tests/e2e/specs/v0002-drag.spec.ts` | 薄桩浏览器 | 一次拖拽只发 1 条 PlaceRoadPath、起终点与预览价、冲突格不计价、Tab 翻转/默认重置、拖拽中零 IPC、Esc/右键取消、资金不足预览、DrawCall 不随格数增长 |
| `tests/e2e/specs/v0002-bulldoze.spec.ts` | 薄桩浏览器 | ≥5 格轻确认/取消/确认、<5 格直接拆、2×2 设施 1 格也确认 |
| `tests/e2e/specs/v0002-toasts.spec.ts` | 薄桩浏览器 | 「资金不足（还差 ¥X）」「国库已用完，无法建造」文案与 role=status |
| `tests/smoke/v0.0.0.2.md` | 真包冒烟清单 | 运维按清单执行，测试核对结果 |

浏览器层只验「前端发了什么指令、是否照 CommandResult/状态帧原样显示」，所有数值规则在 `v0002_acceptance.rs`（D-T-16）。
前端纯函数统一在 `packages/renderer/src/build-math.ts`，经 `@gecheng/renderer` 具名导出，不依赖 DOM/Three.js；vitest 直接引包名。

## v0.0.0.1（历史）

### 目录与分层

| 路径 | 层 | 覆盖 | 门禁步骤 |
| :--- | :--- | :--- | :--- |
| `crates/sim-core/tests/v0001_acceptance.rs` | Rust 集成（cargo test） | 单格铺路扣款、资金边界、拒绝路径、道路掩码、同种子逐指令哈希一致、回放流完整性、版本号不入状态哈希 | 第 5 步 |
| `tests/unit/bridge-safety.test.ts` | 前端单测（vitest） | Bridge 安全整数边界（D-T-02） | 第 9 步 |
| `tests/unit/mock-bridge.test.ts` | 前端单测（vitest） | MockSimBridge 注入契约（接口文档 §3.6） | 第 9 步 |
| `tests/unit/picking.test.ts` | 前端单测（vitest） | y = 0 平面拾取换算（生产代码 `CityViewport.screenToTile`） | 第 9 步 |
| `tests/e2e/specs/v0001.spec.ts` | 浏览器 E2E（Playwright） | 首屏 HUD、铺路与同格跳过、前端不自行扣款、悬停零 IPC、平移/缩放/H 回正、Esc、全量兜底、1440×760 布局 | 第 10 步 |
| `playwright.config.ts` / `vitest.config.ts` | 配置 | webServer 自起 Vite（1420）；vitest 别名直连 workspace 源码 | — |

真包冒烟（TC-001、TC-002c、TC-004b）归运维：按验收单第 1、2、4、8 条执行并附截图，本目录不重复。

## 命令

```bash
cargo test --workspace                 # Rust（含本文件与骨架自带用例）
pnpm test:unit                         # vitest run
pnpm test:e2e                          # Playwright（自动起 Vite :1420）
pnpm check                             # 基础档门禁（第 5/9/10 步自动带上）
```

`scripts/check.mjs` 第 10 步已由运维写成 `pnpm exec playwright test`，根目录的 `playwright.config.ts` 会被自动发现，无需改 check.mjs。

### 与验收单的对应

| 验收条目 | 用例 |
| :--- | :--- |
| 1. 启动与首屏 | E2E「标题、地图、国库、日期、版本号」；真包冒烟由运维执行 |
| 2. 点地铺路与实时扣款 | Rust `single_road_costs_exactly_100_yuan_and_updates_hud`、`occupied_and_out_of_bounds_are_rejected_without_deduction`；E2E「点一格扣 ¥100…」「顶栏原样显示内核状态帧…」；真包冒烟由运维执行 |
| 2 补充：造价来自 buildings.json | Rust 断言 `road_def.cost_cents == 10_000` |
| 3. 悬停高亮零 IPC | vitest `picking.test.ts`；E2E「鼠标移动期间 IPC 计数不增加」 |
| 4. 相机与窗口 | E2E 平移/缩放/H、右键拖拽、1440×760 布局；真机窗口尺寸由前端确认 |
| 5. 存档版本与内存往返 | 骨架单测 `schema_version_and_empty_migrations_in_v0_0_0_1`、`memory_serialization_roundtrip_and_deterministic_replay_match_hash`（已有，不重复）；本版补充 `display_version_is_not_part_of_sim_state_or_hash` |
| 6. 门禁 | `pnpm check` 基础档；同种子确定性见 `same_seed_same_commands_hash_identical_after_every_command`、`replaying_same_stream_twice_is_deterministic` |
| 7. tag 与记录 | 运维；测试核对 `pnpm check --release-note` 结果 |
| 8. 安装包与真包冒烟 | 运维；测试在迭代记录核对结果 |

### 联调后已收敛的口径（v0.0.0.1）

1. **回放流记录全部指令**：后端已按 tech-architecture §5.3、§6.2 在分配 `command_seq` 后不论接受还是拒绝都写回放流；`replay_stream_records_rejected_commands_too` 用例保留，作为该口径的回归保护。
2. **状态哈希只覆盖模拟状态**：`city_epoch` / `state_seq` / `overlay_rev` 已移出 `SimState`，与 D-T-13 / §6.3 的排除清单一致。
3. **MockSimBridge 是薄桩**：按 D-T-16、§10.2 只注入场景、原样透传预置 `CommandResult` 与 `StateFrame`；扣款、占用、余额不足、拖拽拒绝等规则由 `crates/sim-core/tests/v0001_acceptance.rs` 覆盖，vitest / E2E 只验证注入契约与前端原样显示。
