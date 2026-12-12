# 格城 v0.0.0.1 IPC 与工程接口规范

本文件是 `v0.0.0.1` 的接口定论说明，所有口径严格遵循已冻结的 `docs/tech-architecture.md` v4.0、`docs/sim-rules.md` 与 `docs/roadmap.md`，供后端、前端、测试与运维并行开发直接对齐。

## 1. 类型单一真相源与生成命令

- 跨 IPC 的 Rust 协议定义位于 `crates/sim-protocol/src/types.rs` 与 `crates/sim-protocol/src/save.rs`。
- TypeScript 声明由 `ts-rs` 导出为单文件 `packages/shared-protocol/src/generated.ts`，提交入库并在 CI 门禁校验无漂移。
- **固定导出命令**（供本地开发与运维 `SIMCITY_GENERATED_EXPORT_CMD` 接线）：
  - Cargo 直接执行：`cargo run -p sim-protocol --bin export_ts`
  - 根脚本封装：`pnpm export-types`
- **64 位整数安全边界（D-T-02）**：所有跨 IPC 的 `i64` / `u64` 字段在 Rust 侧统一标注 `#[ts(type = "number")]`（可空字段标注 `#[ts(type = "number | null")]`），并由 Rust 侧 `validate_safe_integers()` 与前端 `validate*SafeIntegers()` 双向复核 `±(2^53 - 1)`。

## 2. 本版 IPC 命令与状态推送

### 2.1 Tauri Command 清单

| 命令名 | 入参 | 返回值 | 说明 |
| --- | --- | --- | --- |
| `sim_get_full_snapshot` | 无 | `Result<FullSnapshot, IpcError>` | 启动初始化与 `state_seq` 失步 / `city_epoch` 变化时的全量兜底快照 |
| `sim_dispatch` | `{ command: SimCommand }` | `Result<CommandResult, IpcError>` | 提交玩家指令；若状态变更则同步向已注册通道推送 `StateFrame` |
| `sim_set_speed` | `{ speed: SimSpeed }` | `Result<StateFrame, IpcError>` | 切换模拟倍速；0.0.0.1 保留入口并递增 `state_seq`，暂不推进游戏日期 |
| `sim_subscribe_state` | `{ onFrame: Channel<StateFrame> }` | `Result<u64, IpcError>` | 注册状态推送通道，返回订阅 ID |
| `sim_unsubscribe_state` | `{ subscriptionId: u64 }` | `Result<(), IpcError>` | 注销状态推送通道 |

### 2.2 状态同步与失步兜底

- 增量推送结构为 `StateFrame`（含 `city_epoch`、`state_seq`、`hud`、`dirty_tiles`、`overlay_rev`）。
- 前端处理规则：
  - `frame.city_epoch !== currentCityEpoch`：立即调用 `getFullSnapshot()` 全量重建；
  - `frame.state_seq <= currentStateSeq`：静默丢弃过期帧；
  - `frame.state_seq > currentStateSeq + 1`：检测到丢帧，立即调用 `getFullSnapshot()` 全量兜底；
  - `frame.state_seq === currentStateSeq + 1`：应用 `hud` 与 `dirty_tiles` 并推进本地序号。

## 3. 本版 6 项接口定论（对应团队评审问题）

1. **单格铺路与 `PlaceRoadPath` 口径**：
   - 本版直接复用 `SimCommand::PlaceRoadPath { start, end, bend }`，保持接口结构不随 0.0.0.2 变更。
   - **0.0.0.1 仅接收单格请求（`start == end`）**；若 `start != end`，返回 `CommandResult { ok: false, error: Some(CommandErrorCode::UnsupportedInVersion { feature: "drag_road_path" }), ... }`。拖拽 L 型批量铺路在 `0.0.0.2` 启用。
   - 单格合法铺路按 `buildings.json` 中 `road_basic.cost_cents`（`10_000` 分 = ¥100）实时扣除国库并更新目标格及四邻的 4-bit `road_mask`；点到已占用格或越界格时，返回 `ok: true`、`accepted_tiles: []`、在 `rejected_tiles` 中记录对应 `TileRejectReason` 且不扣款。
2. **错误码枚举命名**：
   - **指令级错误码**（归属 `CommandResult.error`）：`CommandErrorCode`（tagged union，`#[serde(tag = "type")]`），变体为 `InsufficientFunds { needed_cents, available_cents }`、`Bankrupt`、`TooManyTiles { count, max }`、`InvalidArgument { message }`、`IntegerOverflow`、`UnsafeIntegerRange`、`UnsupportedInVersion { feature }`、`InternalError { message }`。
   - **单格跳过/拒绝原因**（归属 `RejectedTile.reason`）：`TileRejectReason`（`snake_case`），变体为 `out_of_bounds`、`invalid_terrain`、`occupied`、`locked`、`unknown_def`、`nothing_to_bulldoze`、`not_supported_in_version`。
   - **IPC 传输与壳层错误码**（归属 `IpcError.code`）：`IpcErrorCode`（`snake_case`），变体为 `invalid_argument`、`unsafe_integer_range`、`sim_thread_unavailable`、`channel_disconnected`、`unsupported_in_version`、`internal_error`。
