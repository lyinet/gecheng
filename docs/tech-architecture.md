# 「格城」桌面端技术架构 · Phase 0 评审终版（冻结）

- **文档版本**：v4.0 · Phase 0 评审终版（冻结）· 2026-12-12
- **责任人**：架构师（产品经理按 Mira Bot 终裁 g-group-2#25 落档）
- **适用版本**：从 0.0.0.1 起；各能力在哪一版上线见 `roadmap.md`
- **旧版**：v3.1 已归档到 `docs/archive/tech-architecture-v3.1.md`，不再维护

---

## 0. 文档信息与冻结规则

### 0.1 来源与关联文档

| 项 | 内容 |
| :--- | :--- |
| 裁定来源 | Mira Bot 终裁 g-group-2#25（V1、V2、V4–V7，G1、G3、G5–G8，T1–T14）；落档补裁 D-V、D-G、D-T 各编号（各节就地标注，完整清单以 `decisions.md` §5 为准） |
| 数值规则 | `docs/sim-rules.md`（时钟、超时、冷却、配额、建筑参数、公式的唯一定义处） |
| 产品范围与验收 | `docs/product-plan.md` |
| 版本路线 | `docs/roadmap.md`（各能力的上线版本） |
| 决策记录 | `docs/decisions.md`（本文冻结后的一切改动入口） |
| 迭代记录 | `docs/iterations/v<四段号>.md`，模板 `docs/iterations/TEMPLATE.md` |

### 0.2 命名

- 对外工作名为「格城」，用于窗口标题、安装包名、关于页、诊断包文件名。项目内部代号 simcity，只用于仓库与内部沟通（V7）。
- 应用 ID：`app.gecheng.desktop`。正式产品名待老板定（§12），定名后只改展示名，应用 ID 不变。
- 终裁指定的两个内部变量名照用：构建注入的 `SIMCITY_DISPLAY_VERSION`（§3.3）和调试对象 `window.__SIMCITY_DEBUG__`（§10.4）。二者是内部标识，不对外显示。

### 0.3 冻结规则

1. 本文自 v4.0 起冻结。任何改动先在 `decisions.md` 新增一条决策（编号、原因、影响章节），再把本文版本升到 v4.1、v4.2……，并在当版迭代记录里写明。不允许直接改正文。
2. 章节号 0–12 及 §5–§8 的小节号是固定的，其他文档按号引用，不得改号或挪号。新增内容只追加小节。
3. **数字只定义一次**（总原则 4）：时钟、超时、冷却、配额、建筑参数和公式全部引用 `sim-rules.md` 的编号，本文不重抄。本文只定义以下工程数字：

| 工程数字 | 定义处 |
| :--- | :--- |
| 版本校验上限 C ≤ 64、D ≤ 999 | §3.2 |
| Rust 工具链 1.100.1、Vite 开发端口 1420（strictPort） | §1.4 |
| 状态推送合批 100 ms、热力层字节头 12 字节 | §5.2 |
| 密钥文件权限 0600 | §7.5 |
| 提案到达提示条 3 秒 | §8.4 |
| 启动到出现地图 ≤ 3 秒、新建城市进入地图 ≤ 1 秒（产品验收数字） | `roadmap.md` 0.0.0.1、0.0.8.0 |
| 自动存档保留 5 份 | §9.3 |
| FPS 采样 60 秒 | §10.5 |
| 批量指令上限 4096 格 | §5.3 |
| 送给模型的城市名、玩家问题长度上限 | §7.1 |
| AI 响应体上限 32 KiB、模型文案长度上限 | §7.2 |
| 右侧抽屉宽 340 px、HUD 各区尺寸、窗口最小内容区 1440 × 760 | §8.4 |
| 存档体积上限 | §9.5 |
| 日志保留天数 | §11.2 |
| 总 DrawCall ≤ 25 | §8.1 |
| 热力图编码值、道路掩码值 | §8.2、§8.3 |
| 单 Tick 耗时门禁 | §4.4 |
| 存读档耗时门禁 | §9.6 |
| FPS 门禁 | §10.5 |
| 包体积、内存门禁 | §11.4 |

### 0.4 总原则

终裁 g-group-2#25 的五条总原则，照录原文（`decisions.md` §1）。终裁没覆盖的问题按这五条处理，本文引用时写“总原则 N”：

| 编号 | 裁定 |
| :--- | :--- |
| 原则 1 | 先把核心循环做好玩，再叠 AI；每个版本都能玩、能测、能回滚 |
| 原则 2 | 数值归本地规则，大模型只负责“选”和“说” |
| 原则 3 | 拿不准的功能推迟，不为凑完整加范围；范围吃紧时砍范围，不拖版本 |
| 原则 4 | 一个口径：每个数字、ID、时长全文只定义一次，其余处引用 |
| 原则 5 | 零远端服务、零遥测、Key 零泄露 |

### 0.5 相对 v3.1 删除或改写的内容

| v3.1 内容 | v4.0 处理 | 依据 |
| :--- | :--- | :--- |
| 4 周四里程碑排期 | 删除，按版本号推进，见 `roadmap.md` | V1、V4 |
| 系统钥匙串可选存 Key | 删除，P0 只用文件存储 | T11 |
| 半透明白模热力图 | 改为不透明哑光矮白模 | T4 |
| 精细 RenderDelta | 改为 HudSnapshot + 脏地块快照 + state_seq | T2 |
| 少量原语池拼建筑 | 改为按 visualSpec 预合并几何、按材质桶实例化 | T4 |
| 建筑组数的估算口径 | 冻结为 16 组，清单见 sim-rules §4 | T3 |
| 单 Tick 亚毫秒目标、“1 秒跑完 10 年” | 删除，门禁见 §4.4 | D-T-22 |
| 双平台远程 CI 流水线、首版出 Windows 安装包 | 改为本地命令；首版只出 macOS arm64 包 | V5 |
| 第三项拨款 | 删除，P0 只有电力、供水两项拨款 | D-G-07 |
| 首版 90° 视角旋转、12 个月收支折线图 | 推迟到 0.1.0.0 之后；财政先用月度表格 | G3 |
| 前端提交提案效果参数 | 改为只提交 proposal_id + 选项 | D-T-04 |
| 大模型直接生成提案效果 | 改为只从本地候选模板里选 | G1 |

---

## 1. 总体架构

### 1.1 分层

格城是纯本地单机桌面应用：Tauri 2 壳层 + Rust 模拟内核 `sim-core` 与 AI 网关 `ai-gateway` + Three.js 正交渲染 + React HUD。

```mermaid
flowchart TB
    subgraph FE["WebView 前端（React HUD + Three.js 正交渲染）"]
        HUD["HUD：顶栏 / 建造浮岛 / 右侧抽屉 / 提案卡"]
        R3D["renderer：材质桶 InstancedMesh / 热力白模 / 拾取"]
        BR["SimBridge / AiBridge（唯一调用 invoke 的地方）"]
    end
    subgraph SH["Tauri 2 壳层（Rust）"]
        IPC["IPC 命令与 Channel（ts-rs 类型）"]
        LOOP["模拟线程（单写者，固定步长）"]
        CORE["sim-core（零 IO 确定性内核）"]
        SAVE["SaveRepository（原子落盘）"]
        AIGW["ai-gateway（单飞 / 配额 / 三段解析 / 本地回退）"]
        LOCAL["本机文件：ai-secrets / ai-quota / 日志 / 试玩统计"]
    end
    LLM["用户自配的 OpenAI 兼容大模型"]
    HUD --> BR
    R3D --> BR
    BR -->|invoke| IPC
    IPC --> LOOP --> CORE
    LOOP -->|"快照 + state_seq（100 ms 合批）"| IPC
    IPC -->|"Channel / 热力原始字节"| BR
    LOOP -->|不可变快照| SAVE
    IPC --> AIGW
    AIGW --> LOCAL
    AIGW -.->|"HTTPS，仅认证层带 Key"| LLM
```

### 1.2 红线

1. **零远端服务**：P0 不部署服务端、不做云同步、不做 AI 中转。唯一的外部网络请求是 `ai-gateway` 直连玩家在设置页配置的大模型端点。
2. **零遥测**：不上报任何数据。试玩统计只记在本机，随「导出诊断包」由试玩者手动发回（G8，§11.3）。
3. **Key 零泄露**：API Key 只存在本机密钥文件，只在 HTTP 认证层加入请求头，不进 Prompt、上下文、存档、日志、诊断包；只在设置页输入时经过前端一次，保存后不回传、前端不持久化（T11、D-T-09、D-T-10，§7.5）。
4. **内核纯净**：`sim-core` 不依赖 Tauri、网络、文件系统、异步运行时、系统时钟和浮点决策；建筑表编译期嵌入（T3）。
5. **大模型不决定数值**：提案效果来自本地模板表，模型只在候选模板里选一个并写文案；顾问动作先预览，玩家确认后才变成 SimCommand（G1）。任何 AI 失败都静默回退本地规则（T10）。

### 1.3 线程与数据流

| 执行体 | 职责 | 约束 |
| :--- | :--- | :--- |
| 模拟线程 | 唯一写者：按 `command_seq` 执行指令，按 sim-rules §2 的时钟推进 Tick | 不做 IO；不跨 await；倍速只改每秒步数 |
| 发布任务 | 每 100 ms 合批推送快照（§5.2） | 只读模拟线程交出的快照 |
| IO 任务 | 存档序列化与落盘（§9） | 只接收保存屏障交出的不可变快照（D-T-21） |
| AI 任务 | 每类一个共享任务（§7.4） | 不持有模拟状态，只拿只读的上下文摘要 |
| 前端 | 渲染、输入、HUD | 悬停拾取不调 IPC（§8.5） |

一条玩家操作的路径：前端经 SimBridge 发 SimCommand → 壳层校验器 → 模拟线程按 `command_seq` 执行并写回放流 → 下一次合批推送新的 `state_seq` → 前端按脏地块更新实例。

### 1.4 技术栈与锁版本

| 层 | 选型 | 锁定方式 |
| :--- | :--- | :--- |
| Rust 工具链 | 1.100.1 | `rust-toolchain.toml`；本地检查比对 `rustc --version`（T14） |
| 壳层 | Tauri 2，features 最小化（D-T-19） | Cargo.lock；Tauri CLI 为 pnpm devDependency |
| 内核依赖 | `rand_chacha`（ChaCha8Rng）、`sha2`、`serde` | Cargo.lock；内核禁用 HashMap（§6.2） |
| 类型导出 | ts-rs，单文件 `generated.ts`（T1） | 生成物提交入库 |
| AI 网关 | reqwest（生产构建仅 HTTPS，§7.1）、tokio；测试用 wiremock | Cargo.lock |
| 前端 | React 19、TypeScript、Zustand、Tailwind、Three.js | pnpm-lock.yaml |
| 开发服务器 | Vite，端口 1420，`strictPort: true` | `vite.config.ts` |
| 测试 | cargo test、vitest、Playwright（浏览器模式） | 同上 |
| 日志 | tracing + 滚动文件 | 同上 |

本机先用 Homebrew 装的 Rust 起步，不改系统软件；版本与 `rust-toolchain.toml` 不一致时本地检查直接失败（§4.1 第 2 步）。本机是否迁移到 rustup，等建远程仓库、CI 用 rustup 时再定（D-V-18）。

