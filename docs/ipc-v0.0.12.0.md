# 格城 0.0.12.0 议会提案、限时政策与市民舆情 IPC 补充（本地模式）

配合[市政顾问 IPC](ipc-v0.0.11.0.md)和[模拟规则 §9、§10.1–10.2](sim-rules.md)使用。
本城首次月结盈利后即可收到第一份议会提案。提案到达时只显示顶栏徽标和短暂提示，不暂停、不自动打开卡片。
「市民舆情」抽屉标有「本地模式」，可查看当期和往期热搜。

## 命令与请求

桌面和浏览器共用 [SimBridge](../packages/shared-protocol/src/bridge.ts) 方法。表中最后一列为 Promise 解析后的类型，
字段以 [Rust 定义](../crates/sim-protocol/src/types/proposal.rs)和[生成的 TypeScript 类型](../packages/shared-protocol/src/generated.ts)为准。

| SimBridge / MockSimBridge | Tauri 命令与参数 | HTTP POST 路由与 JSON 请求示例 | 返回类型 |
| --- | --- | --- | --- |
| `proposalStatus()` | `proposal_status` · 无参数 | `/api/proposal_status` · `{}` | `ProposalStatus` |
| `proposalResolve(proposalId, option)` | `proposal_resolve` · `{ proposalId, option }` | `/api/proposal_resolve` · `{"proposal_id":1,"option":"a"}` | `CommandResult` |

表决只提交正安全整数 ID 和小写 `"a"` 或 `"b"`。Tauri 用 `proposalId`，HTTP 用 `proposal_id`。
不能夹带效果、模板、到达时间或指定 `"shelved"`。前端桥接拒绝参数个数、ID 或选项不合法的调用，服务端独立校验。

| 情形 | 调用方收到的结果 |
| --- | --- |
| 查询或表决正常返回 | HTTP 200 直接返回表中对象。表决须检查 `CommandResult.ok` 和 `error`，状态帧另行广播 |
| HTTP 表决请求体无法解析为 JSON | HTTP 400 `BadRequest` |
| 表决字段非法、提案不存在、已处理或不属于当前城市会话 | 服务拒绝调用，`IpcError.code` 为 `invalid_argument`。HTTP 返回非 2xx 错误体，含 `code`、`message` |
| ID、Tick 或序号超出协议安全整数范围 | 安全整数校验错误 `unsafe_integer_range` |
| 表决到达时刚好满足自动搁置条件，调度器尚未处理 | 服务先提交并广播搁置结果。玩家收到 `ok: false`、`error.type: "InvalidArgument"`，本次选择不生效 |

## 提案状态与表决

`ProposalStatus` 一次返回同一城市会话的五个字段。未决提案的 JSON 键为 `pending`，无提案时为 `null`。

| 字段 | 含义 |
| --- | --- |
| `city_epoch` | 城市会话编号，切城或读档后用于排除旧响应 |
| `pending: PendingProposal \| null` | 同时至多一份。含 `proposal_id`、`arrived_tick`、`template_id`、`topic`、`option_a`、`option_b` 和两组展示用的 `effects_a`、`effects_b`（`ProposalEffect[]`） |
| `active_policies: ActivePolicy[]` | 生效政策。每项含 `group`、`value`、`start_tick`、`expires_at_tick`、`proposal_id` |
| `current_buzz: BuzzIssue \| null` | 当期热搜，未发布时为 `null`。`BuzzIssue` 含 `tick` 和 `headlines: BuzzHeadlines`，后者直接编码为 2 或 3 个字符串组成的数组 |
| `buzz_history: BuzzIssue[]` | 往期按 Tick 升序排列，不含当期 |

`StateFrame.council_pending_id` 为壳层附加的可选通知。正数表示有未决提案，`0` 表示已清空，省略时不通知议会变更。
卡片展示和表决后的政策刷新使用 `proposalStatus()`。表决成功后服务移除登记项，同一 ID 只能消费一次。

只有[壳层服务](../apps/desktop/src-tauri/src/service/proposals.rs)能从本城登记项取出选项对应的效果，生成内部指令
`SimCommand::ResolveProposal { proposal_id, result, arrived_tick, template_id, template_version, effects }`。
`ProposalResult` 取 `a`、`b` 或自动搁置的 `shelved`。搁置的 `effects` 为空，仍消费 ID 并写入回放。
前端的 `SimCommand` 从 `ReplayCommand` 排除此指令，桥接和[裸指令反序列化](../crates/sim-protocol/src/types.rs)也拒绝通过 `sim_dispatch` 直接提交。

## 调度、冷却与搁置

每个游戏月为 300 Tick。表中同一行的游戏时间和现实时间须同时满足。

