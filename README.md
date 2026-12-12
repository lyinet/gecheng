<p align="center">
  <img src="assets/banner.svg" alt="格城等距方块城市横幅" width="100%">
</p>

<p align="center">
  <a href="https://github.com/lyinet/gecheng/blob/main/LICENSE"><img alt="许可证 MIT" src="https://img.shields.io/badge/license-MIT-green.svg"></a>
  <a href="docs/roadmap.md"><img alt="版本 0.0.0.1" src="https://img.shields.io/badge/version-0.0.0.1-blue.svg"></a>
  <img alt="平台 macOS arm64" src="https://img.shields.io/badge/platform-macOS%20arm64-lightgrey.svg">
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8DB.svg">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-1.100.1-dea584.svg">
  <img alt="Three.js" src="https://img.shields.io/badge/Three.js-rendering-black.svg">
  <img alt="状态 开发中" src="https://img.shields.io/badge/status-in%20development-orange.svg">
</p>

<p align="center"><strong>简体中文</strong> ｜ <a href="README.en.md">English</a></p>

# 格城（GECHENG）

一款在 macOS 上玩的轻量城市建造策略游戏：铺路、划住宅／商业／工业区、建电站与水塔，看房子长出来、居民搬进来，每月在税收、维护费、污染与市民满意度之间找平衡——城市长大后，还能建起耗电的算力中心与抢工作的人工智能自动化工厂。

> **核心玩法一句话**：铺路 → 划区 → 通水电 → 居民入住开工 → 月底收税结算 → 看着热力图和市民热搜再调整，如此循环滚动，直到人口破千、解锁算力都市。

> ⚠️ 项目开发中，尚未发布安装包。当前版本 `0.0.0.1`（首版）正在开发：64×64 地图、点一下铺一格路、顶栏国库实时扣款并显示版本号。无付费、无联网统计、不配 AI Key 也能完整游玩（联网增强在规划中）。

## 特色玩法

表中「规划中」表示已冻结进路线图、尚未随版本发布的功能；不放假截图，首个可玩包发布后补真实截图。

| 特色 | 说明 | 状态 |
| :--- | :--- | :--- |
| 核心循环 | R/C/I 区划生长、居民入住、按运行 Tick 计税、月度收支表 | 规划中（0.0.0.2–0.0.0.4 逐版落地） |
| 水电网络 | 道路伴随供水；电站经道路与高压线供电，不足时按固定顺序切负荷（住宅最后断） | 规划中 |
| 财政经营 | 分类税率、电力／供水拨款、赤字预警、破产自救与紧急援助 | 规划中 |
| 环境与满意度 | 污染与地价衰减场、街心公园、5 维满意度、房子升级与荒废 | 规划中 |
| 热力图与预警 | 4 张热力图、预警条一键飞到问题地块 | 规划中 |
| AI 算力都市 | 人口里程碑解锁算力中心（税收高、极耗电）与 AI 自动化工厂（税收高、挤占工业岗位），市民在「热搜」里吐槽、议会在提案里二选一 | 规划中 |
| AI 市政顾问 | 看得懂本城账本、给建议但不擅自动手，玩家点「确认执行」才生效；先本地规则版，后接大模型（模型只选模板、写文案，**不决定数值**） | 规划中 |
| 存档 | 多槽位、自动存档、坏档一键回退；schemaVersion 与迁移框架首版即有 | 规划中 |
| 轻量离线 | 安装包目标 25 MB 以内、零遥测、零远端服务，断网可完整游玩 | 设计原则（首包起兑现） |
| 程序化画面 | 固定等距正交视角，16 组建筑全部由代码生成、不采购美术素材 | 设计原则（首包起兑现） |

## 路线图摘要

完整逐版验收见 [`docs/roadmap.md`](docs/roadmap.md)。共 23 个版本、37 个 P0 条目：

| 阶段 | 版本 | 能玩到什么 |
| :--- | :--- | :--- |
| 核心循环 | 0.0.0.1–0.0.0.4 ✅ 进行中 | 铺路、住宅入住、月底收税，核心循环闭环 |
| 各子系统 | 0.0.1.0–0.0.10.0 | 商业工业、水电、财政、污染满意度、存档、热力图、两座 AI 建筑 |
| AI 本地规则版 | 0.0.11.0–0.0.12.0 | AI 顾问、市民热搜与议会提案（本地模板） |
| 接大模型 | 0.0.13.0–0.0.13.1 | AI 模型设置页，顾问／文案可接 OpenAI 兼容接口，失败静默回退本地 |
| 打磨与试玩准备 | 0.0.14.0–0.0.14.2 | 本地试玩统计、诊断包、数值校准、外观手感打磨 |
| MVP 测试版 | 0.1.0.0 | 全部门禁通过，macOS arm64 安装包发种子试玩 |