---

## 2. 仓库结构与分工

### 2.1 目录

Cargo workspace + pnpm workspace 的单仓结构，沿用 v3.1 的目录划分，新增项标「新」。

```text
仓库根/
├── VERSION                          # 新：四段版本号唯一来源（V2，§3）
├── rust-toolchain.toml              # 新：钉 Rust 1.100.1（T14）
├── Cargo.toml                       # workspace；三段号由 version.mjs 写入
├── package.json                     # 根 scripts：check / check:full / check:release
├── pnpm-workspace.yaml
├── docs/
│   ├── final-plan.md                # 终版方案总览，供老板审阅（产品经理）
│   ├── product-plan.md              # 产品范围与 P0 验收（产品经理）
│   ├── sim-rules.md                 # 数值规则唯一定义处（产品 + 后端）
│   ├── tech-architecture.md         # 本文（架构师）
│   ├── roadmap.md                   # 版本路线与逐版验收（产品经理）
│   ├── decisions.md                 # 决策记录（冻结后改动的唯一入口）
│   ├── CHANGELOG.md                 # 新：每版一行摘要，release-note.mjs 插在顶部
│   ├── iterations/                  # 新：每版一份迭代记录
│   │   ├── TEMPLATE.md
│   │   └── v<A.B.C.D>.md
│   └── archive/                     # 旧版文档，只读
├── crates/                          # 后端工程师负责
│   ├── sim-protocol/                # SimCommand、快照、存档结构、AI 协议；ts-rs 导出
│   ├── sim-core/                    # 零 IO 确定性内核；编译期嵌入 game-data（T3）
│   └── ai-gateway/                  # OpenAI 兼容客户端、单飞、配额、三段解析、本地回退
├── tools/
│   └── sim-cli/                     # 新：跑批工具，与桌面端共用 sim-core 和指令校验器（§6.4）
├── packages/
│   ├── shared-protocol/             # 架构师维护
│   │   └── src/generated.ts         # ts-rs 单文件导出，提交入库（T1）
│   ├── game-data/                   # 产品与后端协同
│   │   ├── buildings.json           # 16 组建筑（sim-rules §4）+ visualSpec
│   │   ├── buzz_templates.json      # 新：舆情热搜模板（sim-rules §10.2）
│   │   ├── proposal_templates.json  # 新：12 个提案模板（sim-rules §10.1）
│   │   ├── advisor_rules.json       # 新：20 条顾问规则（sim-rules §10.3）
│   │   └── rules_profile.json       # 新：早期临时规则开关（sim-rules §13）
│   └── renderer/                    # 前端：Three.js 正交渲染、热力白模、拾取
├── apps/
│   └── desktop/
│       ├── package.json             # 三段号由 version.mjs 写入
│       ├── src/                     # 前端：React HUD、抽屉、提案卡、设置页、Bridge 实现
│       └── src-tauri/               # 后端 + 运维：壳层、模拟线程、存档、密钥与配额文件、日志
│           └── tauri.conf.json      # 三段号由 version.mjs 写入；应用 ID app.gecheng.desktop
├── tests/
│   ├── e2e/                         # Playwright 浏览器模式（?e2e=1 + MockSimBridge）
│   ├── fixtures/                    # fullbuild.simsave、存档损坏样本、诊断包与日志样本
│   └── golden/                      # s6.json 黄金轨迹（S6）与数值金线（S8），sim-rules §14
├── scripts/                         # 运维工程师负责
│   ├── version.mjs                  # 新：版本号读写与一致性校验（§3.2）
│   ├── release-note.mjs             # 新：生成迭代记录自动部分与 CHANGELOG 摘要（§3.4）
│   └── check.mjs                    # 新：一键本地检查（§4）
└── artifacts/                       # 本地产物，不入库（.gitignore）
    └── check/<VERSION>/report.md    # 每次检查的报告（§4.2）
```

- 不设 `.github/workflows/`：远程仓库与远程 CI 待老板拍板（V5，§12）。
- 不列云同步契约文档：推迟到 P1-1（D-T-26，§9.1）。
- `artifacts/` 不入库；迭代记录摘录 `report.md` 的结论，并附该文件的 SHA-256。

### 2.2 分工

| 角色 | 负责范围 | 守住的底线 |
| :--- | :--- | :--- |
| 架构师 | `sim-protocol` 与 `generated.ts`、Bridge 接口、AI 白名单与裁决表、存档 Envelope；每版“确认接口”一步 | 类型零漂移（§5.1）；内核零 IO；Key 零入档 |
| 后端工程师 | `sim-core`、`ai-gateway`、`src-tauri`、`tools/sim-cli` | 确定性与状态哈希（§6）；单 Tick 门禁（§4.4）；存档提交协议（§9）；网关契约用例（§10.3） |
| 前端工程师 | `packages/renderer`、`apps/desktop/src` | DrawCall ≤ 25（§8.1）；键位与 HUD 布局（§8.4）；悬停零 IPC（§8.5）；只经 Bridge 调用（§5） |
| 测试工程师 | cargo test 用例、Playwright、真包冒烟、门禁报告 | 三档门禁按档位跑全（§4.3）；断网用例必做（T12）；FPS 口径（§10.5） |
| 运维工程师 | `scripts/`、打包、迭代记录生成、诊断包 | `version.mjs --check` 与报告落盘（§3.2）；包体积与内存（§11.4）；Key 全文扫描 |
| 产品经理 | `product-plan.md`、`sim-rules.md`、`roadmap.md`、`game-data` 数值与文案 | 每版范围与验收；模板参数在 sim-rules §9.1 范围内 |

每版的固定流程见 §3.5（V4）。

## 3. 版本号与版本脚本

### 3.1 四段版本号（V1）

| 档位 | 改法 | 例 |
| :--- | :--- | :--- |
| 首版 | 0.0.0.1 | — |
| 小功能、修复、热修 | D + 1 | 0.0.0.3 → 0.0.0.4 |
| 稍大功能 | C + 1，D 归零 | 0.0.0.4 → 0.0.1.0 |
| 大版本 | B + 1，C、D 归零 | 0.0.14.2 → 0.1.0.0 |
| 正式公开发布 | A 升到 1，由老板定 | 1.0.0.0（§12） |

- 档位怎么判定见 `roadmap.md` §1（D-V-01）。动某一位时后面的位全部归零，末位按功能大小进位，不是满 10 进位，0.0.0.10 合法（D-V-02）。
- Git tag 一律写 `v<A.B.C.D>`，例如 `v0.0.0.1`。tag 打上后不移动、不删除。

### 3.2 唯一来源、工程三段号与 `version.mjs`

**唯一来源**：根目录 `VERSION` 文件，内容是一行四段号加换行，例如 `0.0.0.1`。格式要求每段是不带前导零的十进制整数（0 本身除外）。其他文件里的版本号都由脚本写入，不手改（V2）。

**工程三段号**：Cargo、npm、Tauri 只认三段号，按下式映射：

```
工程三段号 = A.B.(C × 1000 + D)          校验：C ≤ 64，D ≤ 999
反解：C = PATCH div 1000，D = PATCH mod 1000
```

C ≤ 64、D ≤ 999 保证 PATCH ≤ 64,999，不超过 Windows 安装包版本字段的上限 65535。映射例：

| 四段号 | 工程三段号 |
| :--- | :--- |
| 0.0.0.1 | 0.0.1 |
| 0.0.0.10 | 0.0.10 |
| 0.0.1.0 | 0.0.1000 |
| 0.0.14.2 | 0.0.14002 |
| 0.1.0.0 | 0.1.0 |

三段号只是映射，不能按 SemVer 范围解读：仓内 crate 之间的依赖只写 `path`（或 `version = "=x.y.z"` 精确匹配），禁止用 caret 等范围去匹配本仓版本号；npm 侧仓内包用 `workspace:*`（D-T-17）。Windows MSI 的升级判定只看前三段、第 4 段如何处理等问题，等老板同意 Windows 构建时用打包探针实测再定（D-V-11），现在不处理。

**`scripts/version.mjs`**（零依赖，只用 Node 内置模块）：

| 子命令 | 行为 |
| :--- | :--- |
| `show` | 打印四段号、工程三段号、对应 tag 名 |
| `bump d` / `bump c` / `bump b` | 按 §3.1 进位并清零后面的位；写回 `VERSION` 和下表四处三段号；进位后超出 C ≤ 64 或 D ≤ 999 时报错退出，不写任何文件 |
| `set <A.B.C.D>` | 校验格式与上限后写入，用于 A 位变更（老板定）或回到指定号 |
| `--check` | 只读校验，任一项失败即非零退出 |

A 位没有 `bump` 子命令，只能在老板拍板后用 `set` 改。

`--check` 的校验项：

1. `VERSION` 格式合法，C ≤ 64、D ≤ 999。
2. 以下四处的三段号都等于 `VERSION` 映射出的三段号：Cargo workspace（根 `Cargo.toml` 的 `[workspace.package] version`，各 crate 用 `version.workspace = true`）、根 `package.json`、`apps/desktop/package.json`、`apps/desktop/src-tauri/tauri.conf.json`。
3. 若 HEAD 上已有 tag，该 tag 必须等于 `v<VERSION>`。
4. 仓内依赖没有用范围匹配本仓版本号（D-T-17）。

手改任一工程文件的版本号都会被第 2 项拦下。`--check` 的结果（每项通过 / 失败、读到的值）写入 `artifacts/check/<VERSION>/version-check.txt`，并汇总进 `report.md`，作为迭代记录的证据（D-T-17）。

### 3.3 构建注入

- 构建时从 `VERSION` 读四段号，注入名为 `SIMCITY_DISPLAY_VERSION` 的内部常量：Rust 侧由 `src-tauri` 的 `build.rs` 写入编译期环境变量，前端由 Vite `define` 注入（V2）。这是内部标识，不对外显示；对外显示的是它的值，例如 `v0.0.0.1`。
- 顶栏、关于页、日志头和诊断包显示的都是四段号。界面上不出现工程三段号。
- 另注入内部常量 `SIMCITY_SEMVER`（工程三段号），只写进日志头和诊断包，方便对照安装包元数据（D-T-44）。
- 存档的 `schemaVersion` 与展示版本号相互独立（§9.1）。

### 3.4 `scripts/release-note.mjs`

用法：`node scripts/release-note.mjs --tier <首版|小|稍大|大|热修|回滚> --summary "<一句话>"`，在门禁通过后、打 tag 前运行。

1. 找到上一个 `v*` 四段号 tag（首版没有上一个 tag 时从首个提交算起），采集 `git log --oneline <上一 tag>..HEAD` 与 `git diff --stat <上一 tag>..HEAD` 的原始输出。
2. 按 `docs/iterations/TEMPLATE.md` 生成 `docs/iterations/v<VERSION>.md`，填好标「自动」的部分：版本号与三段号、日期、档位、上一版本、commit、改动文件统计原文、提交记录原文；在「测试与门禁结果」里写入 `artifacts/check/<VERSION>/report.md` 的路径与 SHA-256。文件已存在时（产品已先写好本版范围与验收），以它为底稿，只填其中仍保持模板原样的上述自动占位符，不动其余内容；这些占位符都已填过时才报错退出，不改文件（D-V-21）。
3. 在 `docs/CHANGELOG.md` 的插入标记下方加一条摘要，格式按该文件头部的说明（版本、日期、档位、一句话、迭代记录链接）。
4. 人工补写其余部分：做了哪些事、测试与门禁结果、遗留问题、各角色签收。缺「测试与门禁结果」不放行（D-V-04）。

