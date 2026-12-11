# 「模拟城市」桌面端首版技术选型与系统架构方案（轻量化测试版 + AI 玩法终版）

- **文档版本**：v3.1（轻量化测试版 + 首版 AI 结合方案拍板冻结）
- **责任人**：架构师
- **产品定位**：低成本可玩测试作品（桌面端 macOS / Windows，从零新建仓库，纯本地单机优先 + 客户端直配轻量商用大模型）
- **关联产品文档**：`simcity/docs/product-plan.md`（同步按轻量化 2D 风格 + 首版三大 AI 玩法对齐）

---

## 0. 已拍板技术决策与低成本红线（v3.1 冻结）

以下技术口径已由 Gao Fei 正式锁定，全面否决重型引擎（UE5）、外部 3D 建模管线与自建云端代理，以**最低成本、最快速度跑出含特色 AI 玩法的可玩测试版**为第一原则：

| 决策项 | 最终拍板结论 | 低成本与工程落地价值 |
| :--- | :--- | :--- |
| **1. 桌面壳层与模拟内核** | **Tauri 2 + Rust** | Rust 原生承载城市模拟引擎（`crates/sim-core`）、本地原子存档与 AI 网关；安装包 ~12–18MB、`cargo test` 毫秒级完成 10 年确定性模拟回归。 |
| **2. 视觉与渲染方案** | **Three.js 轻量级 2D 风格（正交相机 + 极简扁平/几何微缩风）** | 采用 `OrthographicCamera` 正交视角 + 程序化极简几何体/平面贴图（**零 `.glb`/3D 建模资产成本**），保留 GPU 合批性能。 |
| **3. UI 面板层** | **React 19 + TypeScript + Tailwind + Zustand** | 高信息密度建造栏、财政报表、AI 顾问与舆情提案弹窗开发效率最高，前后端通过自动生成的强类型契约解耦。 |
| **4. 数据与联网形态** | **本地单机优先 + P0 仅预留云存档元数据契约** | P0 **不部署任何远端服务端、零服务器费用**；`.simsave` 与 `SaveRepository` 预留云同步字段（`cityId`/`revision`/`checksum`），P1 按需上线云同步。 |
| **5. 核心玩法基调** | **轻硬核经典平衡流** | 保留真实财政、税率、地价与污染博弈；水塔沿道路自动供水、电站沿相邻/道路/高压线供电；P0 默认 `64×64` 地图、不开强制随机灾害。 |
| **6. 首版 AI 玩法与接入** | **AI 市政顾问 + AI 市民舆情与提案 + AI 算力都市建筑（客户端直配 Key）** | 统一 OpenAI Chat Completions 兼容协议（支持 DeepSeek/通义千问/豆包/Gemini Flash 等轻量商用模型）；**无 Key / 断网 / 超时自动无感回退本地规则模板**，零代理服务器成本。 |

**五项架构与成本铁律：**
1. **零引擎授权费**：全栈 MIT / Apache-2.0 开源（Tauri 2、Rust、Three.js、React）。
2. **零 3D 美术建模费**：不引入 `.glb/.fbx` 建模管线，全部 20 组左右 P0 建筑（含 2 组 AI 特色建筑）由 JSON `visualSpec` 驱动程序化几何块 + 扁平色板 + Canvas 纹理生成。
3. **零服务器运维费**：P0 无云存档服务端、无 AI 中转代理，大模型请求由客户端直连用户自配的商业 API。
4. **内核纯净与确定性铁律**：`crates/sim-core` 严禁任何网络 IO 或 LLM 调用；所有外部非确定性 LLM 建议/提案必须经过**白名单校验 + 玩家确认**后转为确定性 `SimCommand` 进入内核与回放流。
5. **敏感信息隔离**：用户 API Key 仅存本机独立配置/钥匙串，**严禁写入 `.simsave` 存档文件**或明文打入诊断日志。

---

## 1. 选型演进归档与核心权衡

| 方案 | 授权与资产成本 | 模拟性能 | HUD 面板效率 | 安装包 | 本次决策结论 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Tauri 2 + Rust + Three.js（正交轻量 2D）+ 客户端直配 LLM（终选）** | **极低（零建模、零服务端、全开源）** | **极强（Rust 原生）** | **极高（React）** | ~15MB | **已拍板**：兼顾低成本测试、AI 玩法差异化与原生算力 |
| Tauri 2 + Three.js（低多边形 3D `.glb`） | 中（需 20 套 3D 模型） | 强 | 极高 | ~20MB | 放弃：测试版无需承担 3D 建模成本 |
| Unreal Engine 5 原生客户端 | **极高（隐性研发/硬件/美术成本）** | 极强 | 中低 | 数百 MB+ | **已否决**：过重，违背低成本测试定位 |
| Electron + PixiJS 8 | 低 | 中（JS Worker） | 极高 | ~130MB | 备选归档：包体偏大，Rust 内核算力与安全隔离更优 |

