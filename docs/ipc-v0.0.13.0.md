# 格城 0.0.13.0 AI 模型设置与顾问自由提问 IPC 补充

配合[市政顾问 IPC](ipc-v0.0.11.0.md)使用。玩家可从顶栏「设置」选择厂商、保存模型配置、测试连接并查看今日用量。
月结时人口达到 100 人，解锁首个人口里程碑（MS1）后，顶栏显示「AI 顾问」入口。打开抽屉即可自由提问。
模型可用时展示模型摘要，未配置或调用失败时安静回退到本城的规则摘要，角标标明当前模式。

## 命令与请求

桌面和浏览器共用 [SimBridge](../packages/shared-protocol/src/bridge.ts) 方法。最后一列为 Promise 解析后的类型，
字段见[生成的 TypeScript 类型](../packages/shared-protocol/src/generated.ts)。

| SimBridge / MockSimBridge | Tauri 命令 | HTTP 方法与路由 | 返回类型 |
| --- | --- | --- | --- |
| `aiGetConfig()` | `ai_get_config` | GET 或 POST `/api/ai_get_config` | `AiConfigView` |
| `aiSetConfig(request)` | `ai_set_config` | POST `/api/ai_set_config` | `AiConfigView` |
| `aiClearKey()` | `ai_clear_key` | POST `/api/ai_clear_key` | `AiConfigView` |
| `aiTestConnection()` | `ai_test_connection` | POST `/api/ai_test_connection` | `AiConnectionTestResult` |
| `aiUsageToday()` | `ai_usage_today` | GET 或 POST `/api/ai_usage_today` | `AiUsageToday` |
| `aiCityQuotaStatus()` | `ai_city_quota_status` | GET 或 POST `/api/ai_city_quota_status` | `AiCityQuotaStatus` |
| `advisorFreeQuestion(request)` | `advisor_free_question` | POST `/api/advisor_free_question` | `AdvisorFreeQuestionResponse` |

HTTP 保存配置和自由提问分别直接提交 `AiConfigUpdateRequest` 和 `AdvisorFreeQuestionRequest`。其余命令无业务参数。

| 情形 | 返回结果 |
| --- | --- |
| 正常处理，包括测试连接失败或自由提问回退 | HTTP 200，直接返回表中对象。调用方检查 `ok` 或 `mode` |
| 请求体无法解析、缺少必填字段或字段类型不符 | HTTP 400 `BadRequest` |
| 显式提交空串或全空白 Key、每日上限超出 0–200、问题去除首尾空白后不在 1–200 字内 | HTTP 400，`IpcError.code` 为 `invalid_argument`，`message` 说明原因 |

## 请求与响应字段

| 类型 | 字段与语义 |
| --- | --- |
| `AiProviderPreset` | 厂商预设为 `deepseek`、`qwen`、`doubao`、`gemini` 或 `custom`（自定义端点） |
| `AiProviderConfig` | `enabled` 为启用开关，`preset` 为厂商预设，`base_url` 和 `model` 分别为端点地址和模型名，`daily_limit` 为每日次数上限 |
| `AiConfigUpdateRequest` | `config` 为完整的 `AiProviderConfig`。可选字段 `api_key` 仅用于更新密钥，省略时保留原密钥 |
| `AiConfigView` | `config` 为当前的 `AiProviderConfig`，布尔字段 `key_configured` 表示是否已保存密钥。清除 Key 后保留模型配置 |
| `AiConnectionTestResult` | `ok` 表示是否成功。成功时以 `latency_ms` 给出毫秒延迟，失败时以 `reason` 给出 `AiFallbackReason` |
| `AdvisorFreeQuestionRequest` | `question` 为问题文本，`city_epoch` 为提交时的城市纪元。内核按去除首尾空白后的 Unicode 字符数校验 |
| `AdvisorFreeQuestionResponse` | `city_epoch` 标识请求纪元，`mode` 为 `AdvisorMode`，`answer` 为回答文本，回退时可带 `fallback_reason` |
| `AdvisorMode` | `remote_llm` 表示大模型模式，`local_rules` 表示本地规则模式 |
| `AiFallbackReason` | 连接测试与顾问共用的失败原因，枚举值见下表 |
| `AiUsageToday` | `date` 为本机日期（`YYYY-MM-DD`），`used_today` 为已用次数，`daily_limit` 为每日次数上限 |
| `AiCityQuotaStatus` | `city_id` 为城市标识，`tokens_used` 为累计 Token 数，`token_limit` 为该城上限，`exhausted` 表示额度是否已用完 |

## 网关与降级

网关向 `base_url` 追加 `/chat/completions`，按 OpenAI 兼容协议发起 POST 请求。一次调用总时限为 8 秒。
测试连接只要求远端返回 JSON 对象，不重试。自由提问读取 `choices[0].message.content`，该字符串须能解析成含非空 `summary` 的 JSON 对象。
成功时取去除首尾空白后的摘要，最多返回 300 字，角标为「大模型模式」。

| 情形 | `AiFallbackReason` | 顾问角标 |
| --- | --- | --- |
| 未启用模型或未配置 Key | `not_configured` | 本地规则模式 |
| 远端返回 401 或 403 | `auth_failed` | 本地规则模式 · 鉴权失败 |
| 今日次数用完或远端返回 429 | `daily_quota_exhausted` | 本地规则模式 · 额度用完 |
| 本城累计 Token 达到上限 | `city_quota_exhausted` | 本地规则模式 · 本城额度用完 |
| 端点不可用或连接断开 | `connection_failed` | 本地规则模式 · 连接失败 |
| 超过总时限 | `timeout` | 本地规则模式 · 超时 |
| 响应无法解析或回答缺少有效摘要 | `format_error` | 本地规则模式 · 格式错误 |

