# 格城 0.0.14.0 本地试玩统计与诊断包导出 IPC

本文记录本地试玩统计、桌面端诊断包导出，以及 `sim_http` 的 HTTP 导出接口。
诊断包只在用户明确选择保存位置后写入本机。浏览器接口不能把路径传给后端。

## 本地试玩统计

统计文件名为 `playtest-metrics.json`。文件位于 AI 目录，AI 目录由
`SIMCITY_AI_DIR` 指定，未指定时使用存档目录。文件只存本机，不通过网络上报，
不含 Key、城市名或存档正文。

文件顶层使用 `schema_version: 1`，并以 `sessions` 数组保存试玩会话。每个会话包含
以下字段。

| 字段 | 含义 |
| --- | --- |
| `started_on` | 会话开始日期，使用本地日期 `YYYY-MM-DD` 格式 |
| `duration_real_seconds` | 现实时间累计秒数 |
| `duration_ticks` | 模拟 Tick 累计数 |
| `first_resident` | 首次出现居民时的现实秒数与 Tick 数，未出现时为空 |
| `first_monthly_profit` | 首次月度盈利时的现实秒数与 Tick 数，未出现时为空 |
| `bankruptcy_count` | 破产次数 |
| `ai_calls_remote` | 远程 AI 调用次数 |
| `ai_calls_local` | 本地 AI 调用次数 |
| `proposals_shelved` | 搁置提案次数 |
| `key_configured` | 会话中是否配置过调用凭据 |

写入采用临时文件加原子替换。读取或解析发现文件损坏时停止继续写入，避免覆盖原始
内容。统计模块只使用本地文件系统，不建立网络上报路径。

## Tauri 命令

`diag_export(target_path)` 要求 `target_path` 是绝对文件路径，并返回写入诊断包的
字节数。目标目录必须存在且可写。

`diag_choose_export_path` 返回 `chosen` 和绝对 `path`，或者返回 `cancelled`。默认
文件名为 `gecheng-diagnostics.zip`。macOS 使用 `osascript`，Linux 使用 `zenity`。
保存对话框不可用、取消选择或目标路径无效时不会静默写入默认位置。

## HTTP 接口

客户端向 `POST /api/diag_export` 发送的请求体必须是空对象 `{}`。客户端不能指定本机
路径，选中的路径只在服务端进程内使用。

成功响应为状态码 200 和 `{"status":"saved","bytes":...}`。取消响应为状态码 200
和 `{"status":"cancelled"}`。错误响应使用固定错误码和状态码。

| 错误码 | 状态码 | 含义 |
| --- | ---: | --- |
| `invalid_argument` | 400 | 请求体不是空对象，或目标路径无效 |
| `diag_scan_aborted` | 422 | 诊断包安全扫描命中并中止 |
| `diag_dialog_unavailable` | 500 | 系统保存对话框不可用 |
| `diag_export_failed` | 500 | 导出或写入失败 |

响应正文不包含本机目标路径。

## ZIP 内容与扫描

诊断包使用 ZIP 的 stored 格式。固定条目包括 `manifest.json` 和
`saves-checksums.json`。有可用日志时，日志按 `logs/0001.log`、`logs/0002.log` 的
形式编号命名并逐条脱敏。没有可用日志时写入 `logs/README.txt`。存在本地试玩统计文件
时加入 `playtest-metrics.json`。`sim_http` 的 HTTP 导出不读取日志目录，因此不会加入
日志文件。存档清单使用稳定标识和校验信息，不写槽位名。

安全扫描覆盖条目名、条目内容和最终生成的 ZIP 字节。扫描命中时只记录日志类别，
不会把敏感原文写入界面提示。扫描中止后不留下目标文件。

保存对话框取消时不写文件。对话框不可用或目标路径无效时返回错误，也不会静默写入
默认位置。

## 设置页提示

设置抽屉使用固定提示文案。

- 成功时显示“诊断包已导出”。
- 取消时显示“已取消导出诊断包”。
- 安全扫描中止时显示“诊断包未通过安全检查，已停止导出”。
- 其他失败时显示“诊断包导出失败”。
- 请求进行中按钮显示“导出中…”。

## 双模 E2E 覆盖

当 `SIMCITY_BROWSER_HTTP` 不为 `1` 时，E2E 使用 `?e2e=1` 打开 Mock 模式，并覆盖
成功、取消和扫描中止提示。当其为 `1` 时，E2E 使用 `index.html?backend=http` 打开
真内核 HTTP 模式，覆盖保存、取消、扫描中止、对话框不可用、ZIP 内容以及直接调用
`POST /api/diag_export` 的请求校验和响应。

Linux 真内核 E2E 可把 `tests/e2e/fixtures/diag-zenity` 放在 `PATH` 最前面，并设置
以下环境变量。

- `GECHENG_E2E_DIAG_MODE_FILE` 指向模式文件。内容为 `saved`、`cancelled` 或
  `unavailable`，文件不存在时按 `saved` 处理。
- `GECHENG_E2E_DIAG_TARGET` 指定 `saved` 模式输出的绝对文件路径。

替身脚本在 `saved` 模式向标准输出写出目标路径并以 0 退出，在 `cancelled` 模式不
输出并以 1 退出，在 `unavailable` 或其他模式下以 2 退出。该替身只用于 E2E，不增加
生产路径的环境变量开关。
