# 格城 0.0.7.0 多槽位、自动存档与未保存进度 IPC 补充（Slice 6 收官）

配合 [浏览器验收](browser-acceptance.md)、[单槽位手动存读档 IPC 补充](ipc-v0.0.6.0.md) 和
[环境与满意度 IPC](ipc-v0.0.5.0.md) 使用。本切片把手动存档扩展为 `slot-1`、`slot-2`、
`slot-3`，增加只读自动存档、坏档回退候选和未保存进度查询。当前
`SAVE_SCHEMA_VERSION = 2`、`ENGINE_RULES_VERSION = 5`。展示版本仍由根目录 `VERSION` 提供，
当前工作区保持 `0.0.1.0`。

## 接口入口

### Tauri 命令

| 命令 | 请求 | 成功响应 | 说明 |
| --- | --- | --- | --- |
| `sim_list_save_slots` | 无参数 | `SaveSlotList` | 返回三个手动槽位、全部自动存档、未保存状态和最近有效自动存档候选 |
| `sim_save_slot` | `{ "slot": string }` | `SaveGameResponse` | 保存当前城市到指定手动槽位 |
| `sim_load_slot` | `{ "slot": string }` | `LoadGameResponse` | 校验并恢复指定手动槽位或自动存档 |
| `sim_delete_save_slot` | `{ "slot": string }` | `DeleteSlotResponse` | 删除指定手动槽位或规范自动存档 |
| `sim_has_unsaved_progress` | 无参数 | `boolean` | 查询当前城市相对于最近保存、读档或新建基线是否有进度 |

`sim_load_slot` 失败时返回 `SlotLoadError`。解码、恢复或安全整数校验失败都保留当前活城市，
只探测最近的有效自动存档，并把候选放在错误响应的 `fallback` 字段中。只有前端显式调用
`sim_load_slot` 读取这个候选时才会恢复它。

### HTTP 路由

浏览器真内核服务 `sim_http` 复用同一 `SimService`、`LocalSaveRepository` 和 `.simsave`
封装。存档目录由 `SIMCITY_SAVE_DIR` 指定。未设置时，服务为当前进程创建专属临时目录。

| 方法与路径 | 请求体 | 成功响应 |
| --- | --- | --- |
| `GET /api/sim_list_save_slots` | 无 | `SaveSlotList` |
| `POST /api/sim_save_slot` | `{ "slot": string }` | `SaveGameResponse` |
| `POST /api/sim_load_slot` | `{ "slot": string }` | `LoadGameResponse` |
| `POST /api/sim_delete_save_slot` | `{ "slot": string }` | `DeleteSlotResponse` |
| `GET /api/sim_has_unsaved_progress` | 无 | JSON 布尔值 |

请求体缺少字符串 `slot`、槽位名称不符合固定槽位规则或手动保存试图写入自动存档时返回
`400`。读取空槽返回 `404`。读取损坏或不兼容槽位返回 `422`。文件系统、服务锁、提交序号
溢出和其他服务错误返回 `500`。槽位读取错误的 `400`、`404`、`422` 和 `500` 响应体为
`SlotLoadError`，包含原始 `code`、面向用户的 `message` 和可选 `fallback`。列表查询和其他
命令的错误体沿用 `IpcError`，状态码按同一错误码映射规则返回。

| 错误码 | HTTP 状态 | 典型场景 |
| --- | ---: | --- |
| `invalid_argument` | 400 | `slot` 缺失、不是字符串或不是 `slot-1..3` / 规范 `auto-N` |
| `save_not_found` | 404 | 读取空槽 |
| `save_corrupted` | 422 | 封装、摘要、JSON 或状态校验失败 |
| `save_incompatible` | 422 | schema、规则版本或 `gameDataHash` 不兼容 |
| 其他 `IpcErrorCode` | 500 | 文件系统、状态锁、提交序号或服务内部错误 |

`sim_load_slot` 的成功响应和错误响应都遵循“先完成完整校验，再改变城市”的约定。失败不会
广播失败城市的恢复帧。成功恢复后城市纪元递增，状态序号从 0 开始，并广播包含全量脏地块
的新纪元帧。

## 共享 DTO

字段名称以下列出的就是 IPC JSON 使用的 snake_case 名称。Rust 的 `u64` 字段在 TypeScript
生成类型中映射为 `number`，发送给前端后会经过安全整数检查。

### `SaveSlotInfo`

`SaveSlotInfo` 沿用 0.0.6.0 的元数据 DTO。0.0.7.0 中手动槽列表固定包含 `slot-1`、
`slot-2`、`slot-3`，自动存档列表包含当前目录中的规范 `auto-000001` 形式槽位，并按新到旧
返回。字段如下。

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `slot` | `string` | 槽位标识 |
| `status` | `SaveSlotStatus` | `empty`、`ready`、`incompatible`、`corrupted` 或 `error` |
| `exists` | `boolean` | 正式槽位文件是否存在 |
| `city_id` | `string | null` | 存档城市 ID，不能读取时为 `null` |
| `revision` | `number | null` | 提交修订号 |
| `tick` | `number | null` | 存档时的模拟 Tick |
| `saved_at_unix_ms` | `number | null` | 保存时间的 Unix 毫秒值 |
| `schema_version` | `number | null` | 存档 schema 版本 |
| `engine_rules_version` | `number | null` | 引擎规则版本 |
| `game_data_hash` | `string | null` | `gameDataHash` 的小写十六进制 SHA-256 文本 |
| `error_code` | `IpcErrorCode | null` | 探测失败时的结构化错误码 |
| `message` | `string | null` | 面向用户的错误文案 |