---

## 2. 核心架构分层设计（Rust 内核 + AI 网关 + Three.js 正交 2D）

系统采用**“Rust 确定性模拟内核 + Rust 轻量 AI 网关 + Three.js 轻量 2D 视图 + React HUD”**四模块解耦架构，物理隔离确定性模拟与非确定性 LLM 调用。

```mermaid
flowchart TB
    subgraph Frontend["前端视图与交互层 (WebView · React 19 + TypeScript + Three.js)"]
        HUD["React HUD 面板 (建造栏 / 财政报表 / 5步指引 / AI顾问抽屉 / 市民热搜与提案弹窗 / AI模型设置)"]
        Renderer["Three.js 正交 2D 渲染器 (OrthographicCamera · InstancedMesh · 程序化建筑 · 白模热力图 · 推荐选址高亮)"]
        Bridge["SimBridge & AiBridge (invoke 指令 / Channel 增量与二进制热力层)"]
    end

    subgraph RustBackend["本地桌面壳层与核心服务 (Tauri 2 · Rust)"]
        IPC["Tauri Command & Channel IPC 接口层 (ts-rs 自动导出 TS 类型)"]
        Loop["独立模拟线程 (10Hz 固定步长 · 暂停/1x/2x/4x)"]
        Core["crates/sim-core (纯净零 IO: 网格 + 含AI建筑表 + 管网/RCI/满意度/财政/限时政策Buff + PRNG)"]
        Save["SaveRepository 本地实现 (原子写盘 .simsave + SHA-256 + 5份自动存档轮转)"]
        AiGW["crates/ai-gateway (OpenAI兼容客户端 + Schema白名单校验 + 超时流控 + 本地规则模板回退)"]
        Secret["本机安全配置 (ai-secrets.json / OS Keyring，与存档严格隔离)"]
    end

    LLM["外部轻量商用大模型 API (DeepSeek / 通义千问 / 豆包 / Gemini Flash)"]

    HUD -->|"1. SimCommand / 确认提案或顾问草案"| Bridge
    Renderer -->|"1. 地块建造/拆除 SimCommand"| Bridge
    Bridge -->|"Tauri invoke()"| IPC
    IPC --> Core
    Loop --> Core
    Core -->|"2. RenderDelta + HudSnapshot (10Hz)"| IPC
    IPC -->|"Tauri Channel + 按需 Uint8Array 热力层"| Bridge
    Bridge --> Renderer
    Bridge --> HUD
    IPC <-->|"3. 本地存读档"| Save
    IPC -->|"4. 提取轻量 CityAiContext (<600 tokens)"| AiGW
    AiGW <-->|"读取 Key/Model"| Secret
    AiGW -.->|"HTTPS (无Key/超时则回退本地模板)"| LLM
    AiGW -->|"结构化白名单 JSON"| IPC
```

### 2.1 Rust 模拟内核（`crates/sim-core`）
- **纯净零 IO 设计**：独立 Rust Crate，**不依赖 Tauri、不依赖网络/文件系统、不依赖异步运行时**，`cargo test` 1 秒内即可无渲染快进 10 个游戏年（36,000 Tick）完成确定性回归。
- **内存与算力**：`64×64` 网格单层仅 4KB，连续扁平 `Vec<u8>`/`Vec<i32>` 内存布局，单 Tick 耗时 `< 0.5ms`（基线 `≤ 8ms`）；货币全程 `i64` 整数杜绝浮点漂移与 `NaN`。
- **单 Tick 确定性管线（10Hz，10 Tick = 1 游戏日，30 日 = 1 游戏月）**：
  1. `apply_commands`：执行建造、拆除、调税、调拨款及**玩家已确认的提案抉择（`ResolveProposal`）或顾问动作**；国库 `≤ 0` 禁用付费建造但保留自救操作。
  2. `update_utility_networks`（脏标记触发）：水塔沿连通道路 BFS 伴随供水；燃煤电站沿相邻建筑/道路/高压线 BFS 供电（按拨款比例折算上限），重点支撑高耗电的 AI 算力中心。
  3. `update_land_value_and_pollution`（每日）：计算水体/公园加成与工业/煤电污染场。
  4. `step_zone_growth`（每日）：驱动 R/C/I 区划施工 → Lv1 → Lv2/Lv3，或恶化超 2 月转 `abandoned`。
  5. `update_demographics_and_happiness`（每日）：统计人口、岗位、失业率、AI 自动化工厂就业替代修正、生效中的提案限时 Buff、RCI 需求（-100..+100）与 5 维满意度（税率、水电、污染、就业、公园）。
  6. `settle_monthly_economy`（每月）：结算 `R/C/I 税收 + AI 算力建筑高额税收 - 设施维护费 + 限时政策修正`，扣减限时 Buff 剩余月数并写入 12 个月历史曲线。

