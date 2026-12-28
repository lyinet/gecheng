# 格城 0.0.6.0 单槽位手动存读档 IPC 补充（Slice 6）

配合 [浏览器验收](browser-acceptance.md)、[环境与满意度 IPC](ipc-v0.0.5.0.md) 和
[财政 IPC 补充](ipc-v0.0.4.0.md) 使用。本切片提供一个 `slot-1` 手动存档槽位，桌面端和
浏览器真内核模式共用 `.simsave` 封装、校验和恢复路径。当前 `SAVE_SCHEMA_VERSION = 2`，
`ENGINE_RULES_VERSION = 5`。展示版本仍由根目录 `VERSION` 提供，当前工作区保持 `0.0.1.0`。

## 接口入口

### Tauri 命令

| 命令 | 请求 | 成功响应 | 说明 |
| --- | --- | --- | --- |
| `sim_save_game` | 无参数 | `SaveGameResponse` | 保存当前城市到唯一槽位 `slot-1` |
| `sim_load_game` | 无参数 | `LoadGameResponse` | 完整校验并恢复 `slot-1` |
| `sim_get_save_slot_info` | 无参数 | `SaveSlotInfo` | 探测槽位，损坏或不兼容作为状态返回 |

`sim_load_game` 只在新引擎已经完成全部恢复和安全整数校验后替换当前城市。成功后由壳层
广播恢复帧。保存和槽位探测不会改变活跃城市。

### HTTP 路由

HTTP 浏览器验收服务复用同一 `SimService` 与 `LocalSaveRepository`。

| 方法与路径 | 请求体 | 成功响应 |
| --- | --- | --- |
| `POST /api/sim_save_game` | `{}` | `SaveGameResponse` |
| `POST /api/sim_load_game` | `{}` | `LoadGameResponse` |
| `GET /api/sim_save_slot_info` | 无 | `SaveSlotInfo` |

存档目录由 `SIMCITY_SAVE_DIR` 指定。未设置时，`sim_http` 为当前进程创建专属临时目录。
临时目录不会作为稳定的跨进程存档位置，测试进程也无法通过路径直接清理它。HTTP 服务
启动时会清理存档目录中的未提交 `.tmp` 临时文件。

## 共享类型

字段名称以下列出的就是 IPC JSON 使用的 snake_case 名称。Rust 的 `u64` 字段在 TypeScript
生成类型中映射为 `number`，发送前会经过跨 IPC 安全整数检查。

### `SaveSlotStatus`

```text
empty | ready | incompatible | corrupted | error
```

### `SaveSlotInfo`

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `slot` | `string` | 槽位标识，当前为 `slot-1` |
| `status` | `SaveSlotStatus` | 槽位探测状态 |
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

空槽返回 `status: "empty"`、`exists: false`，其余元数据字段均为 `null`。完整可读的槽位
返回 `status: "ready"`。版本、规则或数据表不兼容返回 `incompatible`。无法通过封装、摘要、
JSON 或状态校验返回 `corrupted`。文件系统故障或提交序号溢出返回 `error`。

### `SaveGameResponse`

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `slot` | `string` | 保存的槽位 |
| `city_id` | `string` | 保存城市 ID |
| `revision` | `number` | 本次提交修订号 |
| `tick` | `number` | 本次保存时 HUD 的 Tick |
| `saved_at_unix_ms` | `number` | 本次保存时间 |
| `city_epoch` | `number` | 保存时城市纪元 |
| `state_seq` | `number` | 保存时状态帧序号 |
| `hud` | `HudSnapshot` | 保存时完整 HUD |

### `LoadGameResponse`

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `slot` | `string` | 读取的槽位 |
| `city_id` | `string` | 恢复城市 ID |
| `revision` | `number` | 被读取存档的修订号 |
| `tick` | `number` | 被读取存档的 HUD Tick |
| `saved_at_unix_ms` | `number` | 存档记录的保存时间 |
| `snapshot` | `FullSnapshot` | 恢复后的全量城市快照 |

## `.simsave` 封装格式

文件由固定的 192 字节小端序头部和未压缩 JSON payload 组成。`SAVE_HEADER_LEN` 为 192，
payload 的上限是 `MAX_SAVE_PAYLOAD_BYTES = 32 MiB`。头部布局由
`crates/sim-protocol/src/save.rs` 与 `crates/sim-core/src/save/envelope.rs` 固定，不依赖
Rust 结构体内存布局。

| 偏移 | 长度 | 字段 | 编码 |
| ---: | ---: | --- | --- |
| `0` | `8` | `magic` | ASCII `GECHENG\0` |
| `8` | `4` | `schema_version` | 小端 `u32`，当前为 `2` |
| `12` | `4` | `engine_rules_version` | 小端 `u32`，当前为 `5` |
| `16` | `64` | `game_data_hash` | `gameDataHash` 的 64 字节小写十六进制文本 |
| `80` | `64` | `city_id` | UTF-8，右侧以 NUL 补齐 |
| `144` | `8` | `revision` | 小端 `u64` |
| `152` | `8` | `payload_len` | 小端 `u64` |
| `160` | `32` | `checksum` | 原始 SHA-256 摘要 |

