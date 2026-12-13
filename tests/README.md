# 格城测试用例说明（测试工程师）

本目录是各版本的自动化测试，按 `tech-architecture.md` §10 分层，接进 `pnpm check` 第 5 / 9 / 10 步。

## v0.0.0.4（当前版本：月结计税、月度收支表、S1/S6 跑批）

| 路径 | 层 | 覆盖 |
| :--- | :--- | :--- |
| `crates/sim-core/tests/v0004_acceptance.rs` | Rust 集成 | 验收 1 全链：50 格路 + 10 格住宅，第 1 个月税 ¥82.80 / 维护 ¥100 / 净 −¥17.20、第 2 个月 +¥80、国库 44,482.80 → 44,562.80；tick 150 补 1 格路当月维护 ¥1.00；1 格路只活 1 Tick 时月费 0 分、余数 20,000 跨月并进状态哈希；13 个月后表 12 行、最早第 1 年 2 月；国库可为负（499 格路 → −¥898、`Bankrupt`、拆 10 格返 ¥300 → −¥598）；跨 2 个月回放逐月哈希一致；内存往返保留累加器余数与月度表 |
| `apps/desktop/src-tauri/tests/v0004_shell.rs` | 壳层 cargo | 验收 2：假时钟 1x 跑到 tick 440 暂停 5 分钟（0 Tick、国库/上月净收支/日期不动），继续跑完第 2 个月；第 2 个月税 ¥180、净 +¥80，月末状态哈希与不暂停对照组相同 |
| `tests/unit/v0004-fmt.test.ts` | 前端单测 | `formatYuan` 本版显示口径：正数、0、百万级千分位；负数按绝对值向下取整（−1,720 →「-¥17」、−1,799 →「-¥17」、−89,800 →「-¥898」）。测试先行的纯函数契约（`@gecheng/renderer` 具名导出）：`formatMonthLabel(year, month)` →「第 Y 年 M 月」；`selectRecentMonthlyRecords(records)` 把内核升序记录排成倒序并截到最新 12 行 |
| `tests/e2e/specs/v0004-finance.spec.ts` | 薄桩浏览器 | 验收 6：财政入口默认不出抽屉、开关不发 IPC/不动倍速与日期、340 px 与画布 ≥ 70%；空表提示「还没有月结记录」；注入 ¥123/¥45/+¥999 照原样显示（不自己相减）；14 条注入只显示最新 12 行且倒序；新帧替换表格；顶栏上月净收支 ¥0 / -¥17 / +¥80 照帧显示 |
| `tests/smoke/v0.0.0.4.md` | 真包冒烟清单 | 运维执行，测试核对 |

### 待补跑（sim-cli 落地、合入 main 后按验收单第 3、4、5 条执行）

以下五项本分支只写好了命令与预期，结果由架构师在 main 上合入后补跑并引用，命令与结果写进迭代记录 §6：

1. **S1 首跑**（只记录，不判达标）：`cargo build --release` 后
   `target/release/sim-cli run --seed 1 --script opening_standard --months 12`。
   预期退出码 0；stdout 表头 1 行 + 12 行数据；第 1 行人口 480、净 13600 分，
   第 2 行人口 800、净 124780 分，第 3–12 行人口 800、净各 136000 分，
   第 12 行国库 5698380 分；`demand_r` 恒 50，其余 9 列为空值。
2. **S6 两次运行**：同一条命令改用 `--months 120`（release 构建）跑两次，退出码都 0，
   CSV 与 stderr 最终 `state_hash=` 完全相同；第 120 行人口 800、国库 20386380 分；
   记录墙钟用时（不判达标）。
3. **`tests/golden/s6.json`**：三次运行 `--months 12`、`60`、`120`，从 stderr 取三行
   `state_hash=`、`engine_rules_version=`、`game_data_hash=`，按接口文档 §6 的字段名组装
   （`seed`、`script`、`hash_by_month`、`engineRulesVersion`、`gameDataHash`、
   `scriptSha256` = `opening_standard.json` 字节 SHA-256）；第二次 S6 运行与它一致。
4. **E2E 实际执行**：前端抽屉落地后 `pnpm exec playwright test tests/e2e/specs/v0004-finance.spec.ts`
   （1440×760 视口），9 条全绿；本分支因沙箱不能绑端口只做了 `--list` 收集。
5. **main 基础档**：`pnpm check` 全绿，测试结果引用架构师在 main 上的门禁输出。

月结数值一律由内核用例覆盖，浏览器薄桩只注入不计算（D-T-16）。前端纯函数在 `packages/renderer`
内实现并经 `@gecheng/renderer` 具名导出；四层用例都已就位。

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