### 2.2 轻量商用大模型接入层（`crates/ai-gateway` · Rust 侧）
- **为什么放在 Tauri 2 Rust 侧而非前端**：
  1. 彻底规避浏览器/WebView 的 **CORS 跨域限制**，直连各类 OpenAI 兼容商源无需自建中转代理；
  2. API Key 不经过前端内存与 DevTools，降低泄露风险；
  3. 统一在 Rust 侧实现超时控制、单飞去重（in-flight dedup）、Token/次数预算保护与强类型 Schema 校验。
- **兼容协议与预置模板**：
  - 统一实现 **OpenAI Chat Completions 兼容协议**（`POST {base_url}/chat/completions`，开启 `response_format: { "type": "json_object" }`）。
  - 内置轻量商用模型快速模板（用户仅需填 Key 即可用，也支持完全自定义 `base_url` + `model`）：
    - `DeepSeek`（`deepseek-chat`）
    - `通义千问`（`qwen-turbo` / `qwen-plus`）
    - `火山方舟/豆包`（自定义 Endpoint ID）
    - `Google Gemini`（OpenAI 兼容端点 + `gemini-2.5-flash`）
  - 设置页提供「测试连接」按钮，并返回延迟与可用状态；API Key 独立保存在应用数据目录的受限文件 `ai-secrets.json`（可选 OS Keyring），**绝不写入 `.simsave` 存档**，导出诊断日志时自动脱敏。
- **容错、节流与无感降级（三道防线）**：
  1. **紧凑上下文（< 600 tokens）**：每次调用仅从 `sim-core` 抽取聚合摘要 `CityAiContext`（财政、RCI、5 维满意度、Top 3 缺口/污染热点坐标、空地概况），绝不发送全量 4096 格网格，既省钱又提速。
  2. **严格白名单校验与数值夹紧**：LLM 返回文本必须反序列化为 Rust 强类型结构；任何不在白名单枚举内的动作/效果直接丢弃，数值参数按安全上下界强制 `clamp`；若 JSON 解析失败最多静默重试 1 次。
  3. **预算控制与自动本地回退**：
     - 请求超时：顾问 `8s`、舆情提案 `10s`；同类请求单飞防并发连点；
     - 频率与费用护栏：舆情提案冷却 `≥ 2` 个游戏月（且至少间隔真实时间 60 秒），设置页支持配置「单日最大调用次数（默认 50 次）」；
     - **零阻塞回退**：当未配置 Key、断网、超额、超时或解析失败时，自动无感切到 `LocalRuleFallback`（基于确定性指标阈值匹配预置诊断文案与提案库），并仅在面板角落给出柔和状态徽标（如“本地规则模式”），不弹窗打断游玩。

### 2.3 首版三大 AI 玩法端到端闭环设计

1. **AI 市政顾问（主动触发 · 建议不越权）**
   - 玩家打开顾问抽屉（可点快捷诊断按钮或输入自然语言问题）→ `ai-gateway` 携带 `CityAiContext` 请求 LLM → 返回 `AdvisorResponse`（诊断结论 + 最多 3 条受限白名单动作草案 `AdvisorActionDraft`，仅允许：`SetTaxRates`、`SetBudget`、`HighlightTile(x, y, reason)`）。
   - **安全执行闭环**：所有动作先在 UI 卡片展示「改动前 → 改动后」预览；点击「高亮查看」直接触发 Three.js 飞镜与选址光环；点击「确认执行」才派发标准 `SimCommand` 进入 `sim-core`。
