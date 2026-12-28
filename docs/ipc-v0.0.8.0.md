# 格城 0.0.8.0 启动大厅与预设地图 IPC 补充（Slice 5 收官）

配合 [浏览器验收](browser-acceptance.md) 和 [多槽位、自动存档与未保存进度 IPC](ipc-v0.0.7.0.md)
使用。本版新增预设地图查询和新建城市接口。大厅沿用已有的存档列表与读档接口。
展示版本仍由根目录 `VERSION` 提供，当前工作区保持 `0.0.1.0`。

## 预设地图

`sim-core` 根据地图 ID 和地块坐标确定性生成 64×64 地形，无需文件或网络读写。
接口返回全部三张地图。大厅新建城市时只展示「滨海平原」和「河谷盆地」。

| 地图 ID | 名称 | 水体格数 | 山地格数 | 地形分布 |
| --- | --- | ---: | ---: | --- |
| `plain` | 平地 | 0 | 0 | 默认地图，兼容旧城 |
| `coastal_plain` | 滨海平原 | 716 | 164 | 东侧为海岸，西北和西南有山地 |
| `river_valley` | 河谷盆地 | 192 | 360 | 三格宽的河道南北贯通，两侧边缘有山地 |

水体、山地在画布上分别渲染。建造命令对这些地块返回拒绝原因 `InvalidTerrain`
（`rejected_tiles[].reason` 为 `"invalid_terrain"`）。在单个水体或山地格上铺路不会扣款。

## 接口入口

### SimBridge 与 Tauri 命令

| SimBridge | Tauri 命令 | Tauri 参数 | 成功响应 |
| --- | --- | --- | --- |
| `listMapPresets()` | `sim_list_map_presets` | 无参数 | `MapPresetInfo[]` |
| `newCity(request)` | `sim_new_city` | `{ request: NewCityRequest }` | `NewCityResponse` |

### HTTP 路由

| 方法与路径 | 请求体 | 成功响应 |
| --- | --- | --- |
| `GET /api/sim_list_map_presets` | 无 | `MapPresetInfo[]` |
| `POST /api/sim_new_city` | `{ "city_name": "海风城", "map_id": "river_valley" }` | `NewCityResponse` |

HTTP 请求体直接使用 `NewCityRequest`。非法城市名或未知地图 ID 返回 `InvalidArgument`，
HTTP 状态码为 `400`，当前城市保持不变。

## 请求、快照与兼容性

| 类型 | 字段 | 说明 |
| --- | --- | --- |
| `MapPresetInfo` | `{ id: string, name: string }` | 稳定的地图 ID 与显示名称 |
| `NewCityRequest` | `{ city_name: string, map_id: string }` | 城市名去除首尾空白后最多 16 个 Unicode 标量值，空名回退为「格城」 |
| `NewCityResponse` | `{ snapshot: FullSnapshot }` | 直接返回新城完整快照，前端据此进入城市并建立未保存进度基线 |

`FullSnapshot.city_name` 保存规范化后的城市名，`FullSnapshot.map_id` 标识预设地图。
读档后前端使用快照恢复顶栏城名与地形。存档仍使用 `SAVE_SCHEMA_VERSION = 2` 和
`ENGINE_RULES_VERSION = 5`。默认值「格城」和 `plain` 对应的 `city_name`、`map_id`
字段分别省略，旧档载荷无需增加字段。读取缺少这些字段的旧档时使用相应默认值。

## 大厅与浏览器验收

显式的 `lobby=1` 显示启动大厅，`lobby=0` 隐藏。未显式指定时，`e2e=1` 或
`backend=http` 默认隐藏大厅，其他启动方式默认显示。Mock 验收打开
`index.html?e2e=1&lobby=1`，真内核验收打开 `index.html?backend=http&lobby=1`。

首次启动无存档时「继续最近城市」禁用。返回大厅时，若当前城市有未保存进度，先弹出确认框。
取消会留在城市，确认后仍保留当前城市，直到新建或读档。「继续最近城市」在当前城市无未保存
进度或没有最近存档时可直接返回当前城市。指定槽位读档使用「读取存档」。

| 操作 | 主要 `data-testid` |
| --- | --- |
| 启动与读档 | `launch-lobby`、`btn-lobby-continue`、`btn-lobby-slots`、`btn-lobby-load-<slot>` |
| 新建城市 | `btn-lobby-new`、`lobby-city-name`、`lobby-map-coastal_plain`、`lobby-map-river_valley`、`btn-lobby-create` |
| 城市与建造 | `hud-city-name`、`hud-treasury`、`hud-date`、`game-canvas`、`tool-road`、`status-toast` |
| 返回大厅 | `btn-open-lobby`、`lobby-return-confirm`、`btn-lobby-return-cancel`、`btn-lobby-return-confirm` |

[大厅与地图 E2E](../tests/e2e/specs/v0080-lobby-maps.spec.ts) 通过 `.hover-pill` 读取地块坐标
和地形提示。真内核模式需要 `SIMCITY_BROWSER_HTTP=1`，并让测试与 `sim_http` 共用专用的
`SIMCITY_SAVE_DIR`，每条用例前后都会清理测试存档并重置城市。