### 3.5 每版流程（V4）

| 步骤 | 负责 | 产出 |
| :--- | :--- | :--- |
| 1. 写本版范围与验收 | 产品经理 | `roadmap.md` 本版条目 |
| 2. 确认接口 | 架构师 | 协议改动清单；涉及冻结内容时先补 `decisions.md`；在架构分支 `dev/<版本号>-arch` 上（不在 main 上）按本版档位执行 `version.mjs bump` 定号（D-V-22） |
| 3. 实现 | 后端、前端 | 代码与测试；从架构分支切出各自的分支，不再改版本号（D-V-22） |
| 4. 过门禁 | 测试工程师 | 按档位跑 §4.3 的命令，`report.md` |
| 5. 打包并生成迭代记录 | 运维工程师 | 安装包；`release-note.mjs` 生成记录，各角色补人工部分；`pnpm check --release-note` 通过后打 tag（§4.1） |
| 6. 验收后发老板 | Mira Bot | 手动发安装包（V5） |

- 热修也占一个末位版本（D + 1），也写一份迭代记录。
- 回滚同样发一个新版本（用 `git revert` 生成新提交），不改历史、不移动或删除旧 tag。
- 建远程仓库之前，“CI 全绿”指 §4 的本地命令全绿（V5）。
- 上一版打好 tag 之前，下一版的任何改动都不进 main；合入下一版前，先确认 main 上已有上一版的 tag（D-V-22）。

## 4. 一键本地检查与三档门禁

### 4.1 `pnpm check`

`pnpm check` 等于 `node scripts/check.mjs`，按下表顺序执行。失败即停，后面的步骤在报告里记为“未运行（前序失败）”，整条命令非零退出。

| # | 步骤 | 命令或内容 |
| ---: | :--- | :--- |
| 1 | 版本一致性 | `node scripts/version.mjs --check`（§3.2） |
| 2 | 工具链 | `rustc --version` 必须等于 `rust-toolchain.toml` 钉的 1.100.1（T14） |
| 3 | 格式 | `cargo fmt --all --check` |
| 4 | 静态检查 | `cargo clippy --workspace --all-targets -- -D warnings`（T13） |
| 5 | Rust 测试 | `cargo test --workspace`，含 wiremock 网关契约用例（§10.3）、同种子短程回放与内存序列化往返（§6.2），以及 0.0.14.1 起的数值金线 S8（sim-rules §14） |
| 6 | 类型导出无差异 | 重新生成 `generated.ts`，`git diff --exit-code` 该文件（T1） |
| 7 | game-data 自检 | 16 组建筑字段完整；提案模板参数都在 sim-rules §9.1 范围内；`rules_profile.json` 里当前 `VERSION` 已达到移除版本的临时规则必须已关闭（sim-rules §13） |
| 8 | 前端类型 | `pnpm typecheck` |
| 9 | 前端单测 | `pnpm vitest run` |
| 10 | 浏览器冒烟 | Playwright，页面带 `?e2e=1`，接 MockSimBridge（§10.2） |
| 11 | Key 全文扫描 | 0 命中才通过，范围与规则见下 |

**clippy 放过规则**：确需放过的告警写 `#[allow(<lint>, reason = "<原因>")]`。workspace 开启 `clippy::allow_attributes_without_reason`，不写原因的 `#[allow]` 在第 4 步直接失败（T13）。

**Key 全文扫描**（T11）：

- 范围：仓库全部受版本管理的文件，以及测试生成的存档夹具、诊断包夹具、日志夹具。
- 规则：通用模式（`sk-` 开头的长串、`Bearer` 后跟令牌、`Authorization` 头、JSON 里的 `api_key` / `apiKey` 字段）；测试产物另外扫描测试专用的“金丝雀 Key”。金丝雀 Key 是一串假 Key，测试里把它配置进网关，再断言它不出现在任何产物里；扫描时只排除定义它的那个测试文件。

**跳过规则**：某一步要检查的对象在仓库里还不存在时（例如还没有 `tests/e2e/`），该步记为“跳过（本版未涉及）”。对象一旦存在就不能跳过。不允许为了让某步“通过”而提交空测试。

**发版前核对**（D-V-04 的机械化）：`pnpm check --release-note` 在打 tag 前运行，不重跑测试，只核对以下各项，任一不满足即失败：

1. `version.mjs --check` 通过。
2. `artifacts/check/<VERSION>/report.md` 存在，总结果为通过，运行时工作区没有未提交改动，所跑档位不低于本版档位要求（§4.3）。
3. 报告记录的 commit 是 HEAD 或其祖先，且此后的提交只改了 `docs/`（迭代记录与 CHANGELOG），代码在门禁之后没有变过。
4. `docs/iterations/v<VERSION>.md` 存在，「测试与门禁结果」一节已填写：不再含模板占位符，检查项表至少有一行实际结果；记录里的报告 SHA-256 与文件一致。
5. `docs/CHANGELOG.md` 已有本版摘要。
6. **浏览器验收前置**（人工项，D-T-48）：打包前先跑 `pnpm dev:browser`，按 `docs/browser-acceptance.md` 的验收步骤 1–7 在浏览器里对真内核（`?backend=http`）完整点一遍并留结果（截图或记录写进本版迭代记录），同时真内核模板用例 3 条通过（`SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test tests/e2e/specs/browser-http.spec.ts`）。此项未做，视为发版前核对不通过——门禁全绿替代不了有人在真实界面上点过一遍（v0.0.0.4 装好包点不动的教训）。浏览器验收只证明核心循环可玩；真包冒烟仍在打包后真机执行（release 档全清单 §10.1），两道都要。

### 4.2 检查报告

每次运行都写 `artifacts/check/<VERSION>/report.md`，迭代记录引用它（D-V-04）：

- 头部：四段号、git commit、工作区是否有未提交改动、`rustc` 与 Node 版本、操作系统与机型、运行的档位命令、开始时间。
- 每步一行：命令、结果（通过 / 失败 / 跳过 / 未运行）、用例通过数与失败数、耗时。
- 产物哈希：`generated.ts`、`version-check.txt` 的 SHA-256；每版都出安装包（D-V-15），报告都含安装包文件名、大小、SHA-256。
- 跑批与性能数值：本次实测的单 Tick 平均 / 最坏耗时、10 年跑批用时等，原样写入，不四舍五入成“达标”。

### 4.3 三档门禁（D-V-03）

门禁只有一条命令 `pnpm check`（V5）。它比较 `VERSION` 与上一个四段号 tag，自动决定跑哪一档（D-T-45）：只有 D 变了跑基础档；C 变了加 full 档；B 变了再加 release 档。`pnpm check:full`、`pnpm check:release` 只是强制加严的别名，用于提前自查。

| 档位 | 自动触发 | 内容 |
| :--- | :--- | :--- |
| 基础档 | 首版、小版本（D + 1）、热修、回滚 | §4.1 全部步骤 |
| full 档 | 稍大版本（C + 1） | 基础档 + 10 年确定性回归与黄金轨迹（sim-rules S6、D-T-41）+ 已上线的跑批场景（S1–S5）+ 存档损坏 fuzz 冒烟（截断、位翻转、校验篡改、版本超前，§9.5）+ 单 Tick 耗时基线（§4.4） |
| release 档 | 大版本（B + 1） | full 档 + 50 年长跑（S7）+ 真包冒烟全清单（§10.1）+ FPS（§10.5）、内存与包体积（§11.4）实测 + 存档、诊断包、日志三处 Key 扫描（用真包运行产生的文件） |

- 跑批的运行时机以 `sim-rules.md` §14 为准：每个场景的首跑版本按该版验收执行，命令与结果写进该版迭代记录；之后 S1–S6 只随 full 档（稍大及以上版本）运行；S8 写成 cargo 测试，0.0.14.1 起每版运行；S7 只在 release 档运行。
- 还没到首跑版本的场景记为“跳过（本版未涉及）”；S1、S2 在达标版本 0.0.14.1 之前只记录结果，不判失败（sim-rules §14）。
- 老板建远程仓库之前，“CI 全绿”指本节命令全绿（V5）。

### 4.4 单 Tick 耗时门禁（D-T-22）

| 指标 | 门禁 | 口径 |
| :--- | :--- | :--- |
| 单 Tick 平均耗时 | ≤ 2 ms | release 构建，本机 M4 |
| 单 Tick 最坏耗时 | ≤ 8 ms | 同上，含日结、月结所在的 Tick |
| 10 年跑批用时 | ≤ 10 秒（v0.0.1.0 冻结，D-T-49） | `sim-cli run --seed 1 --script opening_standard --months 120` 进程墙钟（release、本机）；门禁实现见 `scripts/check.mjs` full 档 F4 |

测量方法：`sim-cli` 在 release 构建下从 `tests/fixtures/fullbuild.simsave`（§10.5）续跑 1 个游戏年（sim-rules C4），逐 Tick 记墙钟耗时，取平均值和最大值写进报告。该夹具可用之前（需要存档与 AI 建筑）改用 `opening_standard` 跑批测量，并在报告里注明所用场景。v0.0.1.0 起单 Tick 测量改用 `sim-cli bench --seed 1 --script opening_standard --ticks 3600` 子命令（stdout 打 `avg_tick_us` / `max_tick_us`，门禁实现见 `scripts/check.mjs` full 档 F3）。

## 5. 协议与 IPC

前端只通过 `SimBridge` / `AiBridge` 两个同构接口与壳层通信。业务组件和渲染器禁止直接调用 Tauri `invoke`；生产实现是 `TauriSimBridge` / `TauriAiBridge`，测试实现是 MockSimBridge（D-T-16，§10.2）。

### 5.1 整数与类型导出

- **唯一来源**：全部跨 IPC 的结构定义在 `crates/sim-protocol`，用 ts-rs 单文件导出到 `packages/shared-protocol/src/generated.ts` 并提交入库。`pnpm check` 第 6 步重新生成后不得有差异（T1）。
- **字段命名**：IPC 字段沿用 Rust 的 snake_case，不做改名，文档、Rust、TS 用同一个名字。枚举用带 `type` 标签的联合类型。
- **i64 / u64**：跨 IPC 的 64 位整数一律标 `#[ts(type = "number")]`（T1）。
- **运行时边界检查**（D-T-02）：壳层序列化前检查所有跨 IPC 整数都在 ±(2^53−1) 内，超界时该次调用返回错误并记日志，不截断、不回绕；前端 Bridge 对收到的数用 `Number.isSafeInteger` 复核。前端发来的整数在壳层反序列化时同样校验。
- **超界 ID 用字符串**（D-T-02）：一个 ID 字段的取值可能超出 ±(2^53−1) 时，该字段在协议里定义为十进制字符串，类型在设计时定死，不在运行时切换。单调计数器型 ID（`building_id`、`command_id`、`proposal_id`、`draft_id`）用 number 加边界检查；`cityId` 是 UUID 字符串；PRNG 种子与状态哈希只以十六进制字符串出现在诊断与测试输出里。
- **货币**：内核与 IPC 一律用“分”（D-T-01，细则见 sim-rules §1）。前端按 sim-rules §1.1 换算成元显示，不做任何结算；建造虚影上的费用只是按数值表估算的预览，实际扣款以 CommandResult 为准。

