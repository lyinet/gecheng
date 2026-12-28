# 格城 0.0.10.0 人口里程碑与 AI 建筑 IPC 补充

配合[模拟规则 §6、§7、§12、§14](sim-rules.md)和[热力图与预警 IPC](ipc-v0.0.9.0.md)使用。
桌面、浏览器 HTTP 和 Mock 沿用现有建造、检查和存读档接口。
`FullSnapshot.hud` 与 `StateFrame.hud` 携带同一组新数据，前端无须单独轮询就业或奖励。

## 月结与里程碑

`HudSnapshot.milestone_mask` 是累计的 `u8` 掩码。月结按人口从低到高检查，首次达标才置位并发放一次性补贴。
人口回落保留已获奖励。补贴计入国库，月度净收支沿用账本的 `net_cents`。

| 位 | 档位 | 人口 | 补贴 | 横幅内容 |
| --- | --- | ---: | ---: | --- |
| bit0（1） | MS1 | 100 | ¥1,000 | 解锁「AI 市政顾问入口」 |
| bit1（2） | MS2 | 300 | ¥3,000 | 解锁「算力中心」 |
| bit2（4） | MS3 | 800 | ¥5,000 | 解锁「AI 自动化工厂」 |
| bit3（8） | MS4 | 1,500 | ¥10,000 | 城市称号「算力都市」 |

首份快照、切换城市后的首份快照和强制读档建立基线，并清除旧横幅。同城后续帧及跳号补拉的快照只提示新置位的档位。
同月跨档逐项列出，未关闭时可继续追加。关闭后重复收到同一掩码不会重弹。起步清单完成后按首个未置位档显示目标，人口已达标时提示「等待月结」。

## 建造、拆除和税收

`SimCommand::PlaceBuilding` 沿用 `def_id`、左上角 `anchor` 和 `rotation`。两种设施均占 2×2 空平地，四格一起校验。
锁定时建造栏直接显示人口条件。绕过界面发送未解锁指令时，内核返回 `ok=false`、`InvalidArgument`，
锚点的 `rejected_tiles[].reason` 为 `TileRejectReason::Locked`（JSON 为 `locked`），不扣款。
`BulldozeRect` 命中任一格拆除整栋，按 `building_id` 去重，返还实付造价的 30%，向下取整。

| `def_id` | 解锁 | 造价 / 退款 | 电 / 水 | 月维护 | 满运转月附加税 | 岗位 |
| --- | --- | --- | --- | ---: | --- | ---: |
| `ai_compute_center` | MS2 | ¥15,000 / ¥4,500 | 450 / 20 | ¥500 | 首座 ¥1,500，第 2 座 ¥1,050，第 3 座起 ¥750 | 20 |
| `ai_auto_factory` | MS3 | ¥12,000 / ¥3,600 | 250 / 30 | ¥400 | 每座 ¥1,200 | 10 |

算力中心按现存建筑的建造顺序排位，断供保留排位，拆除后重排。逐 Tick 按实际运转计税，断供时停止计税和提供岗位，维护费照扣。
`HudSnapshot.monthly_records[].ai_tax_cents` 是当月全部 AI 建筑的附加税合计，单位为分。
例如两座中心都满月运转时合计 255,000 分。维护费合计沿用 `road_upkeep_cents`。月报按时间升序传输，财政抽屉倒序展示。

## 就业与检查器

下列 `HudSnapshot` 派生值均为 `u32`，反序列化缺失时默认为 0。建筑详情仍由地块和建筑检查接口提供，单独更新就业字段无需再查建筑。

| 字段 | 口径 |
| --- | --- |
| `jobs_industrial_raw` | 运转中普通工业的原始岗位，工业税仍使用此值 |
| `displaced_jobs` | 每座运转中的 AI 工厂替代 60 个岗位，合计上限为原始工业岗位 |
| `jobs_ai` | 运转中的算力中心与 AI 工厂提供的岗位总数 |
| `effective_jobs` | 商业 + 原始工业 − 被替代 + AI 岗位 + 政策增量，下限为 0 |
| `unemployment_bp` | 劳动力为人口的 60% 向下取整。失业率为未就业人数占劳动力的万分比，向下取整，劳动力为零时取 0 |

人口 1,000、劳动力 600、一座 AI 工厂运转时，工业 400、商业 200 得到 550 个有效岗位，失业率为 833 万分比（8.3%）。
工业 600、商业 300 时有 850 个有效岗位，失业率为 0.0%，提示「仅替代压力 60」。

## 存档兼容

