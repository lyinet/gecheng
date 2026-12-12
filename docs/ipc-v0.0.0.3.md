# 格城 v0.0.0.3 IPC 与接口确认

本文件是 `v0.0.0.3` 的接口确认定论（架构师，2026-12-12），口径遵循
`docs/tech-architecture.md`（§5.3、§8.3/§8.4）、`docs/sim-rules.md`（§2、§4 补充规则、
§5.2、§7.5、§13）、`docs/ipc-v0.0.0.1.md`、`docs/ipc-v0.0.0.2.md` 与
`.worktrees/pm-0003/docs/iterations/v0.0.0.3.md` §2.3。
上一版 tag `v0.0.0.2` 在 `main` 上打好之前，本版任何改动不进 `main`（D-V-22）：
本版工作在独立工作树 `.worktrees/arch-0003` 的 `dev/0.0.0.3-arch`（基线 `18de64e`）上进行，
主目录与 `main` 不动（运维正在主目录打 `v0.0.0.2` 的包）。版本号由架构师在本分支
执行一次 `node scripts/version.mjs bump d` 进为 `0.0.0.3`，各角色分支不再改版本号；
合入本版前先确认 `main` 上已有 tag `v0.0.0.2`，没有就停下说明、不要合入。

## 1. sim-protocol 不变：本版用到的既有类型

`SimCommand` / `CommandResult` / `CommandErrorCode` / `generated.ts` 本版**不增删字段、
不改形状**，`pnpm export-types` 应无漂移。各角色按下列既有定义实现：

- `PlaceZoneRect { zone, start, end }`：矩形两角顺序不约定，内核归一化。本版放开
  住宅 `zone = "residential"`；`commercial` / `industrial` 仍返回
  `CommandResult.ok = false` + `UnsupportedInVersion { feature }`，
  `feature` 定为 `place_zone_commercial` / `place_zone_industrial`（只作诊断信息，前端不按它分支）。
- 住宅区划批量规则同道路（tech §5.3、T6、D-T-05）：一次校验、原子扣款、只发 1 条指令；
  展开超过 4,096 格整条拒绝 `TooManyTiles { count, max = 4096 }`、零改动；
  冲突格（已有道路、已有区划、界外、非平地）进 `rejected_tiles` 跳过不收费
  （`occupied` / `out_of_bounds` 等既有 snake_case 变体，不新增）；
  合法格为 0 时 `ok = true`、`total_cost_cents = 0`（同道路空结果惯例）。
- 区划定价取 game-data `packages/game-data/buildings.json` 中住宅定义的
  `zone_cost_cents = 5000`（¥50/格，`res_lv1`）。前端预览价 = 可收费格数（空平地且非路非区划）× 5000 分，
  压着路时只按空地计价（同道路预览口径）。
- 指令级错误码同 v0.0.0.2：合法格总价大于国库走 `InsufficientFunds { needed_cents, available_cents }`
  （如需 180000、现有 123400 时提示「资金不足（还差 ¥566）」，还差额以元显示、不自行推算价格）；
  国库正好 ¥0 且总价大于 0 走 `Bankrupt`（不带金额），界面文案「国库已用完，无法建造」。
- 快照字段本版所需全部已在协议并已导出到 `generated.ts`，前端直接读、不用补字段：
  `TileSnapshot.zone`（`"residential"` / `"commercial"` / `"industrial"`，可为 null）、
  `TileSnapshot.flags` 的 `TILE_FLAG_CONSTRUCTING` 位（施工中）、`TileSnapshot.def_id`
  （落成 Lv1 为 `"res_lv1"`）、`TileSnapshot.level`；`HudSnapshot.population`（顶栏人口）、
  `HudSnapshot.speed`（当前倍速，高亮唯一依据）、`HudSnapshot.year/month/day`（日期照帧显示）。
- `sim_set_speed` 放开语义：设置倍速只改推进节拍（见 §2）；真正推进 Tick 在壳层节拍循环执行；
  切倍速**不写回放流**（内核 `set_speed` 只改 `speed`、递增 `state_seq` 出帧），
  只有 `SimCommand` 进回放流。成长类 Tick 推进须满足回放一致性与内存往返
  （验收 5：同种子同指令流跨 60 游戏日回放 2 次、日结后状态哈希一致；计数器与 rng 状态入档并纳入哈希）。