### 5.2 状态同步

P0 不做精细的渲染增量，状态同步只有三样东西：HudSnapshot、脏地块快照、`state_seq`（T2）。

**状态帧**：模拟线程把每个 Tick 或每条指令产生的变化交给发布任务，发布任务每 100 ms 合批一次，经 Tauri Channel 推送一帧 `StateFrame`：

| 字段 | 内容 |
| :--- | :--- |
| `city_epoch` | 当前城市运行时纪元（§7.3） |
| `state_seq` | 本帧序号，同一 `city_epoch` 内每帧 +1 |
| `hud` | HudSnapshot：日期、倍速、国库、上月净收支、人口、综合满意度、RCI 需求、水电总产能与总需求、预警、里程碑、提案徽标计数、AI 状态（大模型 / 本地规则） |
| `dirty_tiles` | 自上一帧以来变化过的地块快照，按下标行主序排列 |
| `overlay_rev` | 热力层版本号，日结或水电重算后 +1 |

地块快照字段：下标、地形、占用类型与 `def_id`、等级、`building_id`、是否锚点（T5）、道路掩码（§8.3）、状态位（施工中、缺电、缺水、停摆、荒废）、朝向。

**失步与全量**：前端记住最后应用的 `(city_epoch, state_seq)`。收到的帧满足以下任一条件即视为失步，调用 `sim_get_full_snapshot` 拉全量快照（全部 4096 格 + HUD + 当前 `state_seq`），之后只应用序号更大的帧：

1. `state_seq` 不等于上一帧 + 1；
2. `city_epoch` 变了（跨 epoch 必须拉全量，D-T-03）；
3. 前端刚启动、刚新建或刚读档。

**热力层**：只在玩家打开某张热力图时拉取，`overlay_rev` 变化时重拉。命令 `sim_get_overlay(layer)` 用 `tauri::ipc::Response` 直接返回原始字节，不走 JSON 数组（T2）：前 12 字节为头（`city_epoch` u32 小端 + `state_seq` u64 小端），后接 4096 字节编码值，按下标行主序排列，编码见 §8.2。`city_epoch` 与当前不符的响应直接丢弃。

### 5.3 SimCommand

所有改变模拟状态的操作都是 SimCommand。单写线程给每条指令分配 `command_seq`，按序执行并写入回放流（记录所在 Tick 与指令全文）；暂停时照常执行（sim-rules §2）。`command_id` 就是这个 `command_seq`。

**玩家指令**（前端可以提交）：

| 指令 | 参数 | 说明 |
| :--- | :--- | :--- |
| `PlaceRoadPath` | 起点、终点、折弯方向 | L 型铺路，Tab 翻转折弯（§8.4）；批量规则见下 |
| `PlacePowerLinePath` | 同上 | 高压线，规则与 `PlaceRoadPath` 相同 |
| `PlaceZoneRect` | 区划类型 R / C / I、矩形 | 矩形涂刷区划 |
| `BulldozeRect` | 矩形 | 框选拆除；返还规则见 sim-rules §4 补充规则 2 |
| `PlaceBuilding` | `def_id`、锚点、朝向 | 单体建筑；2×2 以左上角 `(min_x, min_y)` 为唯一锚点（T5） |
| `SetTaxRates` | `r` / `c` / `i`，均可选 | 只带要改的项 |
| `SetBudget` | `power` / `water`，均可选 | P0 只有这两项拨款 |
| `AcceptEmergencyAid` | — | 接受紧急援助（sim-rules §7.5） |

**内部指令**（只由壳层生成，前端提交会被拒绝）：

| 指令 | 来源 |
| :--- | :--- |
| `ResolveProposal { proposal_id, result, arrived_tick, template_id, template_version, effects }` | `result` 为 A / B / 搁置；`arrived_tick` 是提案到达的 Tick，内核据此写 `last_proposal_tick`（D-G-35）。玩家选 A / B 后由壳层转换；提案到达后满 sim-rules G-T5 与 R8 仍未表决时，壳层自动生成 `result = 搁置`、`effects` 为空的同一条指令（sim-rules §9.4、§9.6）。同一时间最多 1 份未决提案（sim-rules §9.5） |
| `ApplyAdvisorDraft { draft_id, actions }` | 玩家确认顾问草案后由壳层转换；`actions` 只含 `SetTaxRates` / `SetBudget` 补丁 |

**提案与草案的提交链路**（D-T-04）：

1. 前端只提交 `proposal_id + option`（A / B）或 `draft_id`，不提交任何效果参数。
2. 壳层查本机 pending 登记表，重验：`city_epoch` 与当前一致（§7.3）；未过有效期（提案见 sim-rules G-T5，草案见 G-T4）；该 ID 未被消费过（一次性消费，G5）。
3. 壳层按登记表里的模板生成带确定效果与模板版本的内部指令，写入回放流。
4. 内核再验一次：提案效果在 sim-rules §9.1 范围内，`proposal_id` 不在 `ai_proposal_history` 里；草案的税率、拨款在 sim-rules §1.1 的范围内。
5. 整条成功才提交；任何一步失败都不改状态，返回结构化原因。提交成功后内核把这次结果记入 `ai_proposal_history`（每条：`proposal_id`、`template_id`、结果 A / B / 搁置、到达 Tick、处理 Tick，sim-rules §9.4），壳层从登记表删除该项。

自动搁置走同一条链路的第 3–5 步：同样一次性消费、写回放流、记入 `ai_proposal_history`，只是没有效果。前端的「稍后再议」只收起卡片、徽标保留，不提交任何指令。回放时直接重放内部指令，不依赖登记表和大模型。

**批量指令规则**（`PlaceRoadPath`、`PlacePowerLinePath`、`PlaceZoneRect`、`BulldozeRect`，T6、D-T-05）：

1. 展开后最多 4096 格，超出整条拒绝（`TooManyTiles`）。
2. 去重，按下标行主序规范排序，结果与拖拽方向无关。
3. 冲突格（越界、地形不可建、已占用、未解锁等）跳过，记入 `rejected_tiles` 并附原因。
4. 剩余合法格先算总价；资金不足整条拒绝，不扣任何费用；国库 ≤ 0 时付费建造一律拒绝（sim-rules §7.5）。
5. 一次校验、一次扣款、原子生效。
6. 拆除 2×2 建筑按 `building_id` 去重，只拆一次、只退一次。

**CommandResult**：`command_id`、`state_seq`（生效后的帧序号）、`accepted_tiles`、`rejected_tiles`（下标 + 原因）、`total_cost`（净额，分；拆除返还为负数）。拒绝原因是枚举，前端据此显示“资金不足（还差 ¥X）”等提示，不自己推算。

**不属于 SimCommand 的操作**：倍速与暂停（不影响确定性，不进回放流）、`HighlightTile`（只飞镜和画框，不改状态，§7.2）、推土机轻确认（前端交互，§8.4）。

### 5.4 IPC 命令清单

| 命令 / 通道 | 方向 | 用途 |
| :--- | :--- | :--- |
| `sim_dispatch(cmd)` | 前端 → 壳层 | 提交玩家指令，返回 CommandResult |
| `sim_set_speed(speed)` | 前端 → 壳层 | 暂停 / 1x / 2x / 4x |
| `sim_get_full_snapshot()` | 前端 → 壳层 | 失步或启动时拉全量 |
| `sim_get_overlay(layer)` | 前端 → 壳层 | 热力层原始字节 |
| `sim_state`（Channel） | 壳层 → 前端 | 100 ms 合批的状态帧 |
| `city_new` / `save_write` / `save_list` / `save_load` | 前端 → 壳层 | 新建与存读档（§9） |
| `proposal_resolve(proposal_id, option)` | 前端 → 壳层 | 提案表决（D-T-04） |
| `advisor_apply_draft(draft_id)` | 前端 → 壳层 | 确认顾问草案（D-T-04） |
| `ai_ask_advisor(question)` | 前端 → 壳层 | 顾问提问（§7） |
| `ai_events`（Channel） | 壳层 → 前端 | 舆情、提案到达、AI 状态变化 |
| `ai_get_config` / `ai_set_config` / `ai_clear_key` / `ai_test_connection` | 前端 → 壳层 | 设置页（§7.5） |
| `diag_export()` | 前端 → 壳层 | 导出诊断包（§11.3） |

## 6. 模拟内核

`crates/sim-core` 是纯函数式的状态机：输入当前状态与本 Tick 的指令，输出新状态与变化集。全部规则在 `sim-rules.md`，本章只写实现约束。

### 6.1 时钟实现

- 游戏与 AI 的时间量只看 sim-rules §2 的时钟表（G6），本文不另设；纯工程时长（状态合批 100 ms、FPS 采样 60 秒、日志保留 7 天）列在 §0.3。
- **固定步长**：壳层的模拟线程用单调时钟按 sim-rules C1 和当前倍速决定每秒执行几个 Tick。内核只认 Tick 编号，不读任何时钟。落后太多时丢弃积压、不追赶；这只影响实时节奏，不影响确定性。
- **暂停**：不执行 Tick，照常执行指令并发布状态（sim-rules §2）。
- **按实际运行 Tick 计税**：税与维护费在每个实际运行的 Tick 末尾累加，月结在 K2 统一结算（sim-rules §7.2、§7.3）。暂停期间没有 Tick，自然不计（G6）。
- **单个 Tick 的执行顺序**：
  1. 水电重算（K3，只在上一 Tick 留下脏标记时做）；
  2. 按 `command_seq` 执行本 Tick 收到的指令；
  3. 本 Tick 的计税累加；
  4. 日结（K1）；
  5. 月结（K2，在 K1 之后）。
- **真实时间量**（R1–R9）由壳层用单调时钟计量，不进入内核，也不进入状态哈希；其中 R8 只计运行时间（暂停期间不计），R6 按单调时钟计、城市没有变化时跳过。自动存档按 R6 计时，见 §9.3。

### 6.2 确定性

| 约束 | 落实方式 |
| :--- | :--- |
| 唯一随机源 ChaCha8Rng，状态入档（T9） | `seed`、`stream`、`word_pos` 进存档和状态哈希；抽取点只有 sim-rules §1.4 规定的一处 |
| 禁用 HashMap（T9） | `sim-core` 的 `clippy.toml` 用 `disallowed-types` 禁 `HashMap` / `HashSet`；用 `BTreeMap`、定长数组或按地块下标索引的 `Vec` |
| 决策路径无浮点（sim-rules §1.2） | `sim-core` 开启 `clippy::float_arithmetic` 并视为错误 |
| 整数口径（D-T-01） | 货币用分，乘法中间量 i128，checked 运算溢出返回错误；除法一律 Euclid |
| 指令稳定排序（T9） | 按 `command_seq` 执行；批量指令内部按 §5.3 规范排序 |
| 遍历顺序 | 按 sim-rules §1.3（行主序、N E S W、`built_seq`） |
| 零 IO | 不依赖 Tauri、网络、文件系统、异步运行时、系统时钟；`#![forbid(unsafe_code)]` |
| 数据嵌入（T3） | `buildings.json` 等数值表由 `include_str!` 编译期嵌入，启动时解析一次，运行时零 IO；`gameDataHash` = 模拟用数据（建筑表中 `visualSpec` 以外的字段、模板表、`rules_profile`）规范编码后的 SHA-256，写进存档头（§9.1）；只改外观不改变它（D-T-36） |