| 事件 | 游戏时间 | 现实时间与条件 |
| --- | --- | --- |
| 首份提案 | 首次月结净收支为正 | 首份免冷却，当次月结即为例行议会 |
| 后续提案 | 距上一份到达至少 6 个月（1,800 Tick） | 距到达至少 240 秒，暂停也计时。无未决提案且有触发事件和可用模板 |
| 自动搁置 | 距本份到达至少 1 个月（300 Tick） | 到达后累计运行至少 120 秒，暂停不计。手动「稍后再议」不重置计时 |
| 随提案发布热搜 | 每份提案同时发布一期 | 不另等热搜冷却 |
| 单独发布热搜 | 距上一期至少 2 个月（600 Tick） | 距上一期至少 120 秒，首期免冷却。上一期随提案发布也算，独立热搜无需盈利月 |

盈利门槛只需达成一次。冷却满足后的月结可触发例行议会，连续赤字、严重污染、AI 工厂高失业、容量断电、首座 AI 建筑落成和人口里程碑也可触发。
候选提案先排除最近 5 条历史用过的模板，若为空则只排除最近 1 条。仍为空时不推进提案冷却。
拐点事件或例行议会未能发出提案时可单独发布热搜。[热搜模板](../packages/game-data/buzz_templates.json)填入本城名称、人口或失业率等数据，最近 10 条热搜不重复。

## 效果、政策与存读档

`ProposalEffect` 由 `type` 区分。[本地提案模板](../packages/game-data/proposal_templates.json)的两个选项可分别包含多项效果。

| `type` | 参数 | 入账或 `PolicyGroup` |
| --- | --- | --- |
| `TreasuryDelta` | `amount_yuan`（−5,000 至 5,000 元） | 立即换算成分入账，不占政策组 |
| `HappinessTempBonus` | `delta`（−10 至 10）、`months` | `happiness`，满意度分值 |
| `TaxIncomeMultiplierPct` | `pct_delta`（−15 至 15）、`months` | `tax_income`，全城税收倍率增减的百分点 |
| `EmploymentTempBonus` | `jobs_delta`（−200 至 500）、`months` | `employment`，岗位增减数 |

限时政策的 `value` 取对应的增减量，期限为 1–6 月。`start_tick` 取表决执行时的 Tick，`expires_at_tick = start_tick + months × 300`。
同组新政策覆盖旧值和到期时间，同一 Tick 以较后的指令为准。不同组可并存，最多 3 条。
仅在 `start_tick <= tick < expires_at_tick` 时生效，顶栏显示 `ceil((expires_at_tick - tick) / 300)` 个月，到期即隐藏。

- `SAVE_SCHEMA_VERSION = 2` 保留 `active_policies`、`proposal_seq`、`last_proposal_tick` 和 `ai_proposal_history`。
  每条 `ProposalHistoryEntry` 含 `proposal_id`、`template_id`、`result`、`arrived_tick`、`resolved_tick`。
- 表决或搁置时以 `arrived_tick` 写入 `last_proposal_tick`。读档后游戏冷却沿用存档中的到达 Tick，现实冷却从读档时重新计时。
- 未决提案、热搜和运行计时只在当前会话中保存。读档后 `pending: null`，丢弃未决卡片不算搁置。已生效政策按存档 Tick 和原到期 Tick 恢复。

## 前端观测与双模浏览器验收

| 主要 `data-testid` | 观测内容 |
| --- | --- |
| `opinion-toggle`、`opinion-drawer`、`opinion-mode-badge`、`opinion-close` | 舆情入口、抽屉、「本地模式」角标和关闭按钮 |
| `opinion-current`、`opinion-empty`、`opinion-history`、`opinion-issue-<tick>` | 当期列表、暂无热搜、往期列表及各期 |
| `council-badge`、`council-notice`、`council-card` | 提案徽标、提示条、议会卡。Esc 和点击遮罩均不关闭卡片 |
| `council-option-a`、`council-option-b`、`council-choose-a`、`council-choose-b` | 两项文案、利弊和表决按钮。成功后卡片关闭、徽标消失 |
| `council-defer`、`council-error` | 「稍后再议」只收起卡片并保留徽标。提交失败时显示错误 |
| `hud-active-policies`、`hud-policy-<group>` | 顶栏生效政策及各组数值、剩余月数。无生效政策时不显示列表 |

[Mock](../packages/shared-protocol/src/mock-bridge.ts) 用 `?e2e=1&scenario=pending_proposal` 预置「城市庆典」、当期与往期热搜及剩余 3 个月的满意度政策。
选择 B 后同组政策立即换成 −2、剩余 2 个月。[双模 E2E](../tests/e2e/specs/v00120-proposals.spec.ts) 用 `emitFrame` 推进至剩余 1 个月和到期。

真内核模式设置 `SIMCITY_BROWSER_HTTP=1`，通过 `index.html?backend=http` 连接专用服务，端口取 `SIMCITY_HTTP_PORT`（默认 8787）。
用例实际建城、以 4 倍速推进到首月盈利后暂停，核对热搜、表决、重复提交和读档结果。
请使用独立的 `SIMCITY_SAVE_DIR`，存读档场景会写入并清理 `slot-1`，每项真内核用例前后重置城市。