- E1–E4 临时规则（sim-rules §13）：开关在 `packages/game-data/rules_profile.json`。
  本版后端把 E1–E4 的 `enabled` 改为 true 并按开关生效、不得写死：
  E1 住宅需求固定 D_R = +50（每日开工名额 floor((50+19)/20) = 3）、
  E2/E3 电力与供水视为满足、E4 不判升级与荒废、只长到 Lv1。
  翻开关会改变 gameDataHash（D-T-36），在 v0.0.0.3 迭代记录 §3 写明（后端/产品落笔）；
  前端按 `level` / `def_id` 选外观，无额外字段。

## 2. 唯一新增接口面：壳层时钟注入点（`apps/desktop/src-tauri/src/service.rs`）

倍速节拍的时刻换算抽成可注入时钟的节拍器，落在壳层 `service` 模块
（不进 `generated.ts`、不走 IPC）。测试用假时钟断言节拍计数，后端壳层循环按同一接口执行推进：

```rust
pub trait SimClock: Send {
    fn now_ms(&self) -> u64;                       // 单调毫秒，唯一时间来源
}
pub struct SystemSimClock { /* Instant 为原点 */ }
pub struct TickScheduler { /* Box<dyn SimClock> + 当前倍速 + 基线 + 余量 */ }
impl TickScheduler {
    pub fn new<C: SimClock + 'static>(clock: C) -> Self;  // 初始 Paused，基线 = now
    pub fn set_speed(&mut self, speed: SimSpeed);          // 重置基线、余量清零
    pub fn ticks_due(&mut self) -> u64;                    // 消费流逝时间，余量结转
}
impl SimService {
    pub fn new_with_clock<C: SimClock + 'static>(seed, city_id, clock: C) -> Result<Self, IpcError>;
    pub fn poll_ticks_due(&mut self) -> u64;               // 只算到期 Tick 数，不执行
}
```

语义与速率（sim-rules §2：1x 每秒 10 Tick；第 n 次日结在 tick = 10n − 1 末尾）：

| 倍速 | 每 Tick 间隔 | 走 10 秒到期 Tick |
| :--- | :--- | :--- |
| `Paused` | — | 0（基线随轮询前移，恢复不补算） |
| `X1` | 100 ms | 100 |
| `X2` | 50 ms | 200 |
| `X4` | 25 ms | 400 |

- 不满一个间隔的余量保留到下次轮询（例：X1 下 150 ms + 150 ms = 3 Tick，不丢不溢）；
  切换倍速时基线重置、余量清零，切换前的时间不补算回来。
- 分工：节拍器与 `poll_ticks_due` **只算数不执行**。执行（引擎步进、成长结算、递增
  `state_seq` 出帧并经现有 Channel 推送）由后端本版的壳层节拍循环负责：
  循环调 `poll_ticks_due()` 拿到期数，再调引擎推进接口。`SimService::set_speed`
  已同步内核倍速与节拍器，后端循环不要另存一份倍速。
- `SimClock` 带 `Send` 约束（壳层状态要跨 Tauri 线程）。假时钟须满足 `Send`，
  推荐用共享原子计数（如 `Arc<AtomicU64>`）克隆句柄：注入前留一份克隆，测试里手动往上加毫秒数。
- 新城市开局默认倍速为 `Paused`（内核开局已如此，日期停在第 1 年 1 月 1 日、tick 0），
  壳层与前端都不得改这个默认；暂停时 Tick 不推进，但建造指令（铺路、画区、拆除）照常处理。
- 架构侧已在 `service.rs` 补假时钟单测覆盖以上口径：四挡各走 10 秒得 0/100/200/400、
  余量结转、切速不补算、经 `SimService::new_with_clock` 注入后 `poll_ticks_due` 与出帧倍速一致。
  测试写壳层用例时照此断言（验收 3「内核（壳层节拍）」条）。

## 3. 本版裁定定论（Mira Bot 2026-12-12 裁定，写入本确认）