**回放**：回放流按 Tick 记录全部 SimCommand（含 §5.3 的内部指令），在内存中维护；测试和 `sim-cli` 可以把它导出成回放文件。P0 存档保存完整状态，不带回放流。

**确定性门禁**：同种子同指令跑两次，状态哈希逐 Tick 一致（`pnpm check` 第 5 步）；10 年回放 100% 一致（S6），50 年长跑同理（S7）。

**内存序列化往返**（D-T-29）：从 0.0.0.1 起，`cargo test` 对状态做内存里的序列化往返（序列化 → 反序列化 → 状态哈希与原状态一致）。这样存档结构从第一版起就受测试约束；写磁盘的存档在 0.0.6.0 上线（§9）。

### 6.3 状态哈希

`compute_state_hash()` = 对“规则版本 + 状态”的规范编码做 SHA-256（D-T-13）。

- **规范编码**：定宽小端整数；集合先写长度再写元素；枚举写固定判别值；不用 JSON（避免字段顺序和格式差异）。最前面写 `engineRulesVersion`。
- **覆盖**：所有影响未来模拟的状态，包括 tick；PRNG 的 seed、stream、word_pos；国库；税率；拨款；全部地块与建筑及其计数器；`built_seq` 与 `next_entity_id`；税收累加器余数；生效中的政策与到期 Tick；已消费的 `proposal_id`（即 `ai_proposal_history` 的全部记录）；`proposal_seq`；`last_proposal_tick`；里程碑位掩码。地块与建筑按 (y, x) 行主序编码，建筑取锚点坐标。
- **排除**：保存时间 `updated_at`、压缩方式等编码差异、密钥、配额、渲染用的 `state_seq`、`city_epoch`。
- **用途**：确定性测试、存读档往返测试（保存前与读档后哈希相等）、`sim-cli` 输出。状态哈希不用于检测存档损坏，那是 checksum 的事（§9.1）。

### 6.4 sim-cli

`tools/sim-cli` 是命令行跑批工具，与桌面端共用同一个 `sim-core` 和同一个指令校验器（校验器放在 `sim-core` 里），不另写一套规则（T8、D-T-18）。

| 子命令 | 用途 |
| :--- | :--- |
| `run --seed <n> --script <名> --months <n> [--from <存档>] [--out <csv>] [--save-out <存档>]` | 按脚本跑批，输出逐月 CSV 与最终状态哈希；`--save-out` 把最终状态写成存档（用于生成测试夹具，§10.5） |
| `bench --from <存档> --months <n>` | release 构建下测单 Tick 耗时（§4.4） |

- 脚本放在 `tools/sim-cli/scripts/<名>.json`，内容是“Tick + 玩家指令”序列，场景名与 sim-rules §14 一致（如 `opening_standard`）。
- CSV 列定义见 sim-rules §14。尚未实现的字段输出空值，不填 0（D-T-18）。
- 出现 panic、负人口或溢出时非零退出，供门禁判定（S6）。

## 7. AI 网关

`crates/ai-gateway` 在 Rust 侧发请求，避开 WebView 跨域限制。Key 只在设置页输入时经过前端一次，保存后任何接口都不回传，前端不持久化、不记录（D-T-10）。网关不持有模拟状态，只拿只读的 `CityAiContext`；任何失败都静默回退本地规则（sim-rules §10），界面只在角落显示“本地规则模式”和原因（T10、D-T-42，见 §7.4）。

### 7.1 请求

- **协议**：OpenAI Chat Completions 兼容接口 `POST {base_url}/chat/completions`。设置页预置 DeepSeek、通义千问、火山方舟 / 豆包、Gemini（OpenAI 兼容端点）和自定义端点，默认模型名可改。
- **请求参数**（D-T-28）：请求体只有 `model`、`messages`、`temperature`、`max_tokens` 四个字段，`max_tokens` 取 sim-rules B3。只对已确认支持的预置模板额外带 `response_format: {"type": "json_object"}`，自定义端点不带。系统提示词必须含“JSON”字样。不用 SSE 流式；响应体一次读完，读取过程同时受 32 KiB 上限（§7.2）和总时限约束。
- **三类远端调用**：

| 类别 | 触发 | 总时限 | 输出上限 |
| :--- | :--- | :--- | :--- |
| 顾问 | 玩家主动提问 | sim-rules R1 | sim-rules B3 |
| 舆情 / 提案 | 壳层调度器按 sim-rules §9.5（提案）、§9.7（热搜）触发 | sim-rules R2 | sim-rules B3 |
| 测试连接 | 设置页按钮 | 同顾问（sim-rules R1） | 同顾问（sim-rules B3） |

- **总时限是硬封顶**：从开始准备请求算起，连接、等待、解析、重试全部计入，到点即取消并回退本地（T10）。sim-rules R7 只是体验目标，不作门禁。
- **上下文**：只发 `CityAiContext` 摘要，大小受 sim-rules B2 约束，不发整张网格。字段：城市名、日期、国库、上月净收支、人口、失业率、综合满意度与 5 项分值、RCI 需求、水电产能与需求、AI 建筑数、当前预警（最多 5 条）、热点或推荐空地坐标（最多 5 个，D-G-17）。提案请求另附候选模板列表：每项只有 `template_id`、议题、两个选项的效果种类与增减方向，不发具体数值（D-G-28）。

**Prompt 注入防线**（D-T-09）：

1. 系统提示词是本地固定文本，随 `ai-gateway` 版本管理。
2. 用户消息是一个字段固定的 JSON 对象。城市名、玩家问题这类不可信文本只放进指定字段并限长：城市名 ≤ 16 字符，玩家问题 ≤ 200 字符（字符按 Unicode 标量计，超出截断）。
3. 不给模型任何工具、函数调用或联网能力，请求里不带 `tools` 字段。
4. 模型返回的文案在前端一律按纯文本渲染，不解析 HTML 或 Markdown。
5. Key 只在 HTTP 认证层加进请求头，不进 Prompt、上下文、存档、日志。

**传输**（D-T-10、D-T-33）：生产构建只接受 `https://` 的 `base_url`（测试构建另外允许回环地址上的 `http://`，供 wiremock 使用）；只跟随同源重定向，跨源重定向按连接错误处理；`base_url` 只来自本机配置，模型响应里的任何内容都不能改它。

### 7.2 解析与逐字段裁决表

**三段容错解析**（T10、D-T-06）：

1. **读取**：响应体超过 32 KiB 立即停止读取，整单回退。取 `choices[0].message.content` 作为待解析文本，外层结构不对按格式错误回退。
2. **第 1 段 清洗**：只去掉 `<think>…</think>` 思考块，以及包住整段文本的一层代码围栏（含可选的语言标记）。不做其他任何修补。
3. **第 2 段 取 JSON**：去掉首尾空白后，剩余文本必须恰好是一个完整的顶层 JSON 对象，前后只允许空白；否则视为 JSON 解析失败。不截取“第一个平衡大括号”。
4. **第 3 段 白名单 + 钳位**：先反序列化到字段全为可选、整数为有符号宽整数（i64）的 DTO，再按下表逐字段裁决。条目先单独反序列化，条目内的错误只丢该条。

**重试**：只有第 2 段失败（JSON 解析失败）且剩余时间 ≥ sim-rules R3 时重试 1 次（T10、B5）；第 3 段的问题按下表裁决，不重试。重试发包前同样扣额（§7.4）。HTTP 401 / 403 / 429 / 5xx、网络错误、超时、响应超限都不重试（D-T-08）。

裁决有三种：**clamp** = 修正后保留；**drop** = 丢弃该条（或该字段），其余照用；**fallback** = 整单作废，改用本地规则结果。

| 对象 | 情形 | 裁决 |
| :--- | :--- | :--- |
| 整单 | 非 JSON、不是单一顶层对象、响应体超限、顶层出现重复键 | fallback |
| 整单 | 顶层有白名单外的字段 | 忽略该字段 |
| 顾问 `summary` | 缺失、非字符串、去空白后为空 | fallback |
| 顾问 `summary` | 超过 300 字符 | clamp（截断） |
| 顾问 `actions` | 不是数组 | drop 该字段（视为无动作） |
| 顾问 `actions` | 有效动作超过 3 条 | clamp（按原顺序保留前 3 条有效动作） |
| 动作 | `type` 未知 | drop 该条 |
| 动作 | 条目内重复键，或含白名单外的字段（例如第三项拨款） | drop 该条 |
| `SetTaxRates` | `r` / `c` / `i` 为浮点或非数字 | drop 该条 |
| `SetTaxRates` | 整数超出 0..=20 | clamp 到 0..=20 |
| `SetTaxRates` | 三项都缺 | drop 该条 |
| `SetBudget` | `power` / `water` 为浮点或非数字 | drop 该条 |
| `SetBudget` | 整数超出 0..=100 | clamp 到 0..=100 |
| `SetBudget` | 两项都缺 | drop 该条 |
| `HighlightTile` | `x` / `y` 不是整数（含 `12.0` 这类写法，不取整） | drop 该条 |
| `HighlightTile` | `x` / `y` 不在 0..64（即 0 至 63）内 | drop 该条 |
| `HighlightTile` | `kind` 缺失或不是 `recommend`（选址推荐）/ `alert`（告警热点） | drop 该条 |
| `HighlightTile` | `kind = recommend` 但坐标不是可建空平地（水体、山地、已占地块；2×2 推荐要求 4 格都空） | drop 该条；`alert` 可以指向已占地块（D-T-40） |
| 动作文本 | `reason` / `label` 超过 40 字符 | clamp（截断） |
| 顾问整体 | `summary` 有效、动作全部被丢弃 | 保留 `summary`，无动作 |
| 顾问整体 | 全部动作被丢弃且无有效 `summary` | fallback |
| 热搜 `headlines` | 不是数组 | drop 该字段，改用本地热搜 |
| 热搜条目 | 非字符串 | drop 该条 |
| 热搜条目 | 超过 60 字符 | clamp（截断） |
| 热搜整体 | 有效条目超过 3 条 / 不足 2 条 | clamp 到前 3 条 / 用本地热搜模板补足到 2 条（sim-rules §10.2） |
| 提案 `template_id` | 不在本次下发的候选集里 | drop 提案，改用本地规则选模板与本地文案（sim-rules §10.1） |
| 提案文案 | 缺 `title`、`background`，或任一选项缺文案 | fallback |
| 提案文案 | 任一字段含阿拉伯数字（半角或全角） | 整张提案改用同模板的本地文案（D-G-28） |
| 提案文案 | `title` > 24、`background` > 160、选项标题 > 16、选项说明 > 80 字符 | clamp（截断） |

提案侧模型只返回 `template_id` 与标题、背景、两个选项的文案。效果参数、期限、模板版本一律来自本地模板表，模型返回的任何数值字段都被忽略（G1）。P0 不对文案做语义层面的事实核对，只做上表的长度、格式、禁用数字和候选集校验（D-T-43）。