空槽使用 `status: "empty"`、`exists: false`，其余元数据为 `null`。坏档和不兼容档仍会列出，
以便界面显示原因。

### `FallbackCandidate`

```text
{
  slot: string,
  saved_at_unix_ms: number,
  tick: number,
  month: number | null,
}
```

候选是按保存时间从新到旧找到的、通过完整读取校验的自动存档。它会排除本次失败的槽位，
也不会因为仅存在文件而被选中。`month` 是存档时 HUD 的月份，无法提供时为 `null`。

### `SaveSlotList`

```text
{
  manual_slots: SaveSlotInfo[],
  autosaves: SaveSlotInfo[],
  has_unsaved_progress: boolean,
  fallback: FallbackCandidate | null,
}
```

`fallback` 是当前列表可用的最近有效自动存档候选。它只提供候选信息，不自动改变活跃城市。
`has_unsaved_progress` 表示当前城市纪元和状态序号是否不同于自动存档控制器记录的保存基线。

### `SlotLoadError`

```text
{
  code: IpcErrorCode,
  message: string,
  fallback: FallbackCandidate | null,
}
```

这是 `sim_load_slot` 的结构化失败响应。`code` 和 `message` 描述原始失败槽位，
`fallback` 为空时表示没有可验证的自动存档可以供用户选择。

### `DeleteSlotResponse`

```text
{
  slot: string,
  deleted: boolean,
}
```

规范槽位合法但文件不存在时仍返回成功 HTTP 响应，并以 `deleted: false` 表示没有删除文件。

`SaveGameResponse` 和 `LoadGameResponse` 继续复用 0.0.6.0 的定义。响应中的 `slot` 表示
实际保存或读取的槽位，`LoadGameResponse.snapshot` 是恢复后的完整城市快照。

## 自动存档

自动存档由桌面壳层的单调时钟检查，与模拟倍速和存档展示时间无关。

* 检查窗口为 300 秒。每次到期检查都会重开窗口。
* 当前城市相对于自动存档基线没有变化时跳过写盘，结果为 `Unchanged`。
* 有变化时分配下一个规范自动槽位，例如 `auto-000001`，并使用和手动存档相同的原子提交、
  读回校验和 `.simsave` 封装。
* 最多保留 5 份自动存档。成功产生新档后，从旧到新之外的多余槽位会被删除。
* 自动存档写入或清理失败不会替换活城市。写入成功但清理失败时保留新档，并在后续检查中
  继续处理清理。
* 手动保存、成功读档和新建城市都会更新未保存进度基线，但不会重置自动存档检查窗口。

自动存档是只读槽位。前端可以读取它作为回退候选，但手动保存命令不能把手动内容写入
`auto-*` 槽位。

## 前端 `SimBridge`

`SimBridge` 在 `packages/shared-protocol/src/bridge.ts` 暴露以下 0.0.7.0 方法。Tauri、HTTP
和 Mock 实现保持同一返回类型。

| 方法 | 返回值 | 对应入口 |
| --- | --- | --- |
| `listSaveSlots()` | `Promise<SaveSlotList>` | `sim_list_save_slots` / `GET /api/sim_list_save_slots` |
| `saveSlot(slot)` | `Promise<SaveGameResponse>` | `sim_save_slot` / `POST /api/sim_save_slot` |
| `loadSlot(slot)` | `Promise<LoadGameResponse>` | `sim_load_slot` / `POST /api/sim_load_slot` |
| `deleteSaveSlot(slot)` | `Promise<DeleteSlotResponse>` | `sim_delete_save_slot` / `POST /api/sim_delete_save_slot` |
| `hasUnsavedProgress()` | `Promise<boolean>` | `sim_has_unsaved_progress` / `GET /api/sim_has_unsaved_progress` |

保存槽 UI 使用 `listSaveSlots()` 展示三手动槽和自动存档。非空手动槽覆盖、手动槽删除都要先
经过前端确认面板。读取失败时，UI 展示 `save-slots-feedback` 错误，并且仅当
`SlotLoadError.fallback` 非空时展示 `btn-restore-fallback`「恢复最近自动存档」按钮。
按钮由前端再次调用 `loadSlot(fallback.slot)`，回退过程是显式用户操作。

未保存进度指示器使用列表中的 `has_unsaved_progress`，关窗保护使用同一纪元和状态序号基线。
浏览器 `beforeunload` 事件在存在未保存进度时调用 `preventDefault()`，保存或成功读档后解除
阻止。

## 与 0.0.6.0 的向后兼容

0.0.6.0 的单槽接口继续保留，并仍然指向 `slot-1`。

| 旧接口 | 0.0.7.0 行为 |
| --- | --- |
| `sim_save_game` / `POST /api/sim_save_game` | 等价于保存到 `slot-1` |
| `sim_load_game` / `POST /api/sim_load_game` | 等价于读取 `slot-1` |
| `sim_get_save_slot_info` / `GET /api/sim_save_slot_info` | 继续探测 `slot-1` |

旧接口继续返回 `SaveGameResponse`、`LoadGameResponse` 或 `SaveSlotInfo`，调用方无需知道其他
槽位。新接口和旧接口共用同一目录、封装、版本检查、原子提交和失败保护。已有单槽存档会
自然出现在 `sim_list_save_slots` 的 `manual_slots[0]` 中，新增的 `slot-2`、`slot-3` 则从空槽
开始。
