#!/usr/bin/env node
// 格城 macOS arm64 打包脚本（tech-architecture §11.1，只出 arm64 .dmg，ad-hoc 签名）。
// 用法：
//   node scripts/package.mjs build [--major] [--root <dir>]   构建并登记产物哈希
//   node scripts/package.mjs verify [--major] [--root <dir>]  只校验已有产物（大小/SHA-256/25MB 门禁）
// 门禁：.dmg < 25 MB（D-T-24）；非大版本超限只预警，大版本（--major）判失败（D-T-44）。
// 产物：artifacts/packages/格城-v<VERSION>-macos-arm64.dmg 与 SHA256SUMS。
import { existsSync, readFileSync, writeFileSync, mkdirSync, statSync, copyFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';

const args = process.argv.slice(2);
const cmd = args.includes('verify') ? 'verify' : 'build';
const MAJOR = args.includes('--major');
const rootIdx = args.indexOf('--root');
const ROOT = resolve(rootIdx >= 0 ? args[rootIdx + 1] : process.cwd());
const LIMIT_MB = 25;

function sh(c, a, cwd) {
  const r = spawnSync(c, a, { cwd: cwd ?? ROOT, encoding: 'utf8', timeout: 1800000 });
  return { status: r.status ?? 1, stdout: r.stdout ?? '', stderr: r.stderr ?? '', error: r.error ? String(r.error) : '' };
}
function fail(msg) { console.error(`package.mjs：${msg}`); process.exit(1); }

const versionText = readFileSync(join(ROOT, 'VERSION'), 'utf8').trim();
if (!/^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.test(versionText)) fail(`VERSION 不是四段号：${versionText}`);
const OUT_DIR = join(ROOT, 'artifacts', 'packages');
const dmgName = `格城-v${versionText}-macos-arm64.dmg`;
const dmgPath = join(OUT_DIR, dmgName);

function findBuiltDmg() {
  // 本仓库是 Cargo workspace，tauri build 的产物落在「仓库根 target/」下
  // （<target>/<triple>/release/bundle/dmg/*.dmg），不是 apps/desktop/src-tauri/target。
  // 同时兼容旧的 src-tauri/target 与自定义 CARGO_TARGET_DIR；找不到时报错会列出搜过的目录。
  const searchDirs = [];
  const push = (d) => { if (d && !searchDirs.includes(d)) searchDirs.push(d); };
  if (process.env.CARGO_TARGET_DIR) push(resolve(ROOT, process.env.CARGO_TARGET_DIR));
  push(join(ROOT, 'target'));
  push(join(ROOT, 'apps/desktop/src-tauri/target'));
  const found = [];
  const walk = (dir) => {
    if (!existsSync(dir)) return;
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p);
      else if (name.endsWith('.dmg')) found.push(p);
    }
  };
  for (const d of searchDirs) walk(d);
  found.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  return { dmg: found[0] ?? null, searchDirs };
}

function verify() {
  if (!existsSync(dmgPath)) fail(`产物不存在：${dmgPath}（先跑 node scripts/package.mjs build）`);
  const size = statSync(dmgPath).size;
  const mb = size / (1024 * 1024);
  const sha = createHash('sha256').update(readFileSync(dmgPath)).digest('hex');
  console.log(`安装包：${dmgName}`);
  console.log(`大小：${(size / 1024).toFixed(0)} KiB（${mb.toFixed(2)} MB）`);
  console.log(`SHA-256：${sha}`);
  const sumsPath = join(OUT_DIR, 'SHA256SUMS');
  if (existsSync(sumsPath)) {
    const line = readFileSync(sumsPath, 'utf8').split('\n').find((l) => l.includes(dmgName));
    console.log(line ? `SHA256SUMS 记录：${line.trim()}` : 'SHA256SUMS 无本版记录（build 时会写入）');
  }
  if (mb >= LIMIT_MB) {
    if (MAJOR) fail(`包体积 ${mb.toFixed(2)} MB 超过 ${LIMIT_MB} MB 门禁（大版本判失败）`);
    console.log(`⚠️ 包体积 ${mb.toFixed(2)} MB 超过 ${LIMIT_MB} MB：非大版本只预警（D-T-44）`);
  } else {
    console.log(`体积门禁通过（< ${LIMIT_MB} MB）`);
  }
  return sha;
}

function build() {
  const desktopDir = join(ROOT, 'apps/desktop');
  if (!existsSync(join(desktopDir, 'src-tauri/tauri.conf.json'))) {
    console.error('package.mjs：工程骨架未合入（缺 apps/desktop/src-tauri/tauri.conf.json），无法打包。');
    console.error('骨架合入后再跑本脚本；届时命令为 pnpm tauri build --target aarch64-apple-darwin。');
    process.exit(2);
  }
  const vc = sh('node', ['scripts/version.mjs', '--check']);
  process.stdout.write(vc.stdout);
  if (vc.status !== 0) fail('版本一致性校验失败，先修复再打包');
  // 先确认 apps/desktop 下能解析到根工作区安装的 @tauri-apps/cli（pnpm exec 会向上找到 workspace 根 .bin）。
  const tv = sh('pnpm', ['exec', 'tauri', '--version'], desktopDir);
  if (tv.status !== 0) {
    fail(`apps/desktop 下无法解析 @tauri-apps/cli（pnpm exec tauri 失败）：${(tv.stderr || tv.stdout).trim().slice(0, 200)}；请先在仓库根 pnpm install`);
  }
  console.log(`tauri-cli：${tv.stdout.trim()}`);
  console.log('开始构建 macOS arm64 安装包（pnpm tauri build --target aarch64-apple-darwin）…');
  const r = sh('pnpm', ['exec', 'tauri', 'build', '--target', 'aarch64-apple-darwin'], desktopDir);
  process.stdout.write(r.stdout);
  process.stderr.write(r.stderr);
  if (r.status !== 0) fail(`tauri build 失败（exit ${r.status}）`);
  const { dmg: built, searchDirs } = findBuiltDmg();
  if (!built) fail(`构建结束但没找到 .dmg，已搜索：${searchDirs.join('、')}`);
  mkdirSync(OUT_DIR, { recursive: true });
  copyFileSync(built, dmgPath);
  console.log(`已收集产物：${dmgPath}`);
  const sha = verify();
  const sumsPath = join(OUT_DIR, 'SHA256SUMS');
  const prev = existsSync(sumsPath) ? readFileSync(sumsPath, 'utf8') : '';
  const kept = prev.split('\n').filter((l) => l.trim() && !l.includes(dmgName));
  writeFileSync(sumsPath, [...kept, `${sha}  ${dmgName}`].join('\n') + '\n');
  console.log(`已写入 ${sumsPath}`);
  console.log('分发须知：ad-hoc 签名、无公证；试玩须知写明「系统设置 → 隐私与安全性 → 仍要打开」（D-V-07）。');
}

if (cmd === 'verify') verify(); else build();