顾问的 `HighlightTile` 区分「选址推荐」与「告警热点」两种样式（T6），只飞镜和画框，不改状态。`SetTaxRates` / `SetBudget` 作为草案进入 pending 登记表，走“预览 → 玩家确认 → SimCommand”（G1，§5.3）。

### 7.3 city_epoch 与迟到响应

- `city_epoch` 是壳层的运行时计数器（u32），每次新建城市或读档 +1（D-T-03）。它不入档、不进状态哈希（§6.3）。
- 绑定：每个 AI 请求、每份顾问草案、每张 pending 提案在创建时记下当时的 `city_epoch`。
- 丢弃：响应回来时、玩家确认时，epoch 与当前不一致的一律静默丢弃，只计入日志里的丢弃次数，不提示玩家。切档、读档后迟到的旧响应因此不会落到新城市上（T10）。
- `state_seq` 在同一 epoch 内单调递增；跨 epoch 前端必须拉全量快照（§5.2）。
- epoch 变化时壳层同时做三件事：取消旧 generation 的 AI 任务（§7.4）；清空 pending 登记表（未决提案不入档，读档即丢弃，G5）；通知前端关闭所有提案卡和草案卡。

**pending 登记表**：壳层内存里的有序表（`BTreeMap`，键为 `proposal_id` / `draft_id`），每项记 `city_epoch`、`template_id`、`template_version`、各选项的确定效果、到达 Tick、到达时的累计运行时长（用于判断 R8）；顾问草案另记到期 Tick（G-T4）。`proposal_id` 由存档里的 `proposal_seq` 分配，一次性消费（G5）。

### 7.4 单飞与配额

**单飞是共享任务**（T10、D-T-07）：

- 顾问、提案各一个槽，总并发不超过 sim-rules B7。
- 任务键 = `(kind, city_epoch, context_hash, normalized_question, provider_config_generation)`。`context_hash` 是 `CityAiContext` 规范编码的 SHA-256；`normalized_question` 是去掉首尾空白、连续空白合一后的问题（提案类为空）。
- 键相同的请求订阅同一个任务、拿同一个结果，只扣一次额度。
- 同一类、键不同的请求在任务进行中立即返回本地诊断，并带“处理中”状态；不排队、不另发请求。
- 槽位表只在插入、查找、移除时短暂加锁，HTTP 请求在锁外执行，不跨 await 持锁。
- 任务结束时只清理自己那一项：移除前核对任务键，旧 generation 的任务完成后不会清掉新任务。
- 单个等待者关闭界面（例如收起顾问抽屉）只退订，不取消共享任务；其他等待者照常拿结果（D-T-44）。
- 读档、新建城市、切换供应商、清除 Key 都会取消对应 generation 的任务；`provider_config_generation` 在供应商配置或 Key 任何变动时 +1。

**配额**（D-T-08）：AI 预算表只有 sim-rules §11 一张（G7），本节只写实现，数值全部引用该表。

- 顾问、舆情 / 提案、测试连接、解析失败后的重试共用每日上限 B1；单城 Token 上限 B4 按 `cityId` 分城计；自动舆情另受 B6 约束。
- **发包前扣额**：先把计数写进本机 `ai-quota.json` 并原子落盘（同目录临时文件 → 写入 → 同步 → 原子替换），成功后才发请求。写入失败不发请求，直接走本地。
- **本机自然日**：按本地日期计数。日期比记录的日期早（回拨）时不重置，继续累计在记录的日期上，直到日期超过记录的日期。
- `ai-quota.json` 与存档隔离，存档里没有任何配额字段。
- 配额是防止误刷费用的护栏，不是防作弊的计费系统：用户可以改本机文件或系统时钟，这不算漏洞，也不为此加防护（D-T-08）。
- 401 / 403 / 429 / 5xx、网络错误一律不重试；错误按鉴权、配额、连接、超时、格式五类记日志（D-T-20）。
- B1 设为 0 等于关闭远端，所有 AI 功能走本地规则。

**回退原因角标**（D-T-42）：回退到本地规则时，角落的“本地规则模式”后面跟一个原因：未配置 Key、鉴权失败、今日额度用完、本城额度用完、连接失败、超时、格式错误。原因只显示分类，不显示响应内容，不弹窗。设置页的「测试连接」用同一套分类报告结果。

### 7.5 密钥

- **只用文件存储**（T11）：P0 不用系统钥匙串。文件放在应用数据目录（应用 ID `app.gecheng.desktop` 对应的目录），开发构建用 `ai-secrets.dev.json`，正式构建用 `ai-secrets.json`，互不读取。
- **权限**：创建时即设 0600；读取时发现权限更宽，先改回 0600 再读，并记一条警告日志。Windows 下的 ACL 方案随 Windows 构建再定（D-T-11，V5）。
- **内容**：供应商配置（`AiProviderConfig`：是否启用、预置模板、`base_url`、模型名、每日上限）与 API Key。写入走与 `ai-quota.json` 相同的原子落盘；落盘用的临时文件在写入内容之前就设为 0600（D-T-44）。
- **不回传**（D-T-10）：设置页保存后，`ai_get_config` 只返回供应商配置和 `key_configured: true / false`，任何接口都不把 Key 发回前端。Key 输入框是只写的。
- **如实告知**：设置页写明“Key 以明文保存在本机，公用电脑请勿填写”，并提供「清除 Key」（D-G-23）。清除后 generation +1，进行中的任务作废。
- **零泄露**：Key 绝不进存档（§9.1）；只在 HTTP 认证层加入请求头（D-T-09）；日志写入前脱敏（§11.2）；本地检查做 Key 全文扫描（§4.1 第 11 步）。

## 8. 渲染与交互

`packages/renderer` 只读状态帧和全量快照，不持有任何游戏规则。相机为 `OrthographicCamera` 固定等距斜角，支持平移、缩放、回正和飞镜定位；90° 视角旋转推迟到 0.1.0.0 之后（G3）。

### 8.1 visualSpec 与合批

**ProceduralVisualSpec**（0.0.0.1 前冻结结构，数值可调，T4）：写在 `buildings.json` 每个 `def_id` 下，零外部模型资产。

| 字段 | 内容 |
| :--- | :--- |
| `parts` | 基础几何体列表：类型（长方体、圆柱、棱柱）、尺寸、相对锚点的偏移 |
| `material` | 部件所属的材质桶（T4），共两个：`body`：Lambert，顶点色乘一张共用的程序化 Canvas 窗格图集。图集按 Lv1–Lv3 分三档窗格密度，不带窗的面采样图集里的纯白格。这样屋顶、底座和带窗楼身能合并成一份几何，每种外观只占一个 InstancedMesh。`accent`：AI 建筑的发光指示条，shader 用 `uTime` 做呼吸脉冲，CPU 每帧零开销；断电时 uniform 切到熄灭的暗灰 |
| `color` | 扁平色板里的颜色键 |
| `levels` | Lv1–Lv3 的体块层数与窗格密度 |
| `footprint` | 1×1 或 2×2，与 sim-rules §4 一致 |

**合批**：

1. 启动时按 visualSpec 把每种外观（`def_id` × 等级）的部件预合并成一份几何，颜色写进顶点色。
2. 同一材质桶、同一份几何的全部实例放进一个 `InstancedMesh`。施工中用统一的脚手架外观；荒废用 `setColorAt` 混入冷灰，不增加网格。
3. 材质用 `MeshLambertMaterial`，光照固定为一盏主光加一盏半球光。建筑底下放接触阴影贴片（单独一个实例化网格），不开全城实时阴影。
4. 道路用 `DataArrayTexture`（每种掩码一层）或每片四周留 8 px 边的图集，防止相邻切片渗色。
5. 缺电、缺水、荒废等警示图标走一个实例化 billboard，只占 1 个 DrawCall；图标随相机缩放调整大小，拉远时同类图标合并显示，不糊成一片（D-T-44）。

**DrawCall 预算**：满建场景（§10.5 的夹具）总 DrawCall ≤ 25，以 `getFpsStats` 读到的值为准（§10.4）。分项是初始分配，前端可以在总数内调整：

| 类别 | 预算 |
| :--- | ---: |
| 地形、水面 | 2 |
| 道路、高压线 | 2 |
| 建筑外观（每种外观 1 个 `InstancedMesh`） | 15 |
| 发光点缀（AI 建筑的指示条） | 1 |
| 接触阴影贴片 | 1 |
| 热力层地表 | 1 |
| 警示图标 billboard | 1 |
| 悬停框、建造虚影、高亮框 | 2 |
| 合计 | 25 |

**热力图模式**：建筑切成不透明哑光矮白模，Y 方向压到 0.35，不用半透明（T4）。实现上通过材质 uniform 切换颜色和高度，不重建实例；地表叠加 §8.2 编码的 `DataTexture`。建造和检查在热力图模式下照常可用。

### 8.2 热力图编码表

0.0.0.1 前冻结 4 张热力图的 0–255 编码（T4、D-T-14）。数据由 `sim_get_overlay` 下发（§5.2），每格 1 字节。

| 图层 | 编码 | 含义 |
| :--- | ---: | :--- |
| 电力、供水 | 0 | 不在网络里，或该格没有用户（空地、道路、未落成区划） |
| 电力、供水 | 64 | 已连通，但分量容量不足，未供给 |
| 电力、供水 | 192 | 足额供应 |
| 电力、供水 | 255 | 源设施（燃煤电站、水塔） |
| 地价 | `floor(255 × v / 100)` | v 为 sim-rules §8.3 的地价 0–100 |
| 污染 | `floor(255 × v / 100)` | v 为 sim-rules §8.2 的污染 0–100 |

电力、供水图层里 2×2 建筑的 4 格取同一个值；地价、污染图层按每格自己的场值编码。前端用 256 × 1 的查色表把编码映射成颜色，编码值不在前端重算。

**图例色带**：

- 电力、供水是 4 档离散色，最近邻采样：0 为中性浅灰；64 为橙红（警示，图例写“容量不足”）；192 为本图层的主色（电力用暖黄，供水用蓝）；255 为同色系的最深色并加描边（图例写“源设施”）。
- 地价是单色顺序色带，从浅灰到深绿，图例标 0、50、100。
- 污染是单色顺序色带，从浅灰到深紫褐，图例标 0、50、100。
- 图例固定在左窄条旁，每档颜色旁都写文字含义，不只靠颜色区分。

### 8.3 道路掩码

- 4-bit 掩码：N = 1、E = 2、S = 4、W = 8（D-T-15）。N 指 (x, y−1)，E 指 (x+1, y)，S 指 (x, y+1)，W 指 (x−1, y)；邻格是道路时加上对应的位，地图外视为非道路。
- 掩码由 `sim-core` 计算，随地块快照下发（§5.2）。前端按掩码值 0–15 选道路贴图层，不自己判断连通。
- 高压线在 P0 按单格独立外观绘制，不用掩码。

### 8.4 HUD 布局与键位

**布局**（T7，前端 #17 冻结）：

