# 格城 0.0.4.0 财政 IPC 补充（P0-14、P0-15）

配合 [财政规则 §7](sim-rules.md#7-财政与按运行-tick-计税) 和 [浏览器验收](browser-acceptance.md) 使用。当前 `ENGINE_RULES_VERSION = 4`，展示版本仍由根目录 `VERSION` 提供。

## 快照与状态帧

HTTP 的 `GET /api/snapshot` 是 `POST /api/sim_get_full_snapshot` 的别名。Tauri 的 `sim_get_snapshot` 是 `sim_get_full_snapshot` 的别名。四个入口都返回 `FullSnapshot`。全量快照和增量 `StateFrame` 的 `hud` 使用同一个 `HudSnapshot`，新增九个字段。

| 字段 | 类型与含义 |
| --- | --- |
| `tax_r`、`tax_c`、`tax_i` | 住宅、商业、工业税率，整数百分数 0–20，初值各 9 |
| `budget_power`、`budget_water` | 电力、供水拨款，整数百分数 0–100，初值各 100 |
| `deficit_warning` | 布尔值。国库低于 ¥2,000 或连续两月亏损时触发，余额恢复到至少 ¥2,000 且最近月净额非负时解除 |
| `is_bankrupt` | 布尔值。国库 ≤ 0 时为真。禁止付费建造，仍可拆除、调税和调整拨款 |
| `emergency_aid_available` | 布尔值。尚未领取且连续三次月结均满足国库 ≤ −¥10,000、当月净额 ≤ 0 时可领取 |
| `emergency_aid_claimed` | 布尔值。该城已经领取过一次援助，随存档保留 |

顶栏直接读预警和破产标记。`monthly_records` 最多 12 条，内核按年月升序保存，抽屉按最新在前显示。金额单位为分。`MonthRecord.road_upkeep_cents` 沿用旧字段名，含道路、高压线、燃煤电站和水塔的维护费合计。月报净额取 `net_cents`，中途调参只影响后续运行的 Tick。

## 指令与回执

- `SetTaxRates { r, c, i }` 和 `SetBudget { power, water }` 按字段更新。滑块的 `input` 只预览，原生 `change` 提交，未改项传 `null`。任一数值超出允许范围时整条指令拒绝。
- 设置发生变化时，即使暂停也推进 `state_seq` 并发布含完整 HUD 的帧，`dirty_tiles` 可以为空。重复提交相同值或全部传 `null` 仍返回 `ok: true`，序号不变且不出帧。拒绝也不出帧。界面收到回执即可结束等待，拒绝时恢复上次确认值。
- HTTP 的 `POST /api/sim_dispatch` 返回 `{ result, frame }`，无帧时 `frame` 为 `null`。HTTP 桥从 `/api/sim_frames` 轮询帧。Tauri 的 `sim_dispatch` 返回 `CommandResult`，通过订阅通道广播帧。
- `emergency_aid_available && !emergency_aid_claimed` 时自动弹窗。选择“继续”或按 Esc 后，同次资格不再自动弹出，可从财政抽屉再次打开。`AcceptEmergencyAid` 成功立即入账 2,000,000 分，刷新余额和领取标记。无资格或重复领取返回 `InvalidArgument`。

## 尚未接入的重开操作

弹窗提供领取与继续。HTTP 测试接口 `/api/sim_reset` 会切换 `city_epoch` 并重置序号。重开城市需先统一 HTTP、Tauri 和 `SimBridge` 的重置接口，停用旧订阅、重拉全量快照并从新城序号重新订阅。