3. **`HudSnapshot` 日期字段口径**：
   - `HudSnapshot` **同时携带 `tick` 以及 `year`、`month`、`day`**（与 `tech-architecture.md` §5.2 对齐），避免前端重复实现日历换算。
   - **0.0.0.1 冻结值**：`tick = 0`、`year = 1`、`month = 1`、`day = 1`、`speed = "paused"`，游戏时间不推进，顶栏展示「第 1 年 1 月 1 日」。
4. **版本号归属与注入方式**：
   - 展示版本号（`0.0.0.1`）由构建期从根 `VERSION` 注入：Rust 壳层经 `build.rs` 注入 `SIMCITY_DISPLAY_VERSION` / `SIMCITY_SEMVER`，并在 `FullSnapshot.display_version` 返回；Vite 前端经 `define` 注入 `__SIMCITY_DISPLAY_VERSION__` / `__SIMCITY_SEMVER__`。
   - **版本号严禁进入 `sim-core` 核心状态 `SimState` 与 `compute_state_hash()`**，保证跨补丁版本的确定性哈希与回放校验只受 `ENGINE_RULES_VERSION` 与模拟状态约束。
5. **`SimBridge` 与 `ProceduralVisualSpec` 的包归属**：
   - `SimBridge`、`AiBridge`、`MockSimBridge`、`IpcStats`、`FpsStats`、`SimcityDebugApi` 统一定义并导出于 **`packages/shared-protocol`**（`src/bridge.ts`、`src/mock-bridge.ts`），供前端、渲染包与测试包共享；`apps/desktop/src/bridge/tauri-bridge.ts` 仅保留唯一调用 `@tauri-apps/api/core` 的 `TauriSimBridge` 实现。
   - `ProceduralVisualSpec`（以及 `BuildingGameDataEntry` / `BuildingsGameDataFile`）定义并随 **`packages/shared-protocol`** 导出（`src/visual-spec.ts`），不进入 `sim-core` 模拟计算与 `gameDataHash`。
6. **测试约定（Mock 注入、`data-testid` 名单、Playwright 启动方式）**：
   - **Mock 注入接口**：浏览器访问 `?e2e=1` 自动启用 `MockSimBridge`，支持 URL 场景参数 `?e2e=1&scenario=default|low_funds|empty_funds` 与 `&treasury_cents=<整数>`；运行时在 `window.__SIMCITY_DEBUG__.mock` 暴露 `MockSimBridgeController`：
     - `setNextCommandResult(override | null)`：覆写下一次 `dispatch` 返回（支持静态 `CommandResult` 或回调）；
     - `emitStateFrame(frame)`：主动推送任意 `StateFrame`（用于测试 `state_seq` 跳号与 `city_epoch` 全量兜底）；
     - `reset({ treasuryCents?, cityEpoch? })`：重置 Mock 城市状态。
   - **冻结 `data-testid` 名单**（本版 UI 必须保持稳定）：
     - `app-root`：应用根容器
     - `game-canvas`：Three.js WebGL `<canvas>` 元素
     - `hud-treasury`：顶栏国库余额
     - `hud-net-income`：顶栏上月净收支
     - `hud-date`：顶栏当前日期
     - `hud-version`：顶栏展示版本号（如 `v0.0.0.1`）
     - `build-island`：底部居中建造工具岛
     - `tool-road`：建造工具岛中的普通道路按钮（选中态通过 `data-active="true"|"false"` 标示）
   - **Playwright 启动方式**：由 Playwright 配置的 `webServer` 自行启动 Vite 开发服务器，固定使用 `command: "pnpm --filter @gecheng/desktop dev"`、`url: "http://127.0.0.1:1420"`、`reuseExistingServer: !process.env.CI`（`vite.config.ts` 已锁定 `host: "127.0.0.1"`、`port: 1420`、`strictPort: true`）。

## 4. 存档版本与数据表约定

- `crates/sim-protocol/src/save.rs` 已建立 `SAVE_SCHEMA_VERSION = 1`、`ENGINE_RULES_VERSION = 1`、`SaveEnvelopeHeader` 与空迁移链 `MIGRATIONS: &[MigrationStep] = &[]`（D-T-29）。
- `packages/game-data/buildings.json` 已按 `sim-rules.md` §4 落齐全部 **16 组建筑**，货币单位统一为分（`cost_cents` / `monthly_upkeep_cents`）；`sim-core` 编译期 `include_str!` 嵌入并计算排除 `visualSpec` 后的 `gameDataHash`。
- `packages/game-data/rules_profile.json` 已落齐 E1–E4 临时规则开关（0.0.0.1 全为 `enabled: false`）。
