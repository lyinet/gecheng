# v0.0.0.1 测试用例说明（测试工程师）

本目录是 0.0.0.1 的自动化测试，按 `tech-architecture.md` §10 分层，接进 `pnpm check` 第 5 / 9 / 10 步。

## 目录与分层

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

## 与验收单的对应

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

## 已知问题（0.0.0.1 实现阶段，待裁决/修复）

1. **回放流未记录被拒绝的指令**：`sim-core` 的 `apply_command` 对已占用 / 越界等被跳过的指令只递增 `command_seq`，不写入 `replay_log`；`replay_from_seed` 只重放记录下来的指令，导致含被拒绝点击的真实操作序列回放后 `command_seq` 与状态哈希原值不一致。与 `tech-architecture.md` §6.2「回放流按 Tick 记录全部 SimCommand」冲突。用例 `replay_stream_records_rejected_commands_too` 固定该要求，待后端修复后转绿。
2. **状态哈希覆盖了 `state_seq` / `city_epoch`（以及渲染用的 `overlay_rev`）**：`compute_state_hash()` 当前把它们计入，与 D-T-13 / §6.3 的排除清单（渲染序号、`city_epoch`）不一致；0.0.6.0 存档 payload 又不含 `state_seq` / `city_epoch`，届时会出现「保存前与读档后哈希不等」。建议后端在实现存档前收敛到文档口径。
3. MockSimBridge 当前包含单格铺路的扣款与掩码计算，比 §10.2「薄桩、不含规则计算」更厚。E2E 已按接口文档 §3.6 使用注入接口，不依赖 Mock 的规则结果；是否收敛由架构师裁决。
