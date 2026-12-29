<p align="center">
  <img src="assets/banner.svg" alt="格城等距方块城市横幅" width="100%">
</p>

<p align="center">
  <a href="https://github.com/lyinet/gecheng/blob/main/LICENSE"><img alt="许可证 MIT" src="https://img.shields.io/badge/license-MIT-green.svg"></a>
  <a href="VERSION"><img alt="打包版本 0.0.1.0" src="https://img.shields.io/badge/package-0.0.1.0-blue.svg"></a>
  <a href="docs/roadmap.md"><img alt="0.0.14.0 已完成" src="https://img.shields.io/badge/development-0.0.14.0%20complete-teal.svg"></a>
  <img alt="平台 macOS arm64" src="https://img.shields.io/badge/platform-macOS%20arm64-lightgrey.svg">
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8DB.svg">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-1.100.1-dea584.svg">
  <img alt="Three.js" src="https://img.shields.io/badge/Three.js-rendering-black.svg">
  <img alt="状态 开发中" src="https://img.shields.io/badge/status-in%20development-orange.svg">
</p>

<p align="center"><strong>简体中文</strong> ｜ <a href="README.en.md">English</a></p>

# 格城（GECHENG）

格城是一款面向 macOS 的轻量城市建造策略游戏。在 64×64 的地图上铺路、划区、接通水电，让居民有房住、有工作。月底核对收支，再用污染和地价图层找出需要改善的街区。

> **0.0.14.0 已完成。** 本地试玩统计只存本机 `playtest-metrics.json`，零网络上报。设置抽屉「导出诊断包」由玩家通过系统保存对话框选择位置（macOS 使用 osascript，Linux 使用 zenity），导出 ZIP 诊断包，包含版本清单、脱敏并编号的日志（HTTP 模式不含日志）、不含槽位名的存档校验清单和试玩统计。导出前扫描，命中即中止且不留文件。成功、取消、扫描中止、失败均为固定提示。详见[本地试玩统计与诊断包导出接口说明](docs/ipc-v0.0.14.0.md)。
>
> **0.0.13.1 热搜与提案后台改写已完成。** 桌面端和 `sim_http` 先显示本地文案。打开舆情抽屉或议会卡时立即读取最新内容，面板可见期间会限次补拉改写文案。两个面板都关闭后停止补拉。未配置模型或调用失败时保留本地文案。详见[后台改写接口说明](docs/ipc-v0.0.13.1.md)。
>
> **[0.0.13.0 大模型网关与顾问联网](docs/ipc-v0.0.13.0.md)已完成，可以从源码试玩。** 打开「设置」中的「AI 模型」，选择厂商或自定义端点，保存 Key 后即可测试连接、查看延迟和今日用量，也可一键清除 Key。
> 月结时人口达到 100 人（MS1）后，打开「AI 顾问」自由提问。配置好模型后，顾问会联网回答。调用失败时，顾问会安静回退到本地规则，角标显示「鉴权失败」「超时」等具体原因。
>
> 尚未发布安装包。根目录 [`VERSION`](VERSION) 记录的打包版本仍为 `0.0.1.0`。

## 特色玩法

下表按当前源码的实现进度标注。想了解一栋住宅为什么没升级，可以打开建筑检查器，查看满意度总分及税率、水电、污染、就业、公园和政策六项分值。