设置页连接成功时显示「连接成功 · 延迟 N ms」。失败时只显示原因，其中未配置显示「未配置」，每日额度耗尽显示「今日额度用完」。

## 额度与城市身份

- 每日次数上限为 0–200 的整数，默认 50。按本机自然日重置，测试连接也计次。未配置时直接返回，不消耗次数。
- 单城累计 Token 默认上限为 200000，按 `city_id` 分别记账，跨日保留。达到上限只影响本城，其他城市仍可在每日额度内使用模型。
- `new_city` 沿用原 `city_id`，因此新建城市不会清零该标识下的累计用量。回答是否仍适用于当前会话由 `city_epoch` 判定。

## 安全与纪元隔离

- 任何 IPC 响应（含错误）都不含 Key。配置视图只用 `key_configured` 表示密钥状态。设置页提交新的非空 Key 时自动启用模型，
  保存成功后清空密码框。密码框留空保存会省略密钥字段，删除已保存的密钥须使用「清除 Key」。
- 密钥以明文写入本机文件，权限为 `0600`。debug 构建使用 `ai-secrets.dev.json`，发布构建使用 `ai-secrets.json`。
  前端不把密钥写入 `localStorage` 或 `sessionStorage`。公用电脑请勿填写。
- 端点要求 HTTPS。仅 debug 构建允许对 `127.0.0.1`、`localhost`、`[::1]` 使用 HTTP。端点地址不得包含用户名、密码、查询串或片段。
- 内核在调用前和返回后核对纪元。切城或读档导致纪元变化时，旧请求仍返回请求中的 `city_epoch`，模式为 `local_rules`，
  `answer` 为空串，省略 `fallback_reason`。前端丢弃纪元不符的响应，也丢弃这种无原因的空白本地回答。新城不显示旧回答，角标恢复「本地规则模式」。

## 前端观测与双模浏览器验收

下表默认使用 `data-testid`，另注明的控件按标签或 CSS 选择器定位。

| 选择器 | 观测内容 |
| --- | --- |
| `settings-toggle`、`settings-drawer`、`settings-close` | 设置入口、AI 模型抽屉和关闭按钮 |
| 标签「厂商」「端点（base_url）」「模型名」「每日上限（0–200）」「启用大模型」 | 厂商、地址、模型、次数上限和启用开关 |
| `#ai-settings-key`（CSS）、`ai-key-status` | 密码框和「未配置」或「已配置」状态 |
| `ai-save-config`、`ai-test-connection`、`ai-clear-key` | 保存、测试连接、清除密钥。抽屉内的状态提示显示「已保存」、连接结果或「已清除 Key」 |
| `ai-usage-today` | 今日已用 N / M 次 |
| `advisor-toggle`、`advisor-drawer`、`advisor-close`、`advisor-mode-badge` | 顾问入口、抽屉、关闭按钮和模式角标 |
| `advisor-free-input`、`advisor-free-submit`、`advisor-free-answer` | 问题输入、提交、问题与回答文本 |
| `btn-lobby-new`、`lobby-city-name`、`lobby-map-coastal_plain`、`btn-lobby-create` | 从大厅建城 |
| `btn-open-lobby`、`lobby-return-confirm`、`btn-lobby-return-confirm` | 返回大厅，出现确认框时确认返回 |

用 Playwright 运行[双模 E2E 规格](../tests/e2e/specs/v00130-ai-gateway.spec.ts)。两种模式都验证保存后的页面、表单和两类浏览器存储，
核对连接计次、清除后回退和切城清空回答。大厅场景在对应入口追加 `&lobby=1`。

每座新城都要先解锁 MS1 才能打开顾问。Mock 注入人口 100、里程碑掩码为 1 的首月结算帧。
真内核在平地和滨海平原都使用第 30 行（`y = 30`）的道路连接煤电厂、水塔与 10 格住宅，避开西北山地。
以 4 倍速推进到至少 300 Tick 后暂停，核对 `milestone_mask & 1` 并等待浏览器收到暂停帧。若出现 MS1 横幅，先将其关闭。
在途提问场景在第二座城建好后放行旧响应，核对旧纪元与空回答，再解锁新城顾问，确认没有旧回答且角标为「本地规则模式」。

- **Mock** 默认不设置 `SIMCITY_BROWSER_HTTP`，打开 `index.html?e2e=1`。[Mock 桥](../packages/shared-protocol/src/mock-bridge.ts)
  配置后测试连接固定返回 12 ms 并增加一次今日用量。自由提问固定给出本地规则回答和 `not_configured`，不访问外部模型。
- **真内核 HTTP** 启动专用 debug 版 `sim_http`，设置独立的 `SIMCITY_SAVE_DIR` 和 `SIMCITY_AI_DIR`。让服务和测试进程使用相同的目录与端口，
  并在测试进程设置 `SIMCITY_BROWSER_HTTP=1`。入口为 `index.html?backend=http`，端口取 `SIMCITY_HTTP_PORT`（默认 8787）。
  服务未指定 AI 目录时会使用存档目录。每项用例前后都会重置城市、清除 Key，请勿指向日常使用的目录。

真内核规格在 `127.0.0.1` 随机端口启动本地模型服务，检查配置查询和页面收到的 API 响应，验证模型摘要、401、429、断连、非 JSON、超时和切城后的迟到响应。
测试进程设置了 `SIMCITY_AI_DIR` 时，还会临时将 `ai-quota.dev.json` 中当前城市的累计用量调到上限，核对角标及远端调用次数，随后恢复原文件内容。
