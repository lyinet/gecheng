# 格城 0.0.9.0 热力图与预警 IPC 补充（Slice 5 收官）

配合[浏览器验收](browser-acceptance.md)和[启动大厅与预设地图 IPC](ipc-v0.0.8.0.md)使用。
热力图按需查询，条件预警随 HUD 发布。根目录 `VERSION` 仍为 `0.0.1.0`。

## 热力层接口

`layer` 可取 `power`、`water`、`pollution`、`land_value`。一次请求只返回一张图层。

| 入口 | 调用或请求体 | 成功响应 |
| --- | --- | --- |
| Tauri 命令 `sim_get_overlay` | `{ layer }` | `tauri::ipc::Response` 原始字节 |
| HTTP `POST /api/sim_get_overlay` | `{ "layer": "power" }` | `application/octet-stream` 原始字节，失败时返回 JSON 错误体 |
| Mock | `MockSimBridge.getOverlay(layer)` | 在内存中构造同格式字节包，经共享解析器返回 `OverlaySnapshot` |

三条路径使用相同的 **4108 字节**布局。前 12 字节为小端头，随后每格占 1 字节。

| 字节偏移 | 类型 | 含义 |
| --- | --- | --- |
| 0–3 | `u32` 小端 | `city_epoch`，城市世代 |
| 4–11 | `u64` 小端 | `state_seq`，状态序号 |
| 12–4107 | `u8[4096]` | 64×64 地图，按行主序排列，格下标为 `y * 64 + x` |

`SimBridge.getOverlay(layer)` 统一通过 `parseOverlay` 解包，调用方收到
`OverlaySnapshot { city_epoch, state_seq, cells }`，其中 `cells` 是 4096 字节的 `Uint8Array`。
仅在选中图层时请求数据，`overlay_rev` 变化时刷新当前图层。响应的 `city_epoch` 与当前城市不符，
或请求已被切层、关闭操作取代时，丢弃该响应。

编码见[技术架构 §8.2](tech-architecture.md#82-热力图编码表)。电力和供水用 0、64、192、255
分别表示不在网络或无用户、容量不足、足额供应、源设施。污染和地价按每格 0–100 的场值
`v` 编为 `floor(255 × v / 100)`。

## HUD 条件预警与兼容性

`FullSnapshot.hud` 和 `StateFrame.hud` 均携带 `HudSnapshot.alerts`。
数组元素为 `ConditionAlert { kind, affected_count, target_index }`，按[模拟规则 §15](sim-rules.md#15-条件预警阈值p0-23)
合并同类预警。只列当前生效的类别，每类至多一条，顺序固定。

| 顺序 | `kind` | 显示名称 | 定位行为 |
| ---: | --- | --- | --- |
| 1 | `power_outage` | 缺电 | 居中缺电建筑 |
| 2 | `water_shortage` | 缺水 | 居中缺水建筑 |
| 3 | `fiscal_deficit` | 财政赤字 | 打开财政抽屉 |
| 4 | `residential_pollution` | 住宅重污染 | 居中受影响住宅 |
| 5 | `high_unemployment` | 高失业 | 无定位按钮 |
| 6 | `abandoned` | 荒废 | 居中荒废建筑 |

建筑类按栋计数，`affected_count` 为受影响建筑数，`target_index` 为其中最小的锚点下标。
财政赤字与高失业属于全市指标，两字段分别为 `0` 和 `null`。

`alerts` 使用 `#[serde(default)]`，旧 HUD 缺少该字段时按空数组读取。
`alerts_count` 沿用原有语义，缺电和缺水两个活动类别各计 1，取值为 0–2。
预警列表由当前状态派生，不写入存档，不参与状态哈希。版本保持
`ENGINE_RULES_VERSION = 5`、`SAVE_SCHEMA_VERSION = 2`。

## 界面与定位

| 主要 `data-testid` | 行为 |
| --- | --- |
| `overlay-strip` | 左侧 48px 窄条。四个开关 `toggle-power-overlay`、`toggle-water-overlay`、`toggle-pollution-overlay`、`toggle-land-value-overlay` 互斥，选中项的 `aria-pressed` 为 `true`，再次点击关闭 |
| `overlay-legend` | 仅选中图层时显示，`data-layer` 标识当前图层，水电显示分档，污染和地价显示渐变色带 |
| `game-canvas` | 只读属性 `data-heatmap="on"` 表示建筑使用不透明矮白模，高度为原来的 0.35 倍。关闭图层后恢复原貌并设为 `"off"` |
| `alert-strip`、`alert-item-<kind>` | 右上角预警条按 HUD 顺序渲染，列表为空时隐藏 |
| `alert-count-<kind>` | 建筑类显示「N 栋」，财政赤字显示「预警中」，高失业显示「超过 18%」 |
| `alert-locate-<kind>` | 建筑类切回检查模式，将目标锚点移到画布中心。财政赤字打开财政抽屉，高失业无此按钮 |

白模跟随图层选择，切层等待新数据时保持开启。建造和检查仍可用。预警条直接读取 HUD，
处理预警和定位建筑均无需额外桥接调用。定位后将鼠标移到画布中心，`.hover-pill` 显示目标坐标，
再单击可打开 `building-inspector`。

## 浏览器验收

[热力图与预警 E2E](../tests/e2e/specs/v0090-heatmap-alerts.spec.ts) 两种模式都默认隐藏大厅。
在仓库根目录运行 Mock 验收，页面为 `index.html?e2e=1`。

```bash
pnpm exec playwright test tests/e2e/specs/v0090-heatmap-alerts.spec.ts
```

真内核 HTTP 验收打开 `index.html?backend=http`。使用专用测试实例，每条用例前后都会
`POST /api/sim_reset` 重置城市。内核端口默认为 8787，自定义时在两个终端设置相同的
`SIMCITY_HTTP_PORT`。先在第一个终端启动内核与 Vite。

```bash
pnpm dev:browser
```

服务就绪后在第二个终端执行同一文件。

```bash
SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test tests/e2e/specs/v0090-heatmap-alerts.spec.ts
```

Mock 注入两栋缺电住宅。真内核额外核对四层响应的媒体类型和字节数，等待两栋工业建筑落成后
将电力拨款调为 0，等供给更新再暂停。两种模式均验证合并为「2 栋」并定位到 `(12, 0)`，
真内核还会点击画布中心检查建筑详情。
