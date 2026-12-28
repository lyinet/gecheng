# 格城 0.0.5.0 环境与满意度 IPC 补充（Slice 7）

配合 [环境规则](sim-rules.md#8-污染地价与满意度t8)、[浏览器验收](browser-acceptance.md) 和
[财政 IPC 补充](ipc-v0.0.4.0.md) 使用。当前 `ENGINE_RULES_VERSION = 5`，
`SAVE_SCHEMA_VERSION = 2`，展示版本仍由根目录 `VERSION` 提供。

## 快照与状态帧

HTTP 的 `GET /api/snapshot` 是 `POST /api/sim_get_full_snapshot` 的别名。Tauri 的
`sim_get_snapshot` 是 `sim_get_full_snapshot` 的别名。四个入口都返回 `FullSnapshot`。
全量快照和增量 `StateFrame` 的 `hud` 使用同一个 `HudSnapshot`。

| 字段 | 类型与含义 |
| --- | --- |
| `happiness_avg` | Rust 类型为 `Option<u8>`，TypeScript 类型为 `number \| null`。人口为 0 时为 `null`，界面顶栏显示「暂无居民」。有居民时显示 `n / 100` |
| `TileSnapshot.level` | `u8` 等级字段。空地和空区划为 0，已落成建筑从 1 开始。增量帧和全量快照沿用同一字段 |
| `TileSnapshot.flags` | `u8` 状态位掩码。`TILE_FLAG_ABANDONED = 16`，即 `1 << 4`。通过 `(flags & TILE_FLAG_ABANDONED) !== 0` 判断荒废 |

`happiness_avg` 由内核 HUD 快照提供。前端 `HappinessHud` 只按 `null` 或数值渲染，
不会从人口或建筑检查结果自行计算。

## 指令与回执

- `PlaceBuilding { def_id: "park_small", anchor, rotation }` 放置街心小公园。`park_small` 是
  `0.0.5.0` 起可用的初始市政建筑，当前占地为 1×1，`rotation` 取 0..=3。放置结果仍返回
  `CommandResult`，成功时 `accepted_tiles` 包含占用地块下标，`total_cost_cents` 为本次费用。
- HTTP 的 `POST /api/sim_dispatch` 请求体为 `{ "command": SimCommand }`。Tauri 的
  `sim_dispatch` 接收同一个 `SimCommand`，状态改变时继续通过状态订阅通道发布帧。
- `PlaceBuilding` 的建筑定义、占地校验、扣款和状态帧都由内核处理。前端工具栏的
  `tool-park-small` 只生成 `def_id: "park_small"` 的指令。

### 环境图层

前端 `getOverlay("pollution" | "land_value")` 通过桥接层读取环境图层。
HTTP 使用 `POST /api/sim_get_overlay`，请求体为 `{ "layer": "pollution" }` 或
`{ "layer": "land_value" }`。Tauri 使用 `sim_get_overlay`，参数字段相同。

成功响应是 4,108 字节二进制帧。前 12 字节是小端序帧头，其中偏移 0 的 4 字节为
`city_epoch: u32`，偏移 4 的 8 字节为 `state_seq: u64`。偏移 12 开始是按行主序排列的
4,096 个地块字节。污染和地价在检查器中保留 0..=100 的原值，图层字节按
`floor(255 * v / 100)` 编码。

### 建筑检查器

前端调用 `inspectBuilding(index)` 查询选中地块。该方法向桥接层传入行主序地块下标。
HTTP 请求为 `POST /api/sim_inspect_building`，请求体为 `{ "index": number }`。
Tauri 使用同名 `sim_inspect_building` 命令。合法下标没有已落成建筑时响应 `null`。

有建筑时响应为 `BuildingInspection`。

| 字段 | 类型与含义 |
| --- | --- |
| `city_epoch`、`state_seq`、`index` | 查询所属城市纪元、状态帧序号和请求下标。`index` 可以是建筑占地中的任一格 |
| `building_id`、`anchor_index`、`def_id`、`level`、`abandoned` | 实体 ID、左上角锚点下标、建筑定义 ID、等级和荒废状态 |
| `residents`、`resident_capacity` | 当前居民数和当前等级的居民容量。荒废后居民清零 |
| `jobs`、`job_capacity` | 当前运转岗位和岗位容量。断供或荒废时当前岗位为 0 |
| `powered`、`watered` | 最近发布的水电状态。尚未分配或不适用时为 `null` |
| `land_value`、`pollution` | 最近一次日结发布的占格均值，范围为 0..=100 |
| `good_days`、`bad_days`、`recover_days` | 连续达标、不良和恢复计数 |
| `satisfaction` | 住宅为满意度，商业和工业为经营适宜度。市政设施为 `null` |

住宅、商业或工业建筑的 `satisfaction` 包含 `tax`、`utilities`、`pollution`、
`employment`、`park`、`policy` 六个有符号分值，以及 0..=100 的 `total`。前端检查器
按字段原值显示六项分解和总分。

### 规则版本与配置

`ENGINE_RULES_VERSION` 已升至 5，`SAVE_SCHEMA_VERSION` 为 2。`packages/game-data/rules_profile.json`
中的 E4 条目保持关闭，即 `"id": "E4"` 的 `"enabled": false`。E4 关闭后，内核执行
升级与荒废判定，`TileSnapshot.level`、`TILE_FLAG_ABANDONED`、建筑检查器的转换计数和
满意度字段都按当前规则输出。

## 尚未接入的重开操作

HTTP 测试接口 `/api/sim_reset` 会切换 `city_epoch` 并重置序号。重开城市需统一 HTTP、
Tauri 和 `SimBridge` 的重置接口，停用旧订阅，重拉全量快照并从新城序号重新订阅。