摘要覆盖偏移 `0..160` 的头部字节和偏移 `192` 开始的 payload 字节，不包含 checksum 自身。
头部的 `game_data_hash` 用于验证当前游戏数据表，`engine_rules_version` 用于验证规则兼容性。

当前头部没有独立的 `tick` 字段。`tick` 保存在 JSON payload 的 `state.tick` 中，并在
`SaveReceipt`、`SaveSlotInfo`、`SaveGameResponse` 和 `LoadGameResponse` 中以独立字段提供。
JSON payload 包含 `metadata`、持久化的 `state` 和需要恢复的已发布网络数据。`state` 还包含
日期、资金、税率、拨款、随机数、地块、建筑、成长计数器和命令序号等可恢复状态。`city_epoch`、
`state_seq`、`overlay_rev`、待处理提案和回放日志不写入 payload。

## 保存提交与读档校验

保存由 `LocalSaveRepository` 串行执行，步骤如下。

1. 根据当前城市和正式槽位读取并校验旧档，得到下一个 `revision`。
2. 在同一存档目录创建唯一名称的 `.tmp` 临时文件。
3. 写入完整封装并调用 `sync_all()`。
4. 关闭文件，重新读取临时文件，限制最大读取长度，执行完整解码校验，并逐字节确认读回内容与写入内容一致。
5. 将临时文件原子替换为 `slot-1.simsave`，然后同步目录。Unix 下目录同步失败会尝试用保留的旧 inode 回滚。
6. 任一阶段失败都删除临时文件，旧正式档保持原样。启动或首次保存前也会清理遗留 `.tmp` 文件。

`.tmp` 和用于回滚的临时文件从不作为正式槽位读取。正式槽位只有完成替换的
`slot-1.simsave` 才会被探测。

读取先限制文件大小，然后按顺序校验完整头部、魔数、payload 长度、SHA-256 摘要、schema、
规则版本、`gameDataHash`、JSON 结构、城市 ID、状态结构和禁止字段。所有校验通过后才恢复
独立 `SimEngine`。恢复成功会通过 `replace_city` 切换城市，`city_epoch` 递增，`state_seq` 重置
为 0，并广播包含全量脏地块的新纪元帧。旧订阅收到新纪元后会拉取全量快照。

解码、恢复或 IPC 安全整数校验的任一步失败，活跃城市保持不变，也不会广播一个表示失败城市
的帧。HTTP 和 Tauri 两条路径都使用这个失败保护。

## 结构化错误

| 错误码 | 触发情况 | 用户文案 |
| --- | --- | --- |
| `save_not_found` | 读取空槽 | `此槽位暂无存档` |
| `save_corrupted` | 魔数、长度、摘要、JSON 或状态校验失败 | `存档已损坏，无法读取` |
| `save_incompatible` | 旧 schema、未来 schema、规则版本或 `gameDataHash` 不一致 | 旧版本为 `存档来自旧测试版，无法读取`。更高 schema 为 `存档来自更高版本，请升级客户端后再读取` |
| `save_io_error` | 文件读写、同步、替换或目录操作失败 | 读取阶段为 `读取存档失败，请检查文件权限`。其他阶段为 `保存失败，请检查磁盘空间和文件权限` |
| `save_revision_overflow` | 当前提交序号已达到 `u64` 上限 | `存档提交序号已达上限，无法保存` |

槽位探测会把上述错误映射到 `SaveSlotInfo.status`，所以损坏或不兼容的槽位仍可显示原因，
读取按钮只在空槽或存读档忙碌时禁用。

## 前端顶栏

顶栏提供 `保存` 和 `读取` 两个操作。

| 元素 | 选择器 | 行为 |
| --- | --- | --- |
| 槽位摘要 | `data-testid="save-slot-summary"` | 显示「暂无存档」、可读存档摘要或损坏/不兼容原因 |
| 保存按钮 | `data-testid="btn-save-game"` | 调用 `sim_save_game` 或 `POST /api/sim_save_game` |
| 读取按钮 | `data-testid="btn-load-game"` | 调用读取入口。空槽和忙碌时禁用，损坏或不兼容槽位保持可点击以显示错误 |
| 操作反馈 | `data-testid="save-feedback"` | `role="status"`，`data-kind="success"` 或 `data-kind="error"` |

成功反馈分别以「保存成功：」和「读取成功：」开头，并带日期、人口和资金摘要。失败反馈
分别以「保存失败：」和「读取失败：」开头，后接 IPC 的 `message`。

## 0.0.6.0 性能实测

切片 3 的 release 构建实测中期城市数据如下。环境为 Linux x86_64，roadmap 要求的 M4
本机尚未复测。

| 操作 | p95 |
| --- | ---: |
| 保存 | 12.162 ms |
| 读取 | 5.032 ms |

这两项是已有切片 3 的实测结果，本文件不外推其他机器或其他城市规模的数字。