| 特色 | 说明 | 状态 |
| :--- | :--- | :--- |
| 启动大厅 | [`0.0.8.0`](docs/ipc-v0.0.8.0.md) 为新城取名、继续最近城市或选择槽位读档。顶栏显示城市名，有未保存进度时返回大厅需确认 | ✅ 已实现 |
| 预设地图 | 「滨海平原」和「河谷盆地」采用确定性生成规则。地图分别渲染水域和山地，悬停时提示不可建造，尝试在这些地块上施工会被拒绝 | ✅ 已实现 |
| 起步清单 | [`0.0.9.1`](docs/browser-acceptance.md#0091-起步清单) 游戏左上角的可折叠清单引导你铺路 → 建电站与水塔 → 划 R / C / I → 人口破 100 → 首次月度盈利。完成后自动打勾，可随时跳过。浏览器在本机记住跳过和收起设置，大厅中不显示清单 | ✅ 已实现 |
| 核心循环 | 铺路、划住宅／商业／工业区，观察入住、就业和分区需求，按模拟步计税，月底查看收支 | ✅ 已实现 |
| 水电网络 | `0.0.2.0–0.0.3.0` 道路和高压线输电，水塔沿道路供水。通过图层查看供给，短缺时优先保障住宅 | ✅ 已实现 |
| 财政经营 | [`0.0.4.0`](docs/ipc-v0.0.4.0.md) 调整分类税率和水电拨款，追踪赤字预警，破产时可领取一次紧急援助。重开城市仍待统一 HTTP、Tauri 和 `SimBridge` 的重置接口 | ✅ 已实现 |
| 环境与满意度 | [`0.0.5.0`](docs/ipc-v0.0.5.0.md) 建街心小公园，查看污染和地价图层、全市满意度，在建筑检查器中跟踪升级、荒废与恢复 | ✅ 已实现 |
| 热力图与预警 | [`0.0.9.0`](docs/ipc-v0.0.9.0.md) 从左侧 48px 窄条切换电力、供水、地价和污染热力图，查看对应图例。开启任一图层后，建筑变为原高度 0.35 倍的不透明矮白模。右上角预警条按[模拟规则 §15](docs/sim-rules.md#15-条件预警阈值p0-23)合并同类预警。点击建筑类预警的「定位」，镜头飞到问题地块。财政赤字的「定位」打开财政抽屉 | ✅ 已实现 |
| 人口里程碑 | [`0.0.10.0`](docs/ipc-v0.0.10.0.md) 人口首次在月结达到 100、300、800、1,500 时，MS1–MS4 横幅逐档展示补贴和奖励。起步清单完成后显示下一个人口目标 | ✅ 已实现 |
| 算力中心 | 300 人解锁。首座满月运转贡献 ¥1,500 AI 附加税，第 2 座 ¥1,050，第 3 座起每座 ¥750。断供停产仍需维护 | ✅ 已实现 |
| AI 自动化工厂 | 800 人解锁。每座运转时提供 10 个岗位，最多替代 60 个工业岗位。检查器显示原始、被替代和有效岗位，可对照失业率判断影响 | ✅ 已实现 |
| AI 市政顾问 | [`0.0.11.0`](docs/ipc-v0.0.11.0.md) 达成 MS1 后，点击「AI 顾问」。右侧抽屉显示「本地规则模式」角标和 3 个快捷问题，可排查经营瓶颈、优化税率与收支或推荐扩建位置。每次最多显示 3 张动作卡。预览税率和水电拨款的「改动前 → 改动后」，再选「确认执行」或「忽略」。每份草案只能生效一次，满 3 个游戏月（900 Tick）过期，切城后失效。点击「定位查看」，镜头飞至推荐选址（青色框）或告警热点（橙红框）。高亮可切换、清除，也可与热力图同时显示 | ✅ 已完成 |
| 市民热搜与议会提案 | [`0.0.12.0`](docs/ipc-v0.0.12.0.md) 「市民舆情」按期展示本城热搜，每期 2–3 条。新提案到达时，顶栏显示徽标和 3 秒提示。表决后立即显示生效政策和剩余月数。读档会恢复生效政策，丢弃未决提案 | ✅ 已完成 |
| 顾问自由提问 | [`0.0.13.0`](docs/ipc-v0.0.13.0.md) 直接输入「如何改善供电？」等问题。未配置模型时由本地规则回答。联网请求总时限为 8 秒，切城或读档后丢弃旧回答 | ✅ 已完成 |
| 存档 | [`0.0.7.0`](docs/ipc-v0.0.7.0.md) 提供 `slot-1..slot-3` 三个手动槽位，每 5 分钟自动存档，未变化时跳过并最多保留 5 份。坏档可显式「恢复最近自动存档」回退，未保存进度会触发关窗确认。仍兼容 [`0.0.6.0`](docs/ipc-v0.0.6.0.md) 的单槽接口 | ✅ 已实现 |

设计目标是支持离线游玩、零遥测，安装包控制在 25 MB 以内。城市采用固定等距视角，建筑由代码生成。

## 路线图摘要

[完整路线图](docs/roadmap.md) 列出各里程碑的验收标准。市政顾问已通过 [Mock 与真内核 HTTP 双模 E2E](tests/e2e/specs/v00110-advisor.spec.ts)。

| 阶段 | 里程碑 | 进度 | 主要内容 |
| :--- | :--- | :--- | :--- |
| 核心循环 | 0.0.0.1–0.0.0.4 | ✅ 已完成 | 铺路、住宅入住、月底收税 |
| 各子系统 | 0.0.1.0–0.0.10.0 | ✅ 已实现 | 商业与工业、就业、水电、财政、环境、满意度、多槽位手动存读档、自动存档、坏档回退、启动大厅、预设地图、热力图与预警、起步清单、人口里程碑和 AI 建筑 |
| AI 市政顾问（本地规则版） | [0.0.11.0](docs/ipc-v0.0.11.0.md) | ✅ 已完成 | A01–A20 本地诊断、财政草案预览与单次确认、指令回放、地块高亮与镜头定位 |
| 市民热搜与议会提案（本地模板版） | [0.0.12.0](docs/ipc-v0.0.12.0.md) | ✅ 已完成 | 12 个提案模板、44 条热搜模板、当期与往期热搜、二选一表决、自动搁置、限时政策、存档与回放 |
| 接入大模型 | [0.0.13.0](docs/ipc-v0.0.13.0.md)–[0.0.13.1](docs/ipc-v0.0.13.1.md) | ✅ 0.0.13.1 已完成 | OpenAI 兼容网关、模型设置、顾问自由提问、本地回退、每日次数与单城 Token 额度。热搜和提案在后台依次改写，共享每滚动 1 小时 15 次的 B6 额度，迟到结果丢弃。 |
| 打磨与试玩准备 | 0.0.14.0–0.0.14.2 | ✅ 0.0.14.0 已完成 | 试玩统计与诊断包导出已完成。后续为数值校准、画面和操作打磨。 |
| MVP 测试版 | 0.1.0.0 | 规划中 | 通过全部门禁后向首批试玩者分发 macOS arm64 安装包 |

## 技术栈与架构

| 层 | 选型 |
| :--- | :--- |
| 桌面壳 | Tauri 2，目标平台为 macOS arm64 |
| 模拟内核 | Rust `sim-core` 以固定步长运行确定性模拟，不直接读写文件或网络 |
| 渲染与界面 | Three.js 正交等距渲染与 React HUD，通过 `SimBridge` 读取状态并发送指令 |
| 类型 | Rust `sim-protocol` 使用 ts-rs 导出 `generated.ts` 并纳入版本管理 |
| 工具链 | Rust、TypeScript、pnpm 工作区、Vite（端口 1420） |

```mermaid
flowchart LR
    UI["React + Three.js"] --> BR["SimBridge"]
    BR -->|桌面| IPC["Tauri IPC"]
    BR -->|?backend=http| HTTP["sim_http"]
    BR -->|?e2e=1| MOCK["MockSimBridge"]
    IPC --> CORE["sim-core"]
    HTTP --> CORE
```

参阅[技术架构](docs/tech-architecture.md)、[模拟规则](docs/sim-rules.md)和[项目总览](docs/final-plan.md)。接口说明见[本地试玩统计与诊断包导出](docs/ipc-v0.0.14.0.md)、[热搜与议会提案后台改写](docs/ipc-v0.0.13.1.md)、[AI 模型设置与顾问自由提问](docs/ipc-v0.0.13.0.md)、[市民热搜与议会提案](docs/ipc-v0.0.12.0.md)、[AI 市政顾问](docs/ipc-v0.0.11.0.md)、[人口里程碑与 AI 建筑](docs/ipc-v0.0.10.0.md)、[热力图与预警](docs/ipc-v0.0.9.0.md)、[启动大厅与预设地图](docs/ipc-v0.0.8.0.md)、[多槽位、自动存档与坏档回退](docs/ipc-v0.0.7.0.md)、[单槽位存读档](docs/ipc-v0.0.6.0.md)和[环境与满意度](docs/ipc-v0.0.5.0.md)。

## 版本号说明（四段式 A.B.C.D）

- 首个里程碑为 `0.0.0.1`。小版本递增 D，稍大版本递增 C，大版本递增 B，每次将后续位清零。A 在正式发布时确定。
- 打包版本以根目录 [`VERSION`](VERSION) 为准。Cargo、npm 和 Tauri 使用三段号 `A.B.(C×1000+D)`（C ≤ 64，D ≤ 999），例如 `0.0.1.0` 对应 `0.0.1000`。界面与日志显示四段号。
- `main` 上的功能进度可以领先于打包版本。发布时使用 `v<A.B.C.D>` 格式的 Git 标签，迭代记录见 [`docs/iterations`](docs/iterations)。

## 构建与验证

准备 Node.js、pnpm 10 和 [`rust-toolchain.toml`](rust-toolchain.toml) 指定的 Rust 1.100.1。桌面开发需要 Tauri 2 的系统依赖。

```bash
git clone https://github.com/lyinet/gecheng.git
cd gecheng
pnpm install
pnpm dev              # 启动 Vite 和 Tauri 桌面窗口
```

在仓库根目录按需运行以下命令。

```bash
pnpm exec playwright install chromium   # 首次运行浏览器测试时安装 Chromium
pnpm typecheck                         # 工作区类型检查
pnpm check                             # 按版本变化自动选择门禁档位
pnpm check:full                        # 完整本地门禁，含浏览器测试和内核性能检查
pnpm package:build                     # 在 macOS 上本地构建 arm64 安装包
```

### 0.0.6.0 验证结果

| 检查 | 本次结果 |
| :--- | :--- |
| Rust 工作区（`cargo test --workspace`） | 442 项通过，0 项忽略 |
| Vitest（`pnpm test:unit`） | 26 个文件，267 项全部通过 |
| Playwright 默认模式（`pnpm exec playwright test`） | 共 84 项，80 项通过，4 项仅在 HTTP 模式运行，默认跳过 |
| Playwright 真内核（`SIMCITY_BROWSER_HTTP=1`） | 下方三个文件共 12 项，11 项通过，1 项为仅 Mock 的保存失败注入用例，真内核下跳过 |

release 构建中期城市的保存 p95 为 12.162 ms，读取 p95 为 5.032 ms，环境为 Linux x86_64，roadmap 要求的 M4 本机尚未复测。损坏 fuzz 冒烟覆盖 250 例，固定种子为 `0x00600019c0def00d`。`pnpm check:full` 通过。由于未设置 `SIMCITY_SIMCLI_CMD`，门禁将 F1 记为待接线，未执行该步骤的 S1–S6 跑批。真内核全量运行（`SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test`）共 84 项，83 项通过，1 项跳过。

### 0.0.7.0 验证说明

本切片新增多槽位、自动存档、坏档回退和未保存进度的 Mock 与真内核浏览器验收，并补充
`tests/unit/v0070-save-slots-ui.test.ts` 的关窗守卫回归覆盖。轮间门禁命令如下。

```bash
pnpm typecheck
pnpm test:unit
pnpm exec playwright test \
  tests/e2e/specs/v0060-save-load.spec.ts \
  tests/e2e/specs/v0070-multi-slot.spec.ts
SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test \
  tests/e2e/specs/v0060-save-load.spec.ts \
  tests/e2e/specs/v0070-multi-slot.spec.ts
```

### 0.0.8.0 验证结果

| 检查 | 本次结果 |
| :--- | :--- |
| `pnpm check:full` | 通过（档位 full） |
| Rust 工作区（`cargo test --workspace`） | 489 项通过，0 失败，0 忽略 |
| Vitest（`pnpm test:unit`） | 31 个文件，326 项全部通过 |
| Playwright 默认模式（`pnpm exec playwright test`） | 共 94 项，90 项通过，4 项仅在 HTTP 模式运行，默认跳过 |
| 大厅与预设地图 Mock（`tests/e2e/specs/v0080-lobby-maps.spec.ts`） | 6 项通过 |
| 大厅与预设地图真内核 HTTP（`SIMCITY_BROWSER_HTTP=1`，并设置 `SIMCITY_SAVE_DIR`） | 6 项通过 |
| Playwright 真内核全量（`SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test`） | 共 94 项，93 项通过，1 项跳过 |

`VERSION` 仍为 `0.0.1.0`。`SAVE_SCHEMA_VERSION` 为 2，`ENGINE_RULES_VERSION` 为 5。由于未设置 `SIMCITY_SIMCLI_CMD`，门禁将 F1 记为待接线。

### 0.0.9.0 验证结果

| 检查 | 本次结果 |
| :--- | :--- |
| `pnpm check:full` | 通过（档位 full） |
| Rust 工作区（`cargo test --workspace`） | 53 个测试套件，503 项通过，0 失败，0 忽略 |
| Vitest（`pnpm test:unit`） | 33 个文件，354 项通过，0 失败 |
| Playwright 默认模式（Mock） | 共 98 项，94 项通过，4 项仅在 HTTP 模式运行，默认跳过 |
| [热力图与预警](tests/e2e/specs/v0090-heatmap-alerts.spec.ts) Mock | 2 项通过 |
| 热力图与预警真内核 HTTP | 2 项通过 |
| Playwright 真内核全量（`SIMCITY_BROWSER_HTTP=1`） | 共 98 项，97 项通过，1 项跳过 |

`VERSION` 仍为 `0.0.1.0`，`SAVE_SCHEMA_VERSION` 为 2，`ENGINE_RULES_VERSION` 为 5。

### 0.0.9.1 验证结果

| 检查 | 本次结果 |
| :--- | :--- |
| `pnpm check:full` | 通过（档位 full） |
| Rust 工作区（`cargo test --workspace`） | 53 个测试套件，503 项通过，0 失败，0 忽略 |
| Vitest（`pnpm test:unit`） | 35 个文件，389 项通过，0 失败 |
| Playwright 默认模式（Mock） | 共 102 项，98 项通过，4 项仅在 HTTP 模式运行，默认跳过 |
| [起步清单](tests/e2e/specs/v0091-starter-checklist.spec.ts) Mock | 4 项通过 |
| 起步清单真内核 HTTP | 4 项通过 |
| Playwright 真内核全量（`SIMCITY_BROWSER_HTTP=1`） | 共 102 项，101 项通过，1 项跳过 |

`VERSION` 仍为 `0.0.1.0`，`SAVE_SCHEMA_VERSION` 为 2，`ENGINE_RULES_VERSION` 为 5。

### 0.0.10.0 验证结果

`VERSION = 0.0.1.0`、`SAVE_SCHEMA_VERSION = 2`、`ENGINE_RULES_VERSION = 5`。以下为宿主机完整实测结果。

| 检查 | 结果 |
| :--- | :--- |
| `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`pnpm typecheck` | 全部通过 |
| `cargo test --workspace` | 56 个套件，535 项通过，0 失败，0 忽略（含满建夹具版本与读档门禁测试） |
| `pnpm test:unit` | 36 个文件，417 项通过，0 失败 |
| `pnpm check:full` | full 档步骤 1–11 和 F1–F4 全部通过。F3 标准开局 `opening_standard` 平均 25 µs/Tick，最大 177 µs/Tick。F4 跑批 10 年墙钟耗时 997 ms |
| Playwright（Mock） | 发现 108 项，104 项通过，4 项仅在 HTTP 模式运行，默认跳过 |
| Playwright（`SIMCITY_BROWSER_HTTP=1`） | 8 个真内核套件共 34 项：28 项通过、6 项仅 Mock 跳过、0 失败（含[里程碑与 AI 建筑双模用例](tests/e2e/specs/v00100-milestones-ai.spec.ts)） |
| S5 首座算力中心 | 满供运行 300/300 Tick，月净收益 82,000 分（¥820）。计入配套电站 45% 的建设与维护份额后，回本期 22.68 个月，达到 ≥ 12 个月的门槛 |
| S2 首跑（只记录） | 种子 1，`opening_standard` 跑 30 个月。第 1 月 360 人，`milestone=3`（MS1、MS2）。第 2 月 800 人，`milestone=7`（新增 MS3） |

**满建夹具** [`tests/fixtures/fullbuild.simsave`](tests/fixtures/fullbuild.simsave)（716 KB）使用滨海平原 `coastal_plain`，可建格占用 2991/3216（93%，门槛 ≥ 90%）。R / C / I 区划分别为 642 / 242 / 11 格，全部 Lv3。两座算力中心与两座 AI 自动化工厂均运转，`jobs_ai=60`，`milestone_mask=15`（MS1–MS4），无缺电或缺水。

`state_hash=fa1a9f7da6bd6f610d059de44c5598757df9d92c06806991fff1a00558ab36d2`

[满建复测](docs/ipc-v0.0.10.0.md#满建夹具与跑批)使用 **Linux x86_64 release 构建**，未在 M4 上实测。

| 指标 | 实测 | 门槛 |
| :--- | :--- | :--- |
| 从满建存档续跑 3,600 Tick（1 游戏年） | 平均 0.738 ms（738 µs），最大 1.884 ms（1,884 µs） | 平均 ≤ 2 ms，最大 ≤ 8 ms |
| 保存（含读回校验） | p95 12.254 ms，最大 12.572 ms | < 30 ms |
| 读档（含完整校验） | p95 8.481 ms，最大 8.489 ms | < 30 ms |

单独运行里程碑与 AI 建筑的 Mock 验收可用以下命令。

```bash
pnpm exec playwright test tests/e2e/specs/v00100-milestones-ai.spec.ts
```

### 0.0.11.0 验证结果

[顾问双模 E2E](tests/e2e/specs/v00110-advisor.spec.ts) 覆盖 MS1 入口、A02 拨款、A01 调税、忽略与重复确认、重开预览、草案过期，以及推荐和告警高亮的定位、切换与清除。

| 宿主机检查 | 结果 |
| :--- | :--- |
| `cargo fmt --all --check`、Clippy（`-D warnings`）、`pnpm typecheck` | 全部通过 |
| `cargo test --workspace` | 59 个套件，569 项通过 |
| `pnpm test:unit` | 39 个文件，496 项通过 |
| Playwright 全量（Mock） | 108 项通过，4 项跳过 |
| Playwright 全量（真内核 HTTP） | 106 项通过，6 项跳过（均为 Mock 专用用例；已设置专用 `SIMCITY_SAVE_DIR`） |
| Playwright 顾问专项 | Mock 和真内核 HTTP 各 4 项通过，均无跳过 |
| `pnpm check:full` | 通过；重新导出 `generated.ts` 后无差异 |

单独运行顾问的 Mock 验收可用以下命令。

```bash
pnpm exec playwright test tests/e2e/specs/v00110-advisor.spec.ts
```

### 0.0.12.0 验证结果

| 宿主机检查 | 结果 |
| :--- | :--- |
| `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`pnpm typecheck` | 全部通过 |
| `cargo test --workspace` | 61 个套件，602 项通过，0 失败 |
| Vitest（`pnpm test:unit`） | 41 个文件，521 项通过，0 失败 |
| Playwright 全量（Mock） | 111 项通过，4 项跳过（其中 0.0.12.0 专项 3 项全部通过：[议会卡片](tests/e2e/specs/v00120-council-card.spec.ts) 1 项、[提案与舆情](tests/e2e/specs/v00120-proposals.spec.ts) 2 项） |
| Playwright 专项（真内核 HTTP） | 4 项全部通过，覆盖市民舆情、议会表决与重复提交拒绝、读档丢弃未决提案和保留生效政策（已设置专用 `SIMCITY_SAVE_DIR`） |
| `pnpm check:full` | 通过（1–11 及 F1–F4 全绿；重新导出 `generated.ts` 无差异） |

单独运行提案与舆情的 Mock 用例可用以下命令。

```bash
pnpm exec playwright test tests/e2e/specs/v00120-proposals.spec.ts
```

### 0.0.13.0 验证结果

| 宿主机检查 | 结果 |
| :--- | :--- |
| Rust 格式、Clippy 和 TypeScript 类型检查 | 全部通过（`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`pnpm typecheck`） |
| `cargo test --workspace` | 63 个套件，651 项通过，0 失败 |
| Vitest（`pnpm test:unit`） | 44 个文件，579 项通过，0 失败 |
| Playwright 全量（Mock） | 113 项通过，4 项跳过 |
| [大模型网关与顾问专项](tests/e2e/specs/v00130-ai-gateway.spec.ts)（Mock） | 2 项通过 |
| 大模型网关与顾问专项（真内核 HTTP） | 6 项通过，覆盖保存后不回显、测试连接计次、清除 Key、模型摘要、401、429、断连、非 JSON、超时、切城与在途切城的纪元隔离、单城额度用完 |
| `pnpm check:full` | 通过（1–11 及 F1–F4 全绿；Key 全文扫描 0 命中；重新导出 `generated.ts` 无差异） |

### 0.0.14.0 验证

| 宿主机检查 | 结果 |
| :--- | :--- |
| `cargo test --workspace` | 63 个套件，729 项通过 |
| Vitest（`pnpm test:unit`） | 46 个文件，604 项通过 |
| Mock E2E | 119 项通过，9 项跳过 |
| 真内核 E2E | 124 项通过，9 项跳过，1 项失败。失败为既有的 `v00110-advisor.spec.ts:240`（invokeCount 断言） |
| `pnpm check` | full 档通过 |

### 浏览器真内核验证

Playwright 默认使用 `MockSimBridge`，跳过仅支持真内核的用例。验证 Rust 内核时，请在两个终端将 `SIMCITY_SAVE_DIR` 设为**同一个专用测试目录**。大厅用例会在每次测试前后清理存档并重置城市。未设置该变量时，`v0080-lobby-maps` 和依赖空槽或损坏文件的 `v0060-save-load`、`v0070-multi-slot` 真内核用例会跳过。

同时在两个终端将 `SIMCITY_AI_DIR` 设为**同一个独立的 AI 测试目录**，与存档目录分开。网关用例会保存并清除测试密钥，临时修改本城额度后恢复文件。请勿使用日常游戏目录。用例自带本地模型服务，无需提供个人密钥。

在第一个终端运行 `pnpm dev:browser`。等本地内核服务（8787）和 Vite（1420）就绪，在第二个终端运行以下命令。自定义端口时，两端的 `SIMCITY_HTTP_PORT` 应一致。

```bash
SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test \
  tests/e2e/specs/browser-http.spec.ts \
  tests/e2e/specs/v0050-environment.spec.ts \
  tests/e2e/specs/v0060-save-load.spec.ts \
  tests/e2e/specs/v0070-multi-slot.spec.ts \
  tests/e2e/specs/v0080-lobby-maps.spec.ts \
  tests/e2e/specs/v0090-heatmap-alerts.spec.ts \
  tests/e2e/specs/v0091-starter-checklist.spec.ts \
  tests/e2e/specs/v00100-milestones-ai.spec.ts \
  tests/e2e/specs/v00110-advisor.spec.ts \
  tests/e2e/specs/v00120-proposals.spec.ts \
  tests/e2e/specs/v00130-ai-gateway.spec.ts
```

环境、热力图与预警、起步清单、里程碑与 AI 建筑、市政顾问、议会提案与市民舆情套件都会在每条测试前后重置本地服务中的城市。议会存读档用例还会写入并清理 `slot-1`。请使用专门的测试实例，端口设置和手动试玩步骤见[浏览器验收指南](docs/browser-acceptance.md)。

## 参与贡献

欢迎提交 Issue 与 Pull Request。开工前请先读 [`docs/roadmap.md`](docs/roadmap.md) 本版验收与 [`docs/decisions.md`](docs/decisions.md)：已冻结的口径若要改，先加一行决策再随版本落地。各角色在自己的分支工作（如 `dev/<版本号>-<角色>`），提交前跑 `pnpm check` 全绿，不提交密钥、token、个人邮箱与本机绝对路径。

## 许可证

[MIT](LICENSE) © lyinet