| 区域 | 位置与尺寸 | 内容 |
| :--- | :--- | :--- |
| 顶栏 | 顶部通栏，高 ≤ 48 px | 国库、上月净收支、日期、倍速、人口、满意度、RCI、水电供需、预警、提案徽标、AI 状态、版本号 |
| 左窄条 | 左侧，宽 ≤ 48 px | 4 张热力图开关与图例入口 |
| 起步清单 | 左上，可折叠 | 5 步起步清单 |
| 右侧抽屉 | 右侧，宽 340 px | 检查器 / 财政 / 顾问 / 舆情，单一互斥，同一时刻只开一个 |
| 建造浮岛 | 底部居中悬浮，高 ≤ 72 px | 工具栏 |

- **主画布可视区 ≥ 70%**：顶栏与右侧抽屉占位，主画布随之缩小；左窄条、起步清单、建造浮岛悬浮在画布上。口径是抽屉打开时主画布面积占窗口内容区面积的比例。窗口最小内容区定为 1440 × 760 逻辑像素：13 寸 MacBook 默认 1440 × 900 扣掉菜单栏、标题栏和程序坞后仍放得下，0.0.0.1 由前端在真机确认；此时比例约 71.6%（D-T-34）。
- **财政抽屉**：P0 用月度表格显示最近 12 个月收支（sim-rules §7.3），不做折线图（G3）。
- **提案**：到达时顶栏徽标闪动，徽标下方显示一行 3 秒提示条，从不自动弹卡，不会在玩家拖拽时打断操作（D-G-33）。点徽标才弹出提案卡；卡片不能用 Esc 或点遮罩关闭，只能选 A / B，或点「稍后再议」收起卡片（徽标保留，到期前可再点开，sim-rules §9.6）。选完立即禁用两个按钮，防止重复提交。
- **推土机轻确认**：框选范围命中 2×2 核心设施（燃煤电站、算力中心、AI 工厂），或要拆的格数 ≥ 5 时，在框旁弹出轻确认，确认后才发 `BulldozeRect`。
- **顾问草案卡**：显示“改动前 → 改动后”预览，有「确认执行」与「忽略」；`HighlightTile` 按推荐 / 告警两种样式画框并飞镜（§7.2）。
- 所有可交互元素都带 `data-testid`（T14）；模型返回的文案一律纯文本渲染（D-T-09）。

**键位**（前端 #17 冻结）：

| 场景 | 操作 | 作用 |
| :--- | :--- | :--- |
| 检查模式 | 左键单击 | 查看建筑，打开检查器 |
| 检查模式 | 左键拖拽 | 平移 |
| 建造 / 涂刷 / 拆除模式 | 左键 | 放置单体、框选区划或拆除范围、铺路 |
| 建造 / 涂刷 / 拆除模式 | 右键或中键拖拽 | 平移 |
| 任何模式 | WASD / 方向键 | 平移 |
| 任何模式 | 滚轮 | 缩放 |
| 放置单体建筑时 | R | 旋转建筑朝向 |
| 铺路时 | Tab | 翻转 L 型铺路的折弯方向 |
| 任何模式 | H / Home | 视角回正 |
| 施工中 | Esc，或拖拽过程中单击右键 | 取消当前施工，退回检查模式 |
| 任何模式 | Space | 暂停 / 继续 |
| — | Q / E | 视角旋转，推迟到 0.1.0.0 之后（G3），P0 不绑定 |

拖拽过程中单击右键（按下后不移动就松开）是取消；没有进行中的拖拽时，右键拖拽是平移。

### 8.5 拾取

- 悬停拾取用相机射线与 y = 0 平面解析求交，交点向下取整得到地块坐标，不对网格做射线检测。
- `mousemove` 不调用任何 IPC（T7）。悬停高亮、建造虚影的红绿判断、费用预览都用前端手里最近一次的快照和数值表在本地算，以 CommandResult 为准。调试对象里记录 IPC 调用次数，供 0.0.0.1 的验收核对（§10.4）。
- 放置 2×2 建筑时，光标所在格就是锚点 `(min_x, min_y)`（T5）。点击 2×2 建筑的任意一格，按快照里的 `building_id` 打开同一个检查器。
- 拾取在 y = 0 平面上进行，点到高建筑的屋顶时选中的是光标正下方的地块。正交等距视角下这一偏差可以接受，P0 不做按包围盒的精确拾取。

## 9. 存档

写磁盘的存档从 0.0.6.0 上线；在那之前，存档结构已由 0.0.0.1 起的内存序列化往返测试约束（D-T-29，§6.2）。壳层通过 `SaveRepository` trait 访问存档，P0 只有本地实现，测试另有故障型实现（§10.2）。

### 9.1 Envelope 与内容

`.simsave` 文件 = 定长头 + payload（D-T-12）：

| 头字段 | 说明 |
| :--- | :--- |
| `magic` | 固定魔数，识别格城存档 |
| `schemaVersion` | 存档结构版本，与展示版本号相互独立 |
| `engineRulesVersion` | 写档时的规则版本 |
| `gameDataHash` | 写档时模拟用数据（不含 `visualSpec`）的 SHA-256，定义见 §6.2 |
| `cityId` | 城市 UUID |
| `revision` | 本城存档的提交序号，提交成功才前进 |
| `payload_len` | payload 字节数 |
| `checksum` | SHA-256，覆盖规范化 payload 与以上头字段 |

- `checksum` 只用来检测损坏，不防篡改：任何人都能改完内容再重算。
- 云同步元数据只保留 `cityId`、`revision`；云同步契约推迟到 P1（D-T-26）。
- payload 是规范化 JSON：结构体字段顺序固定，集合用有序容器，同一状态总是得到同样的字节。P0 不压缩；以后若启用压缩，通过升级 `schemaVersion` 表明编码变化，并执行 §9.5 的体积限制。
- payload 内容：§6.3 列出的全部模拟状态（含 `ai_proposal_history`、`proposal_seq`、`last_proposal_tick`、生效中的政策），以及展示用元数据（城市名、保存时间 `updated_at`、写档的四段版本号、预设地图）。
- payload 绝不包含：任何 Key 或 `AiProviderConfig` 字段、配额、未决提案（G5）、`city_epoch`、`state_seq`。序列化器里根本没有这些字段，存档 Key 扫描是第二道保险（§4.1 第 11 步）。

### 9.2 提交协议

1. **保存屏障**（D-T-21）：模拟单写线程在某个 `command_seq` 之后取一份不可变的一致快照，交给 IO 任务；IO 任务序列化时模拟照常推进。
2. 在目标存档的同一目录用 `create_new` 创建唯一命名的临时文件。
3. `write_all` 写入完整内容，`sync_all` 刷盘。
4. 重新读回临时文件，按 §9.5 校验，通过后才继续。
5. 原子替换到正式文件名，再同步父目录。
6. 成功后该槽 `revision` 前进；任何一步失败都删除临时文件、保留旧档、`revision` 不变，界面提示保存失败。

约束：绝不先删旧档；同一槽位的保存串行执行，前一次结束才开始下一次；启动时不把残留的临时文件当正式档，直接清理。

### 9.3 槽位与自动存档

- 手动存档为多个命名槽位。
- 自动存档按 sim-rules R6 计时：单调时钟每到一个间隔检查一次，`state_seq` 自上次自动存档以来没有前进就跳过。
- 自动存档保留最近 5 份，轮转顺序是先按 §9.2 写成新的一份，成功后才删最老的一份。
- 读档失败时，恢复入口给出最近一份“校验通过且兼容”的存档（D-T-12）。

### 9.4 版本与兼容（V6）

- `schemaVersion` 和迁移框架首版（0.0.0.1）就有（V6）：`sim-protocol` 定义 `SAVE_SCHEMA_VERSION = 1` 和迁移链（一串 `v(n) → v(n+1)` 的函数，首版为空），与内存序列化往返测试一起进 `cargo test`（D-T-29）；读档时按顺序升级到当前版本。磁盘存档在 0.0.6.0 上线。
- 0.1.0.0 之前，版本间存档不保证兼容：`schemaVersion` 低于当前版本的存档拒读，提示“存档来自旧测试版，无法读取”，不崩溃、不改原文件。
- 0.1.0.0 起，每次存档结构变更必须带迁移函数和对应测试。
- `schemaVersion` 高于当前版本：返回结构化错误 `UnsupportedFutureVersion`，不覆盖原文件。
- 0.1.0.0 之前，`engineRulesVersion` 或 `gameDataHash` 与当前不同的存档同样按上面的“旧测试版”拒读，提示相同（V6、D-T-36）。0.1.0.0 起，这两项不同不影响读档，只记入日志与诊断信息。任何时候都不对缺失字段补默认值冒充兼容（结构变化必须升 `schemaVersion`）。确定性回放用例要求二者相同。
- 未决提案不入档，读档即丢弃，`city_epoch` +1（§7.3）。

### 9.5 读档校验

按以下顺序校验，任一步失败都返回结构化错误，正在运行的城市不受影响，原文件不动：

1. **体积**：payload 不超过 32 MB。启用压缩后，压缩数据 ≤ 8 MB、解压后 ≤ 32 MB，解压时边解边计数，超限立即停止。
2. **头**：`magic` 正确，`payload_len` 与实际长度一致。
3. **校验**：重算 `checksum` 并比对。
4. **版本**：按 §9.4 判定。
5. **结构**：地图尺寸为 64 × 64；`building_id` 等 ID 唯一；坐标都在地图内；引用完整（地块引用的建筑存在，2×2 的 4 格与锚点一致，`next_entity_id` 大于所有已用 ID）。

full 档的存档损坏 fuzz 冒烟（截断、位翻转、校验篡改、版本超前）要求每种损坏都得到结构化错误，没有 panic，原文件不变。

### 9.6 存读档耗时门禁（D-T-25）

用 `tests/fixtures/fullbuild.simsave`（§10.5）在本机 M4 测：保存（含读回校验）与读档（含全部校验）各 < 30 ms。满建夹具要等 AI 建筑上线（0.0.10.0）才能生成；在那之前改用 `opening_standard` 跑到第 60 个月的存档测，报告注明所用存档，夹具可用后复测（D-T-46）。

## 10. 测试分层

### 10.1 分层

| 层 | 工具 | 覆盖 | 何时跑 |
| :--- | :--- | :--- | :--- |
| Rust 单元与集成 | `cargo test` | sim-rules 各条规则、确定性与状态哈希、内存序列化往返、存档提交协议与故障注入、AI 网关契约（wiremock 模拟大模型） | 每版（`pnpm check`） |
| 跑批 | `sim-cli` | sim-rules §14 的 S1–S8 | 按 §4.3 的运行时机 |
| 前端单测 | vitest | Bridge 的边界校验、金额与日期显示、拾取换算、HUD 状态逻辑 | 每版 |
| 浏览器 E2E | Playwright（浏览器模式） | Vite 开发服务器（端口 1420）+ `?e2e=1` + MockSimBridge；主链路、提案卡、顾问草案、AI 回退界面、键位 | 每版 |
| 真包冒烟 | 人工按清单执行 | 安装 `.dmg`、启动、窗口标题含「格城」、新建城市、铺路、存读档、导出诊断包、断网下 AI 回退；结果与截图写进迭代记录 | 每版发老板前都走一遍（D-V-15、D-T-39），本版还没上线的清单项记为跳过；大版本（release 档）必须全部通过 |