按 [D-T-36](decisions.md) 保留 `VERSION = 0.0.1.0`、`SAVE_SCHEMA_VERSION = 2`、`ENGINE_RULES_VERSION = 5`。
旧档仍须通过 schema、规则版本和 `gameDataHash` 校验。`MonthRecord.ai_tax_cents` 使用 `#[serde(default)]`，
IPC 在零值时也发送该字段。`.simsave` 的规范载荷对零值 `ai_tax_cents` 和 `acc_tax_ai` 省略写入，旧档缺失时按零恢复，
保留原有规范字节校验。就业派生值由内核重算。

## 前端 data-testid 契约

| 标识 | 行为 |
| --- | --- |
| `tool-ai-compute-center`、`tool-ai-auto-factory` | 解锁前禁用，按钮内显示「人口达到 300 解锁」或「人口达到 800 解锁」 |
| `milestone-banner`、`milestone-ms1` 至 `milestone-ms4`、`milestone-close` | 非阻塞晋级横幅、逐档奖励和关闭按钮 |
| `finance-entry`、`finance-col-ai-tax`、`finance-row`、`finance-ai-tax` | 财政入口、AI 附加税表头、逐月行及该行的金额 |
| `hud-unemployment`、`building-inspector`、`inspector-employment` | 顶栏失业率、建筑详情、全市岗位与替代压力 |
| `starter-progress`、`starter-done`、`starter-milestone` | 5/5、起步完成和后续人口目标 |

## 浏览器验收

[双模用例](../tests/e2e/specs/v00100-milestones-ai.spec.ts) 默认通过 `?e2e=1` 注入月结和检查数据，覆盖晋级、读档、税额、两种就业情形与起步目标。

```bash
pnpm exec playwright test tests/e2e/specs/v00100-milestones-ai.spec.ts
```

真内核请先用 `pnpm dev:browser` 启动专用测试实例，默认内核端口 8787。两端的 `SIMCITY_HTTP_PORT` 应一致。
用例通过 `?backend=http` 打开游戏，前后调用 `POST /api/sim_reset`，检查灰显和财政表，并从服务端铺路验证状态帧不会引入额外桥接调用。

```bash
SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test tests/e2e/specs/v00100-milestones-ai.spec.ts
```

## 满建夹具与跑批

在仓库根目录用 release 版 `sim-cli` 手动生成和测量。生成器在滨海平原分期建城，通过合法指令调税、铺路、建设水电和公园，
逐批等待区划升至 Lv3。核对全部区划、可建格占用至少 90%、MS4、两座中心与两座工厂运转后才导出。夹具更新与性能复测分开执行。

工作区测试 `committed_fullbuild_fixture_matches_current_versions_and_loads` 只读
[`tests/fixtures/fullbuild.simsave`](../tests/fixtures/fullbuild.simsave)，用标准信封解码器完整读档，
核对 `schema_version`、`engine_rules_version` 和当前内嵌游戏数据的 `game_data_hash`，并检查恢复后的满建条件。
三项中任一项变化时，开发者须手动重新生成并提交夹具。门禁遇到不兼容的夹具会直接失败，不会覆盖文件。

```bash
sim-cli generate-fullbuild --out tests/fixtures/fullbuild.simsave
sim-cli bench --from tests/fixtures/fullbuild.simsave --months 12
sim-cli save-bench --from tests/fixtures/fullbuild.simsave
sim-cli run --seed 1 --script opening_standard --months 30
```

- `run` 可用 `--save-out <档>` 导出标准信封，自动建父目录。批处理导出的独立文件固定修订号为 1、时间戳为 0，便于复现。
  `run` 与 `bench` 的 `--from <档>` 和 `--seed <n> --script <名>` 二选一。续跑从当前 Tick 起算，CSV 保留原城市的月份编号。
- `bench` 每月按 300 Tick 折算，也可指定 `--ticks 3600`。按[技术架构 §4.4、§9.6、§10.5](tech-architecture.md)记录
  `avg_tick_us`、`max_tick_us`，门槛分别为 ≤ 2,000 和 ≤ 8,000 微秒。
- `save-bench` 默认 20 次，可用 `--runs` 调整。保存计入编码、临时文件写入、读回比对与解码校验。读档独立计入读盘、完整校验和引擎恢复。
  输出 `save_p95_us`、`save_max_us`、`load_p95_us`、`load_max_us`，p95 取最近秩，存读各须低于 30,000 微秒。源档只读。
- S2 在 30 个月的 CSV 中分别查找 `population >= 300` 和 `milestone` 十进制掩码 bit1 首次置位的月份，本版只记录。
- S5 用 `cargo test -p sim-cli --test cli s5_compute_payback -- --nocapture` 记录运行率和回本期。
  满供理论投入 ¥15,000 + ¥8,000 × 45% = ¥18,600，月净收益 ¥1,500 − ¥500 − ¥400 × 45% = ¥820，约 22.68 个月。实测门槛为至少 12 个月。