2. **AI 市民舆情与动态提案（低频异步 · 确定性落盘）**
   - 在月结或关键状态越阈（如连续赤字、污染 > 70、AI 工厂导致失业率 > 18%、电力紧张）且满足冷却条件时，壳层异步触发 `ai-gateway` 生成 2–3 条拟真市民热搜/快报 + 1 条二选一市政提案（`CityProposal`）。
   - 提案选项效果严格绑定白名单枚举 `ProposalEffect`（如一次性国库增减 `[-5000, +5000]`、分类税率/满意度限时修正、持续 `3–6` 个游戏月）。
   - **确定性回放保障**：玩家点击选项 A/B 后，前端将**已解析并校验好的具体效果参数**封装为 `SimCommand::ResolveProposal { proposal_id, title, effects }` 提交给 `sim-core` 生效并记入存档与回放指令流；测试或回放时直接重放该指令，完全脱离 LLM。
3. **AI 算力都市特色建筑（纯数据驱动入核）**
   - 在 `packages/game-data/buildings.json` 与 `crates/sim-core` 中直接扩展两类 AI 时代特色设施，与普通工业/电站形成策略博弈：
     - **算力中心（`ai_compute_center`，2×2）**：高建造成本、**极高耗电**、极低污染、提供高额财政税收与少量高薪岗位；倒逼玩家合理规划电网与电力拨款。
     - **AI 自动化工厂（`ai_auto_factory`，2×2）**：高税收、高工业产出、中高耗电、中等污染，但**岗位需求极低并对周边/全局附带“就业替代”负面影响**；在提升税收的同时推高失业率，进而自然触发“AI 市民舆情与再就业提案”，串联全部三大 AI 玩法！

### 2.4 Rust 与 TS/Three.js 通信协议与渲染方案
- **类型单一真相源**：`crates/sim-protocol` 定义全部模拟与 AI 协议结构，通过 `ts-rs` 自动导出 `packages/shared-protocol/src/generated.ts`。
- **IPC 通道**：
  - 模拟指令下行：`invoke<CommandResult>('sim_dispatch', { cmd })`；
  - 模拟状态上行：Tauri 2 `Channel` 每 100ms 仅推送 `HudSnapshot` + 脏 `RenderDelta`；热力层按需 `invoke('sim_get_overlay_bytes', { layer })` 返回 4KB `Uint8Array` 直写 Three.js `DataTexture`；
  - AI 异步调用：`invoke<AdvisorResponse>('ai_ask_advisor', { question })`、`invoke<BuzzAndProposal>('ai_poll_city_buzz')`、`invoke<AiTestResult>('ai_test_connection')`。
- **Three.js 正交 2D 轻量渲染（零 `.glb` 资产）**：
  - `OrthographicCamera` 固定 2D 等距斜角（平移/缩放/可选 90° 四向离散旋转/一键回正/飞镜定位）；
  - 道路采用 1 张 512×512 程序化 Canvas 4-bit 路网图集；全部 ~20 组建筑由 `visualSpec` 程序化组合基础几何块 + 扁平色板（含算力中心蓝白机柜阵列、AI 自动化工厂灰橙机械轮廓），统一 `InstancedMesh` 合批；热力图一键切换白模叠加 `DataTexture`。

---

## 3. 核心数据模型与协议草案

### 3.1 模拟内核扩展模型（`crates/sim-core`）

```rust
// 建筑静态配置扩展（支持 AI 算力特色建筑与程序化 2D 外观）
pub struct BuildingDef {
    pub def_id: String,               // 新增 "ai_compute_center", "ai_auto_factory"
    pub category: BuildingCategory,   // Residential | Commercial | Industrial | Utility | Civic | Park | AiTech
    pub footprint: (u8, u8),
    pub build_cost: i64,
    pub monthly_upkeep: i64,
    pub bonus_monthly_tax: i64,       // 特色建筑额外月度固定/附加税收（如算力中心、AI 工厂）
    pub power_delta: i32,             // 算力中心为大额负数
    pub water_delta: i32,
    pub max_residents: u32,
    pub max_jobs: u32,
    pub job_displacement: u32,        // AI 自动化工厂带来的就业替代惩罚基数
    pub pollution_emit: u8,
    pub land_value_bonus: i8,
    pub visual_spec: ProceduralVisualSpec, // 程序化几何块与色板描述，零 .glb
}

// 提案产生的限时政策修正（写入 .simsave，保证存读档与确定性回放一致）
pub struct ActivePolicyModifier {
    pub id: String,
    pub title: String,
    pub effect: ProposalEffect,
    pub remaining_months: u8,         // 每月结算递减，归 0 自动移除
}
```

### 3.2 AI 网关与白名单协议（`crates/sim-protocol`，自动导出 TS）