- macOS 上不用 tauri-driver（T12）：浏览器模式 E2E 覆盖前端，真包冒烟覆盖壳层与打包。
- **断网用例必做**（T12）：cargo test 里用拒绝连接和超时模拟断网；Playwright 里注入 AI 网络错误，检查界面回退到本地规则且无报错弹窗；真包冒烟在系统断网状态下走一遍顾问与提案。

### 10.2 Bridge、Mock 与测试注入点

**同构 Bridge**（D-T-16）：`SimBridge` / `AiBridge` 的 Tauri 实现与 Mock 实现方法签名一致，类型都来自 `generated.ts`。业务组件和渲染器只依赖接口，禁止直接调用 `invoke`。

**MockSimBridge 是薄桩**：只负责注入场景快照（缺电、破产、AI 回退、提案到达、满建等），对 `sim_dispatch` 返回预置的 CommandResult。它不含任何规则计算（不算钱、不算水电、不算成长），不能写成第二套模拟引擎；需要真实规则的用例放到 cargo test。

**测试注入点**（D-T-27）：

| 模块 | 注入点 | 测试用途 |
| :--- | :--- | :--- |
| `ai-gateway` | `HttpTransport`、`Clock`、`QuotaStore`、`ProviderConfig` 依赖注入 | 接 wiremock；模拟超时、余时、日期回拨；配额写入失败；切换供应商与清除 Key |
| `sim-core` | 固定种子构造、`compute_state_hash()`、指令流导入导出、无界面推进 N 个 Tick | 回放、跑批、往返测试 |
| `SaveRepository` | 故障型实现，可在创建临时文件、写入、刷盘、读回校验、原子替换、同步父目录任一步注入失败 | 验证每一步失败后旧档完好、`revision` 不变 |

故障开关只在测试构建里编译（`cfg(test)` 或仅测试启用的 cargo feature），正式构建里不存在，不暴露给正式用户。

### 10.3 AI 网关契约用例

用 wiremock 起本地假服务，`cargo test` 每版跑。正常、超时、断网、脏 JSON、越界五类各至少 1 例；此外覆盖：

- §7.2 裁决表的每一行至少 1 例（clamp、drop、fallback 各自的结果）；
- 重试：第 2 段失败且余时足够时重试 1 次，余时不足不重试；401 / 403 / 429 / 5xx 不重试；
- 32 KiB 上限、跨源重定向被拒、`http://` 在生产配置下被拒；
- 单飞：两个相同请求只发 1 次 HTTP、只扣 1 次额度；不同问题立即得到“处理中”；
- 配额：发包前扣额；写入失败不发请求；日期回拨不重置；
- `city_epoch`：读档后迟到的响应被丢弃；
- 金丝雀 Key 不出现在日志、存档、诊断包里（§4.1 第 11 步）；
- 慢速响应体：服务端每秒只吐几个字节，总时限到点即取消；取消后马上再发同类请求，新请求正常进行、旧任务不影响它（D-T-30）；
- 单城 Token 上限（sim-rules B4）：本城用满后只走本地，其他城市不受影响；
- 回退原因角标：401、429、超时、连接失败、格式错误各对应一个原因分类（D-T-42）；
- 推荐类高亮落在水体、山地或已占地块时被丢弃，告警类照常保留（D-T-40）。

**D-T-30 的其他必测用例**落在内核与存档测试里，并写进对应版本的验收：

| 用例 | 层 | 首次要求版本 |
| :--- | :--- | :--- |
| 拆桥分岛、多电源同分量、过载切负荷 | `cargo test`（sim-core） | 0.0.2.0 |
| 月中断电停产，按实际运行 Tick 计税 | `cargo test`（sim-core） | 0.0.2.0 |
| 读档后 PRNG 续跑：读档后再跑 N 个 Tick，与不存读档直接跑的状态哈希一致 | `cargo test`（存档） | 0.0.6.0 |
| 存档各提交阶段失败（写入、同步、读回校验、替换）都不坏旧档 | `cargo test`（故障型 SaveRepository） | 0.0.6.0 |
| 同一 Tick 内两条同组政策，`command_seq` 后者生效 | `cargo test`（sim-core） | 0.0.12.0 |
| 旧 `city_epoch` 的确认与重复点击都被拒绝 | `cargo test` + Playwright | 0.0.12.0 |

### 10.4 e2e 预埋与调试对象

从 0.0.0.1 起预埋（T14）：

- 所有可交互元素带 `data-testid`。
- 页面带 `?e2e=1` 时，Bridge 换成 MockSimBridge，相机飞镜缓动改为瞬时，并关闭全部 CSS 过渡与动画（D-T-44），便于断言和截图。
- `window.__SIMCITY_DEBUG__`（内部标识，不对外显示）在所有构建里都挂载，只提供只读统计，没有任何改状态的入口，也不含 Key：
  - `getFpsStats({ windowSec })`：默认取最近 60 秒，返回平均 FPS、p95 帧时间、当前 DrawCall、实例数；
  - `getIpcStats()`：按命令统计的 IPC 调用次数，用于核对 `mousemove` 零 IPC（§8.5）。

### 10.5 FPS 口径（D-T-23）

- **夹具** `tests/fixtures/fullbuild.simsave`：滨海平原，可建格占用 ≥ 90%，区划全部 Lv3，算力中心与 AI 工厂各 2 座，电站、水塔、公园配齐。由 `sim-cli` 脚本生成后提交（§6.4）。`schemaVersion`、`engineRulesVersion`、`gameDataHash` 任一项变化时（0.1.0.0 前旧夹具会被拒读），在实现阶段用同一脚本重新生成并提交，写进迭代记录；门禁只核对夹具头的这三项与当前一致，不一致直接判失败，不在门禁里覆盖夹具。
- **条件**：4x 倍速，热力图关闭，采样 60 秒。
- **门禁**：平均 ≥ 60 FPS，且 p95 帧时间 ≤ 20 ms。
- **测量**：用开启 devtools 的 release 构建（只用于测量，不分发），读档后等待 60 秒，在控制台调用 `getFpsStats()`，结果原样写进报告。
- 本机 M4 只是开发基准。没有核显 Windows 机器时，验收报告写“未验证”，不写“通过”。

## 11. 打包、日志与诊断包

### 11.1 打包

- **只出 macOS arm64**（V5）：用 pnpm 锁定版本的 Tauri CLI 构建 `aarch64-apple-darwin` 的 `.dmg`。窗口标题、安装包名、应用名用「格城」，应用 ID `app.gecheng.desktop`（§0.2）。Windows 安装包等老板同意建远程 CI 后再加（§12）。
- **分发**：每版安装包手动发老板（D-V-15），0.1.0.0 起再发小范围试玩者（V5），都附 `SHA256SUMS` 校验文件和试玩须知。包只做免费的 ad-hoc 签名，不做开发者签名与公证，试玩须知写明“系统设置 → 隐私与安全性 → 仍要打开”（D-V-07）；开发者签名与公证的费用待老板定（§12）。
- **Rust release 配置**（D-T-19）：`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、`strip = "symbols"`；Tauri 只开用到的 features 和插件。因为 `panic = "abort"`，壳层安装 panic hook，退出前先把脱敏后的 panic 信息写进日志。
- **前端生产构建**（D-T-19）：关闭 sourcemap；three 与 react 各自分 chunk；three 只按名字导入用到的模块，不整包导入。

### 11.2 日志

- Rust 侧用 tracing 写本机日志文件，放在应用日志目录，按天滚动，保留最近 7 天。
- **写入前脱敏**（D-T-20）：所有日志输出都经过同一个脱敏层，按正则把当前配置的 Key 原文、`sk-` 开头的串、`Bearer` 令牌、`Authorization` 头的值替换成 `[REDACTED]`，然后才落盘。
- **AI 网关只记**：耗时、来源（LLM / 本地）、次数、错误分类（鉴权 / 配额 / 连接 / 超时 / 格式）。不记 Key、完整 Prompt、完整响应。
- 日志里不写城市名和玩家问题原文，因为日志会进诊断包（§11.3）。

### 11.3 诊断包与本地试玩统计

**零遥测**（G8）：没有任何上报。试玩统计只记在本机，玩家在设置里点「导出诊断包」，自己把文件发给开发者。

诊断包是一个压缩文件，由 `diag_export()` 生成，玩家选择保存位置（D-T-20）：

| 内容 | 说明 |
| :--- | :--- |
| 脱敏日志 | §11.2 的日志文件 |
| 版本 | 四段号与工程三段号 |
| 环境 | 操作系统版本与架构 |
| git commit | 构建时注入 |
| 存档 checksum 清单 | 每个槽位的序号、`schemaVersion`、`revision`、大小、`checksum`；不用玩家起的槽位名 |
| `playtest-metrics.json` | 本地试玩统计，见下 |

诊断包不含存档正文、城市名、任何 Key。导出前对整个包再做一次 Key 扫描，命中则中止导出并记日志。

**`playtest-metrics.json`**：放在应用数据目录，与存档隔离，原子写入。每局一条记录：

- 开始日期、单局时长；
- 首个居民入住用时、首次月盈利用时（“盈利”按 D-V-08）；
- 破产次数：国库从 > 0 变为 ≤ 0 的次数（sim-rules §7.5）；
- AI 调用次数（远端与本地分开计）；
- 提案搁置次数：从 `ai_proposal_history` 里结果为“搁置”的条目统计（sim-rules §9.6）；
- 是否配置了 Key（D-V-06）。

用时从进入地图开始计（D-V-08），同时记真实秒数（含暂停）和游戏 Tick 数，分析时按需选用。

### 11.4 包体积与内存门禁（D-T-24）

| 指标 | 门禁 | 测法 |
| :--- | :--- | :--- |
| 安装包体积 | macOS arm64 `.dmg` 文件 < 25 MB | 看 `.dmg` 文件大小，写进报告。每版出包都量；非大版本超过只预警，大版本超过判失败（D-T-44） |
| 常驻内存 | < 250 MB | 真包读 `fullbuild.simsave`，4x 运行 30 分钟后，取应用全部进程（主进程与 WebView 进程）的常驻内存之和 |

## 12. 待老板拍板

| 事项 | 现状 | 需要老板定的 | 定了之后要做的 |
| :--- | :--- | :--- | :--- |
| 建远程仓库与 Windows 构建 | 只有本机 git；“CI”是 §4 的本地命令；只出 macOS arm64 包（V5） | 是否建远程仓库、是否加 Windows 构建 | 远程 CI 跑 §4 的 `pnpm check`；Windows 安装包；MSI 版本号探针（D-V-11）；Windows 密钥文件 ACL（D-T-11） |
| 正式产品名 | 工作名「格城」（V7、D-V-05） | 正式名 | 改窗口标题、安装包名与展示名；应用 ID 不变 |
| 签名与公证费用 | 安装包只做免费的 ad-hoc 签名，试玩者手动放行（D-V-07） | 是否付费加入 Apple 开发者计划做签名与公证；以后 Windows 代码签名证书 | 打包流程加签名与公证，试玩须知删掉手动放行步骤 |
| 何时发 1.0.0.0 | A 位只能由老板改（V1，§3.1） | 正式公开发布的时间 | `version.mjs set 1.0.0.0`，按大版本门禁发版 |
