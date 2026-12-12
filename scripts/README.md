# scripts/（运维）

| 脚本 | 用途 | 依据 |
| :--- | :--- | :--- |
| `version.mjs` | 版本号读写与一致性校验：`show` / `bump d\|c\|b` / `set <A.B.C.D>` / `--check` | tech-architecture §3 |
| `check.mjs` | 一键本地门禁（`pnpm check`）：按档位自动加严，写 `artifacts/check/<VERSION>/report.md`；`--release-note` 发版前核对 | tech-architecture §4 |
| `release-note.mjs` | 生成迭代记录自动部分并更新 CHANGELOG（门禁通过后、打 tag 前） | tech-architecture §3.4 |
| `package.mjs` | macOS arm64 打包：`build` 构建并登记哈希，`verify` 只校验产物 | tech-architecture §11.1 |
| `smoke.mjs` | 真包冒烟：自动项（产物/哈希/体积/签名/版本）+ 人工清单登记 | tech-architecture §10.1 |

## 骨架合入后接进package.json（架构师）

根 `package.json` 的 scripts 加：

```json
{
  "check": "node scripts/check.mjs",
  "check:full": "node scripts/check.mjs --tier full",
  "check:release": "node scripts/check.mjs --tier release",
  "version:show": "node scripts/version.mjs show",
  "version:check": "node scripts/version.mjs --check"
}
```

另外两处注入由架构师方案实现，本目录只提供数据源：

- Rust 侧 `src-tauri/build.rs` 读根 `VERSION`，写入编译期环境变量 `SIMCITY_DISPLAY_VERSION`（四段号）与 `SIMCITY_SEMVER`（工程三段号）。
- 前端 Vite `define` 注入同名常量；界面只显示四段号，三段号只进日志头与诊断包（§3.3）。

## 待确认接线（骨架合入时定）

- `check.mjs` 第 6 步的 generated.ts 导出命令：设环境变量 `SIMCITY_GENERATED_EXPORT_CMD`（如 `cargo test -p sim-protocol` 的实际导出方式）。
- full 档的跑批与单 Tick 命令：设 `SIMCITY_SIMCLI_CMD`、`SIMCITY_TICK_CMD`。
- `package.mjs build` 的 Tauri CLI 入口：默认 `pnpm exec tauri build --target aarch64-apple-darwin`（`apps/desktop` 目录执行），骨架若不同需回改本文件。

## 0.0.0.1 本版验证记录

骨架合入前在本机验证过：`version.mjs show/bump/set/错误上限拒绝/--check`（缺工程文件记跳过；伪造四处工程文件时不一致被拦截、bump 后全同步）、`check.mjs` 基础档（版本步实跑、其余无对象步跳过、Key 扫描 0 命中并落报告）、`release-note.mjs` 在临时副本生成迭代记录与 CHANGELOG 并拒绝覆盖、`package.mjs verify` 对缺产物报错、`smoke.mjs --dry-run` 落清单。`package.mjs build` 的真实构建待骨架合入、测试门禁通过时实跑（本开发环境沙箱不可执行 pnpm，已如实记录）。