```rust
// 客户端直配模型配置（api_key 仅存本地 ai-secrets.json，绝不入存档）
pub struct AiProviderConfig {
    pub enabled: bool,
    pub preset: String,               // "deepseek" | "qwen" | "doubao" | "gemini" | "custom"
    pub base_url: String,
    pub model: String,
    pub daily_call_limit: u32,        // 默认 50，防误刷费用
}

// 送给 LLM 的压缩城市上下文（< 600 tokens）
pub struct CityAiContext {
    pub city_name: String,
    pub year: u32,
    pub month: u8,
    pub treasury: i64,
    pub last_month_net: i64,
    pub population: u32,
    pub unemployment_pct: u8,
    pub happiness: u8,
    pub happiness_factors: [i8; 5],   // [税率, 水电, 污染, 就业, 公园]
    pub rci_demand: [i8; 3],
    pub power_ratio_pct: u16,
    pub water_ratio_pct: u16,
    pub ai_building_counts: (u16, u16), // (算力中心数, AI工厂数)
    pub top_alerts: Vec<String>,      // 最多 5 条当前预警摘要
    pub hotspot_tiles: Vec<(u16, u16, String)>, // 最多 5 个问题或推荐空地坐标
}

// AI 市政顾问受限白名单动作草案（需玩家点击确认后才转 SimCommand）
pub enum AdvisorActionDraft {
    SetTaxRates { r: u8, c: u8, i: u8, reason: String },            // 强制 clamp 0..=20
    SetBudget { power: u8, water: u8, civic: u8, reason: String },  // 强制 clamp 0..=100
    HighlightTile { x: u16, y: u16, label: String },                // 仅飞镜高亮，不改内核状态
}

pub struct AdvisorResponse {
    pub source: AiSource,             // Llm | LocalFallback
    pub summary: String,
    pub actions: Vec<AdvisorActionDraft>, // 最多 3 条
}

// AI 市民舆情与二选一提案（数值效果严格限定在白名单枚举与安全上下界）
pub enum ProposalEffect {
    TreasuryDelta(i64),               // 强制 clamp -5000..=5000
    HappinessTempBonus { delta: i8, months: u8 }, // delta: -10..=10, months: 1..=6
    TaxIncomeMultiplierPct { pct_delta: i8, months: u8 }, // -15..=+15%
    EmploymentTempBonus { jobs_delta: i32, months: u8 },  // 应对 AI 工厂失业的再培训补贴
}

pub struct ProposalOption {
    pub label: String,
    pub description: String,
    pub effects: Vec<ProposalEffect>, // 最多 2 项白名单效果
}

pub struct CityProposal {
    pub proposal_id: String,
    pub title: String,
    pub background: String,
    pub option_a: ProposalOption,
    pub option_b: ProposalOption,
}

pub struct BuzzAndProposal {
    pub source: AiSource,             // Llm | LocalFallback
    pub headlines: Vec<String>,       // 2–3 条市民热搜快报
    pub proposal: Option<CityProposal>,
}
```

### 3.3 存档格式（`.simsave`）更新要点
- 在 v3.0 基础上新增 `activeModifiers: ActivePolicyModifier[]` 与 `aiProposalHistory: string[]`（防重复触发同提案），其余 `schemaVersion`、`cityId (UUID)`、`revision`、`checksum`、`meta.updatedAt`（P0 云存档契约预留）保持不变。
- **硬性校验**：存档序列化器不包含任何 `AiProviderConfig` 或 `api_key` 字段，分享/上传 `.simsave` 绝无 Key 泄露风险。

---

## 4. 仓库目录结构规范与六人协作分工

### 4.1 精简 Monorepo 目录结构（Cargo Workspace + pnpm Workspace）