## 技术栈与架构

| 层 | 选型 |
| :--- | :--- |
| 桌面壳 | Tauri 2（macOS arm64，本机一键本地检查与手工分发，无远程 CI） |
| 模拟内核 | Rust `sim-core`：零 IO、确定性模拟（固定步长、状态哈希可回放） |
| AI 网关 | Rust `ai-gateway`：单飞、配额、三段解析、失败静默回退本地规则 |
| 渲染与界面 | Three.js 正交等距渲染（材质桶 InstancedMesh）+ React HUD，只经 Bridge 调 IPC |
| 类型 | Rust `sim-protocol` 用 ts-rs 单文件导出 `generated.ts` 并提交入库 |
| 语言与工具链 | Rust（`rust-toolchain.toml` 钉版）、TypeScript、pnpm workspace、Vite（1420 端口） |

```mermaid
flowchart LR
    P["玩家操作"] --> HUD["React HUD + Three.js<br/>等距渲染"]
    HUD --> BR["SimBridge / AiBridge<br/>（唯一 invoke 入口）"]
    BR --> IPC["Tauri IPC"]
    IPC --> LOOP["模拟线程<br/>（单写者，固定步长）"]
    LOOP --> CORE["sim-core<br/>确定性内核"]
    CORE -.->|"快照 100 ms 合批"| IPC
    IPC -.->|"Channel 帧"| BR
    LOOP --> SAVE["SaveRepository<br/>原子存档"]
    HUD -.-> AIGW["ai-gateway<br/>顾问 / 提案文案"]
    AIGW -.->|"可选 HTTPS"| LLM["玩家自配的大模型"]
    AIGW -.->|"失败回退"| LOCAL["本地模板规则"]
```

详细设计见 [`docs/tech-architecture.md`](docs/tech-architecture.md)，数值规则见 [`docs/sim-rules.md`](docs/sim-rules.md)，总览见 [`docs/final-plan.md`](docs/final-plan.md)。

## 版本号说明（四段式 A.B.C.D）

- **首版** `0.0.0.1`；**小版本**只改第 4 位（D+1，如 `0.0.0.3 → 0.0.0.4`）；**稍大版本**改第 3 位并清零后面（C+1，如 `0.0.0.4 → 0.0.1.0`）；**大版本**改第 2 位并清零后面（B+1，如 `0.0.14.2 → 0.1.0.0`）；第 1 位（A）正式发布时由项目定。
- 唯一来源是根目录 `VERSION` 文件；Cargo／npm／Tauri 只认三段号，按 `A.B.(C×1000+D)` 映射（校验 C≤64、D≤999），界面与日志显示四段号，Git tag 写 `v<A.B.C.D>`（如 `v0.0.1.0` 对应工程三段号 `0.0.1000`）。
- 每版一份迭代记录（`docs/iterations/v<版本号>.md`）与一包 macOS arm64 安装包；`pnpm check` 按档位自动加严：小版本基础档、稍大版本加 full 档、大版本再加 release 档。

## 从源码构建

```bash
git clone https://github.com/lyinet/gecheng.git
cd gecheng
pnpm install          # 安装全部工作区依赖（含 Rust/Cargo 工作区）
pnpm dev              # 本地开发：起 Vite + Tauri 桌面窗口
pnpm check            # 一键本地门禁（按本版档位自动选档，失败即停）
pnpm package:build    # 打 macOS arm64 安装包（内部执行 tauri build --target aarch64-apple-darwin）
```

本机需要与 `rust-toolchain.toml` 一致的 Rust 工具链（当前 `1.100.1`）、`pnpm` 10 与 Node.js；门禁第一步会校验版本号一致性与工具链版本，不一致直接失败。测试版安装包只做免费 ad-hoc 签名、无公证，打开方式见首包随附的试玩须知。

## 参与贡献

欢迎提交 Issue 与 Pull Request。开工前请先读 [`docs/roadmap.md`](docs/roadmap.md) 本版验收与 [`docs/decisions.md`](docs/decisions.md)：已冻结的口径若要改，先加一行决策再随版本落地。各角色在自己的分支工作（如 `dev/<版本号>-<角色>`），提交前跑 `pnpm check` 全绿，不提交密钥、token、个人邮箱与本机绝对路径。

## 许可证

[MIT](LICENSE) © lyinet