1. **默认暂停与 Space**：进入地图时默认暂停，日期停在第 1 年 1 月 1 日。
   Space 在「暂停」与「暂停前的倍速」之间切换；「暂停前的倍速」记**前端**（App 状态）：
   开局默认 `x1`，切到暂停时记住切前档位，Space 恢复该档；从没选过倍速时回 `x1`。
   内核 `SimSpeed` 只存当前倍速（已在 `HudSnapshot.speed`），不再存第二份，
   避免污染回放/哈希口径。倍速按钮高亮只跟帧里的 `speed` 走，前端不本地猜测显示。
2. **推土机拆区划全清**：区划格一律清成空地，不退区划费。已落成住宅连建筑带区划拆掉、
   人口按该建筑入住数回落（`res_lv1` 为 −10）；施工中取消施工、计数器清零；
   空区划直接清掉。返还只给道路格（实付 30%），区划/建筑格贡献 0，
   `total_cost_cents` = −（道路返还总额），纯拆区划时为 0；国库 ¥0 照拆（sim-rules §7.5）。
   轻确认计数按「有东西可拆的格」数（道路/区划/建筑格，按最近快照数，空地不算），
   区划格也算，≥5 格或含 2×2 核心设施时弹确认（沿用 v0.0.0.2 的 `bulldoze-confirm*` testid）。
3. **区划与道路互占用**：区划格对铺路算已占用（铺路跳过、不收费），道路格对区划同理。
   两方向同一口径，验收 4 的「框里压着一行 6 格路只扣 ¥1,500」即按此数。

## 4. 本版新增 `data-testid` 名单（前端实现，测试按此断言）

沿用既有 `hud-treasury`、`hud-date`、`tool-road`、`build-island`、`build-preview`、
`status-toast`、`bulldoze-confirm` / `bulldoze-confirm-count` /
`btn-bulldoze-confirm` / `btn-bulldoze-cancel`，新增：

| testid | 元素 | 说明 |
| :--- | :--- | :--- |
| `tool-zone-residential` | 住宅区划工具按钮 | 与 `tool-road` 并列于建造浮岛；选中态沿既有工具按钮惯例 |
| `speed-control` | 倍速控件容器 | 顶栏内，含暂停/1x/2x/4x 四个按钮 |
| `speed-paused` | 暂停按钮 | 当前档 `data-active="true"`，其余为 `"false"`（只跟帧 `speed`） |
| `speed-x1` | 1x 按钮 | 同上 |
| `speed-x2` | 2x 按钮 | 同上 |
| `speed-x4` | 4x 按钮 | 同上 |
| `hud-population` | 顶栏人口 | 照帧 `HudSnapshot.population` 显示；与地块数对不上时也照帧显示 |

复用提示：区划框选的预计价/还差变红走 `build-preview`；资金不足/国库用完提示走
`status-toast`（文案见 §1）；日期照帧 `year/month/day` 显示「第 Y 年 M 月 D 日」、
前端不从 tick 自行换算（验收 3 前端单测条）。

## 5. 各角色切分支点与分工边界

后端、前端、测试从本分支的接口确认提交（`dev/0.0.0.3-arch` HEAD）切各自的
`dev/0.0.0.3-backend` / `dev/0.0.0.3-frontend` / `dev/0.0.0.3-test` 分支开工，
版本号已在本分支进为 `0.0.0.3`，各分支不要再改版本号。合入 `main` 前提：
`main` 上已有 tag `v0.0.0.2`。

- 后端：放开住宅 `PlaceZoneRect`（商业/工业按 §1 返回不支持）、成长节拍与开工名额、
  入住与日历、拆区划的人口回落与计数器清零、E1–E4 按开关生效、回放与内存往返用例；
  壳层节拍循环的执行侧（调 `poll_ticks_due` 推进并出帧）归后端本版实现。
- 前端：区划工具与框选预览价、空区划底色/施工脚手架/`res_lv1` 外观选择、
  顶栏人口、倍速控件与 Space 前端记忆、日期照帧显示、轻确认计数含区划格。
- 测试：内核 cargo 用例（计数、名额、扣款、日历、回放）、壳层假时钟用例（§2 口径）、
  前端纯函数单测、薄桩浏览器用例（只验指令与显示，D-T-16）、真包冒烟清单。
- 运维：`scripts/check.mjs` 第 7 步 game-data 自检（E1–E4 开启态）仍归脚本线，
  不在本版架构改动内；本版安装包、迭代记录与 tag 按每版惯例在验收后办理。