```text
simcity/
├── docs/
│   ├── product-plan.md                # 产品规划与玩法方案（产品经理）
│   ├── tech-architecture.md           # 本文档 v3.1（架构师）
│   └── cloud-save-contract.md         # P0 冻结的云存档元数据与 REST 契约（架构师/后端）
├── crates/                            # 【后端工程师负责 · Cargo Workspace】
│   ├── sim-protocol/                  # SimCommand / StateDiff / SaveSchema / AI 协议 + ts-rs 导出
│   ├── sim-core/                      # 纯净零 IO 确定性模拟内核（含 AI 建筑与限时 PolicyModifier）
│   └── ai-gateway/                    # OpenAI 兼容客户端、JSON Schema 白名单校验、流控与本地规则回退
├── packages/
│   ├── shared-protocol/               # 【架构师维护】自动生成的 TS 类型 + SimBridge / AiBridge 抽象
│   ├── game-data/                     # 【产品/后端协同】~20 组建筑（含算力中心/AI工厂）数值与 visualSpec JSON
│   └── renderer/                      # 【前端工程师负责】Three.js 正交 2D 渲染器、程序化建筑、白模热力图、选址高亮
├── apps/
│   └── desktop/                       # 桌面端主应用（Tauri 2）
│       ├── src/                       # 【前端工程师负责】React 19 HUD、AI 顾问抽屉、舆情提案弹窗、模型 Key 设置页
│       └── src-tauri/                 # 【后端/运维协同】Tauri 2 壳层、模拟线程、原子存档、ai-secrets 隔离存储
├── tests/
│   └── e2e/                           # 【测试工程师负责】Playwright 主链路 + AI 离线降级与提案交互 E2E
├── scripts/                           # 【运维工程师负责】类型生成同步、双平台打包脚本
├── .github/workflows/                 # 【运维工程师负责】CI（cargo test + typecheck + vitest）与 CD（dmg/msi）
├── Cargo.toml
├── package.json
└── pnpm-workspace.yaml
```

### 4.2 六人角色分工与 MVP 硬验收基线

| 角色 | 核心负责范围 | 硬验收基线（MVP Gate） |
| :--- | :--- | :--- |
| **架构师** | `sim-protocol` ↔ `shared-protocol` 自动导出、AI 白名单边界与 `SaveRepository` 契约 | 确保零类型漂移、`sim-core` 零网络 IO、API Key 零入存档、零 P0 服务器成本。 |
| **后端工程师** | `crates/sim-core` + `crates/ai-gateway` + `src-tauri` | `cargo test` 10 年（36,000 Tick）含提案回放 100% 确定性；单 Tick `< 2ms`；存读档 `< 30ms`；AI 网关通过断网/畸形 JSON/越界数值单测 100% 安全降级。 |
| **前端工程师** | `packages/renderer`（Three.js 正交 2D）+ `apps/desktop/src`（React HUD & AI 面板） | 零 `.glb` 完成 ~20 组程序化建筑（含算力中心/AI 工厂）；`64×64` 满建集显 `≥ 60 FPS`；AI 顾问预览确认、飞镜高亮与舆情提案弹窗体验流畅。 |
| **测试工程师** | Rust 回归 + AI 安全/降级测试 + 坏档测试 + Playwright E2E | 覆盖基础城建闭环 + 建算力中心/AI 工厂博弈 + 无 Key/断网回退 + 畸形 JSON 注入防护 + 含提案存档恢复 100% 通过。 |
| **运维工程师** | GitHub Actions CI/CD + macOS `.dmg` / Windows `.msi` 打包 | PR 自动跑 `cargo test`（含 `ai-gateway` Mock 测试）+ `typecheck + vitest`；Tag 自动产出 `< 25MB` 双平台安装包。 |
| **产品经理** | `docs/product-plan.md` + `game-data` 数值与 Prompt/本地模板验收 | 验收 10 分钟盈利体验、算力建筑数值博弈手感、AI 顾问/舆情提示词质量与本地回退文案。 |

---

## 5. 低成本测试版 4 周交付里程碑（含 AI 玩法）

1. **第 1 周（M0 骨架与契约）**：初始化 Cargo + pnpm Monorepo、Tauri 2 + Three.js + React 空壳、`ts-rs` 协议导出、`crates/ai-gateway` 骨架与 CI 流水线。
2. **第 2 周（M1 模拟闭环 + 极简可玩）**：`sim-core` 跑通道路/水电/RCI/财政/AI 特色建筑（算力中心、AI 自动化工厂）与 `ActivePolicyModifier` 10 年测试；Three.js 正交 2D 跑通 `64×64` 地形、道路 4-bit 拼接、基础建筑放置与防坏档存读档。
3. **第 3 周（M2 完整 P0 + 三大 AI 玩法联调）**：补齐 ~20 组程序化建筑外观、4 张白模热力图、财政报表与 5 步指引；上线 **AI 市政顾问（预览确认 + 飞镜高亮）、AI 市民舆情与二选一提案、模型 Key 直配页及无网本地规则回退**。
4. **第 4 周（M3 联合验收与打包）**：执行 MVP Gate（含 AI 断网/越界注入/10 年确定性回放/坏档恢复/集显 60 FPS 采样），产出 macOS / Windows 轻量测试安装包交付试玩。
