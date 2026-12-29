# 格城 0.0.11.0 AI 市政顾问 IPC 补充（本地规则版）

配合[人口里程碑 IPC](ipc-v0.0.10.0.md)和[模拟规则 §10.3](sim-rules.md#103-顾问诊断规则20-条)使用。
月结首次达到 100 人解锁 MS1。游戏界面在 `(hud.milestone_mask & 1) !== 0` 时显示顶栏「AI 顾问」。
右侧抽屉标有「本地规则模式」。诊断由玩家提问触发，处理状态帧无需额外调用顾问接口。

## 命令与请求

桌面和浏览器共用 [SimBridge](../packages/shared-protocol/src/bridge.ts) 方法。表中最后一列为 Promise 解析后的类型，
字段以 [Rust 定义](../crates/sim-protocol/src/types/advisor.rs)和[生成的 TypeScript 类型](../packages/shared-protocol/src/generated.ts)为准。

| SimBridge / MockSimBridge | Tauri 命令与参数 | HTTP POST 路由与 JSON 请求示例 | 返回类型 |
| --- | --- | --- | --- |
| `advisorDiagnose(query)` | `advisor_diagnose` · `{ query }` | `/api/advisor_diagnose` · `{"query":"diagnose_bottleneck"}` | `AdvisorResponse` |
| `advisorPreviewDraft(draftId)` | `advisor_preview_draft` · `{ draftId }` | `/api/advisor_preview_draft` · `{"draft_id":1}` | `AdvisorDraftPreview` |
| `advisorApplyDraft(draftId)` | `advisor_apply_draft` · `{ draftId }` | `/api/advisor_apply_draft` · `{"draft_id":1}` | `AdvisorDraftResult` |
| `advisorIgnoreDraft(draftId)` | `advisor_ignore_draft` · `{ draftId }` | `/api/advisor_ignore_draft` · `{"draft_id":1}` | `AdvisorDraftResult` |

预览、确认和忽略只提交诊断返回的草案 ID。Tauri 使用 `draftId`，HTTP 使用 `draft_id`，均拒绝夹带动作或目标值。
草案 ID 和 Tick 在前端须为非负安全整数。HTTP 请求体缺字段、含多余字段或类型不符时返回 400 `BadRequest`。
确认和忽略的业务结果通过 HTTP 200 返回，调用方须检查 `AdvisorDraftResult.type`。

## 本地诊断与动作卡

| `AdvisorQueryKind` | 快捷问题 |
| --- | --- |
| `diagnose_bottleneck` | 排查当前最大经营瓶颈 |
| `optimize_finances` | 优化税率与收支 |
| `recommend_expansion` | 推荐扩建位置 |

三个问题共用[内核规则](../crates/sim-core/src/advisor.rs)的优先级。按 A01–A19 顺序取前 3 条命中项，均未命中时返回 A20。
每条至多带一张动作卡。纯提示或无可执行改动时省略 `action`。

| 类型 | 字段与含义 |
| --- | --- |
| `AdvisorResponse` | `city_epoch`、`diagnosis: AdvisorDiagnosis`、`drafts: AdvisorDraft[]`。只有财政卡登记草案 |
| `AdvisorDiagnosis` | `mode`、`query`、`summary`、`items: AdvisorRuleHit[]`、诊断时的 `state_tick`。本版 `AdvisorMode` 返回 `local_rules`，与 HUD 的 `ai_mode = "local_rule"` 拼写不同 |
| `AdvisorRuleHit` | `rule_id`、`summary`、`detail`、可选的 `action: AdvisorActionCard` |
| `AdvisorActionCard` | `label`、`patch: AdvisorActionPatch`。按 `patch.type` 区分财政和定位 |
| `AdjustFinances` | 可选的 `taxes: AdvisorTaxPatch` 与 `budget: AdvisorBudgetPatch`，同一卡可同时包含两者 |
| `HighlightTile` | `highlight: AdvisorHighlight`，只供前端定位 |

税率补丁的可选字段为 `residential`、`commercial`、`industrial`，拨款补丁为 `power`、`water`。
数值为目标百分数，省略项保持原值。连续两个月净收支为负且上月维护费超过税收时命中 A02。
维护费取上月的 `road_upkeep_cents`，税收合计住宅税、商业税、工业税与 AI 附加税。
若水电拨款均为 100%，返回的 `patch` 为 `{"type":"AdjustFinances","budget":{"power":80,"water":80}}`。

## 草案、预览与确认

[壳层服务](../apps/desktop/src-tauri/src/service/advisor.rs)在当前城市会话中登记 `AdvisorDraft`，初始状态为 `pending`。
字段包括 `draft_id`、`city_epoch`、`created_tick`、`expires_at_tick`、`rule_id`、`label`、`actions` 和 `status`。
`actions: AdvisorFinanceActions` 保存可选的 `taxes` 和 `budget`。前端按城市、规则和目标值匹配卡片与草案。

- 诊断和预览不改变城市。首次展示和重开抽屉时，前端为待确认草案请求预览。`AdvisorDraftPreview` 返回 `draft_id`、`status` 和 `changes: AdvisorDraftChange[]`。
- 每项改动含 `field`、`before`、`after`。`AdvisorDraftField` 取 `tax_r`、`tax_c`、`tax_i`、`budget_power` 或 `budget_water`。预览从最新城市状态读取 `before`，`after` 保留登记时的目标。手动把拨款改为 90% 后，重开同一张 A02 卡显示「90% → 80%」。
- `created_tick` 取诊断时的 `state_tick`，`expires_at_tick = created_tick + 900`。满 3 个游戏月（`tick >= expires_at_tick`）时，待确认草案变为 `expired`。界面用 HUD 的 Tick 禁用操作，服务端也按当前 Tick 复核。
- 草案表不入存档。新建、读档或重置成功后 `city_epoch` 切换，旧 ID 失效。未知或失效 ID 的预览返回 `status: "invalid"` 和空的 `changes`。

| `AdvisorDraftResult.type` | 其余字段 | 结果 |
| --- | --- | --- |
| `Applied` | `command: CommandResult` | 确认成功，状态变为 `applied`，同一 ID 只能生效一次 |
| `Ignored` | 无 | 状态变为 `ignored`，不派发指令、不改城市、不发帧 |
| `Rejected` | `status: AdvisorDraftStatus` | 草案已执行、已忽略、已过期或无效，不能再确认或忽略 |
| `CommandRejected` | `error: CommandErrorCode` | 内核拒绝财政指令，草案仍为 `pending` |

确认时服务端把整张卡转成一条内部指令 `SimCommand::ApplyAdvisorDraft { draft_id, actions }`，成功后写入回放。
前端不能通过 `sim_dispatch` 提交这条指令。税率或拨款有变化时，`state_seq` 只增加 1，所有改动合并为一帧 `StateFrame` 广播，`dirty_tiles` 为空。
若各项已达到目标，草案仍标记为 `applied`，但不增加 `state_seq`，也不发帧。确认回执和状态帧分开传递。

## 高亮与前端观测

`AdvisorHighlight` 包含左上角格坐标 `x`、`y`，格数 `width`、`height`，以及 `kind` 和 `label`。内核检查整个 1×1 或 2×2 区域均在地图内。

| `AdvisorHighlightKind` | 框色 | 选址 |
| --- | --- | --- |
| `recommend` | 青色 `#00E5FF` | 推荐位置的每一格都须是可建空平地 |
| `alert` | 橙红色 `#FF4D24` | 告警热点可指向已占地块 |

点击「定位查看」将镜头移到区域中心并替换当前高亮。定位和清除只改变视图，不登记草案、不派发指令、不改变城市。
关闭抽屉保留高亮，重新提问或切城时清除。下表的 `<ruleKey>` 通常为规则 ID，如 `A02`。

| 主要 `data-testid` | 观测内容 |
| --- | --- |
| `advisor-toggle`、`advisor-drawer`、`advisor-mode-badge`、`advisor-query-<query>` | 入口、抽屉、模式角标和三个快捷问题 |
| `advisor-summary`、`advisor-rule-<ruleKey>`、`advisor-card-<ruleKey>` | 总结、规则和动作卡。财政卡带 `data-draft-id` |
| `advisor-change-<ruleKey>-<field>`、`advisor-apply-<ruleKey>`、`advisor-ignore-<ruleKey>` | 改动前后值、确认与忽略 |
| `advisor-highlight-<ruleKey>`、`game-canvas` | 定位按钮的 `aria-pressed` 表示选中。画布的 `data-advisor-highlight` 为 JSON，如 `{"kind":"recommend","x":7,"y":9,"width":1,"height":1}` |
| `advisor-clear-highlight`、`advisor-close`、`advisor-highlight-bar` | 可在抽屉内或关闭后的提示条清除高亮。清除后移除画布属性 |

## Mock 与双模浏览器验收

[Mock](../packages/shared-protocol/src/mock-advisor.ts) 默认按注入的 HUD 预置 A01、A02 或无动作的 A20。
仅在 `?e2e=1&scenario=advisor_highlights` 且未命中财政诊断时，用 A08 商业区选址和 A14 未临路区划两张定位卡替换 A20。
真内核按实际城市数据诊断，A20 也可推荐扩建空地。

[顾问双模 E2E](../tests/e2e/specs/v00110-advisor.spec.ts) 覆盖 MS1、A02 拨款、A01 调税、忽略与单次确认、重新预览和过期。
定位用例核对画布属性和画布中心的悬停坐标，并验证高亮切换与两处清除入口。[渲染单测](../tests/unit/v00110-advisor-highlight.test.ts)核对两种框的实际材质颜色。

单独运行顾问 E2E 时，Playwright 默认使用 Mock。

```bash
pnpm exec playwright test tests/e2e/specs/v00110-advisor.spec.ts
```

真内核用例在每项测试前后调用 `POST /api/sim_reset`，通过 `?backend=http` 连接服务，实际建城并以 4 倍速推进月份。
先在一个终端用 `pnpm dev:browser` 启动专用测试实例，再在另一终端运行下列命令。内核默认端口为 8787，两端的 `SIMCITY_HTTP_PORT` 应一致。

```bash
SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test tests/e2e/specs/v00110-advisor.spec.ts
```

## 验收结果

`0.0.11.0` 已完成。Rust 测试 59 个套件共 569 项通过，前端单测 39 个文件共 496 项通过。
Playwright 全量在 Mock 模式通过 108 项、跳过 4 项；在设置专用 `SIMCITY_SAVE_DIR` 的真内核 HTTP 模式通过 106 项、跳过 6 项。
顾问专项的 4 项用例在两种模式下均通过，无跳过。格式、Clippy、类型检查和 `pnpm check:full` 均通过。
