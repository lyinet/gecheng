#!/usr/bin/env node
// 格城版本号脚本（tech-architecture §3.2，零依赖，Node 内置模块）。
// 唯一来源：仓库根 VERSION（一行四段号 A.B.C.D）。
// 工程三段号 = A.B.(C*1000+D)，校验 C<=64、D<=999；tag = v<A.B.C.D>。
//
// 用法：
//   node scripts/version.mjs show            打印四段号 / 三段号 / tag（默认）
//   node scripts/version.mjs bump d|c|b      按档位进位并同步工程文件三段号
//   node scripts/version.mjs set <A.B.C.D>   校验后写入（A 位变更须先经老板拍板）
//   node scripts/version.mjs --check         只读一致性校验（check.mjs 第 1 步）
// 可选：--root <dir> 指定仓库根（默认当前目录向上找 VERSION 的最近祖先，否则当前目录）。
import { existsSync, readFileSync, writeFileSync, mkdirSync, readdirSync } from 'node:fs';
import { join, dirname, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';

const MAX_C = 64;
const MAX_D = 999;

function findRoot(start) {
  let dir = resolve(start ?? process.cwd());
  for (;;) {
    if (existsSync(join(dir, 'VERSION'))) return dir;
    const parent = dirname(dir);
    if (parent === dir) return resolve(start ?? process.cwd());
    dir = parent;
  }
}

function parseVersion(text, source) {
  const raw = String(text).trim();
  const m = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(raw);
  if (!m) throw new Error(`${source} 不是四段版本号：${JSON.stringify(raw)}`);
  const segs = m.slice(1);
  for (const s of segs) {
    if (s.length > 1 && s.startsWith('0')) {
      throw new Error(`${source} 有前导零：${raw}（每段是不带前导零的整数，0 本身除外）`);
    }
  }
  const [A, B, C, D] = segs.map(Number);
  if (C > MAX_C) throw new Error(`${source} 的 C=${C} 超过上限 ${MAX_C}：${raw}`);
  if (D > MAX_D) throw new Error(`${source} 的 D=${D} 超过上限 ${MAX_D}：${raw}`);
  return { A, B, C, D };
}

const fmt4 = (v) => `${v.A}.${v.B}.${v.C}.${v.D}`;
const fmt3 = (v) => `${v.A}.${v.B}.${v.C * 1000 + v.D}`;
const fmtTag = (v) => `v${fmt4(v)}`;

function readVersion(root) {
  const p = join(root, 'VERSION');
  if (!existsSync(p)) throw new Error(`找不到 VERSION 文件：${p}`);
  return parseVersion(readFileSync(p, 'utf8'), 'VERSION');
}

// 需要同步三段号的工程文件（tech-architecture §3.2 第 2 项）。骨架未合入时缺失记为跳过。
const ENG_FILES = [
  { rel: 'Cargo.toml', kind: 'cargo' },
  { rel: 'package.json', kind: 'json-version' },
  { rel: 'apps/desktop/package.json', kind: 'json-version' },
  { rel: 'apps/desktop/src-tauri/tauri.conf.json', kind: 'json-version' },
];

function getEngVersion(root, f) {
  const text = readFileSync(join(root, f.rel), 'utf8');
  if (f.kind === 'cargo') {
    // 只看 [workspace.package] 段内的 version（各 crate 用 version.workspace = true）。
    const sec = /\[workspace\.package\]([\s\S]*?)(?=\n\[|$)/.exec(text);
    if (!sec) return null;
    const m = /^\s*version\s*=\s*"([^"]+)"/m.exec(sec[1]);
    return m ? m[1] : null;
  }
  const m = /"version"\s*:\s*"([^"]+)"/.exec(text);
  return m ? m[1] : null;
}

function setEngVersion(root, f, semver) {
  const p = join(root, f.rel);
  const text = readFileSync(p, 'utf8');
  let out;
  if (f.kind === 'cargo') {
    out = text.replace(
      /(\[workspace\.package\][\s\S]*?^\s*version\s*=\s*")[^"]+(")/m,
      `$1${semver}$2`,
    );
    if (out === text) throw new Error(`${f.rel}：[workspace.package] 段内找不到可同步的 version`);
  } else {
    out = text.replace(/"version"\s*:\s*"[^"]+"/, `"version": "${semver}"`);
    if (out === text) throw new Error(`${f.rel}：找不到可同步的 "version" 字段`);
  }
  writeFileSync(p, out);
}

function bumpVersion(v, tier) {
  if (tier === 'd') return { ...v, D: v.D + 1 };
  if (tier === 'b') return { A: v.A, B: v.B + 1, C: 0, D: 0 };
  if (tier === 'c') return { A: v.A, B: v.B, C: v.C + 1, D: 0 };
  throw new Error(`bump 只支持 d|c|b（A 位无 bump，须老板拍板后用 set）：收到 ${JSON.stringify(tier)}`);
}

function validateLimits(v, what) {
  if (v.C > MAX_C) throw new Error(`${what} 后 C=${v.C} 超过上限 ${MAX_C}，不写任何文件`);
  if (v.D > MAX_D) throw new Error(`${what} 后 D=${v.D} 超过上限 ${MAX_D}，不写任何文件`);
  if (v.A < 0 || v.B < 0 || v.C < 0 || v.D < 0) throw new Error(`${what} 后出现负段，不写任何文件`);
}

function writeAll(root, v) {
  const semver = fmt3(v);
  writeFileSync(join(root, 'VERSION'), `${fmt4(v)}\n`);
  const synced = [];
  for (const f of ENG_FILES) {
    if (!existsSync(join(root, f.rel))) continue;
    setEngVersion(root, f, semver);
    synced.push(f.rel);
  }
  return synced;
}

function workspacePackageNames(root) {
  const names = new Set();
  for (const dir of ['apps/desktop', ...listPkgDirs(root)]) {
    const p = join(root, dir, 'package.json');
    if (!existsSync(p)) continue;
    try {
      const pkg = JSON.parse(readFileSync(p, 'utf8'));
      if (pkg.name) names.add(pkg.name);
    } catch { /* 解析失败由 check 的工程文件项报告，这里只收集 */ }
  }
  try {
    const rootPkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
    if (rootPkg.name) names.add(rootPkg.name);
  } catch { /* 无根 package.json（骨架未合入）时忽略 */ }
  return names;
}

function listPkgDirs(root) {
  const out = [];
  for (const base of ['apps', 'packages']) {
    const dir = join(root, base);
    if (!existsSync(dir)) continue;
    for (const name of readdirNames(dir)) out.push(`${base}/${name}`);
  }
  return out;
}

function readdirNames(dir) {
  try { return readdirSync(dir, { withFileTypes: true }).filter((e) => e.isDirectory()).map((e) => e.name); }
  catch { return []; }
}

function headTag(root) {
  const r = spawnSync('git', ['describe', '--tags', '--exact-match', 'HEAD'], {
    cwd: root, encoding: 'utf8',
  });
  return r.status === 0 ? r.stdout.trim() : null;
}

function runCheck(root) {
  const lines = [];
  let failed = false;
  const record = (ok, label, detail) => {
    lines.push(`${ok === null ? '跳过' : ok ? '通过' : '失败'}  ${label}：${detail}`);
    if (ok === false) failed = true;
  };

  let v = null;
  try {
    v = readVersion(root);
    record(true, 'VERSION 格式与上限', `${fmt4(v)}（C=${v.C}≤${MAX_C}，D=${v.D}≤${MAX_D}）`);
  } catch (e) {
    record(false, 'VERSION 格式与上限', e.message);
  }

  if (v) {
    const semver = fmt3(v);
    for (const f of ENG_FILES) {
      const p = join(root, f.rel);
      if (!existsSync(p)) {
        record(null, f.rel, '文件不存在（工程骨架未合入），跳过；合入后此项必须通过');
        continue;
      }
      const got = getEngVersion(root, f);
      record(got === semver, f.rel, `三段号=${got ?? '(找不到)'}，期望 ${semver}`);
    }
    const tag = headTag(root);
    if (tag === null) record(null, 'HEAD tag', 'HEAD 上没有 tag，跳过');
    else record(tag === fmtTag(v), 'HEAD tag', `tag=${tag}，期望 ${fmtTag(v)}`);

    // 仓内依赖不用范围匹配本仓版本号（D-T-17）：workspace 包名出现在依赖里且值以 ^ ~ > < 或 * 开头即失败。
    const names = workspacePackageNames(root);
    let rangeHits = [];
    for (const rel of ['package.json', ...listPkgDirs(root).map((d) => `${d}/package.json`)]) {
      const p = join(root, rel);
      if (!existsSync(p)) continue;
      let pkg;
      try { pkg = JSON.parse(readFileSync(p, 'utf8')); } catch { continue; }
      for (const field of ['dependencies', 'devDependencies', 'peerDependencies']) {
        for (const [dep, val] of Object.entries(pkg[field] ?? {})) {
          if (names.has(dep) && /^\s*[\^~><*]/.test(String(val))) {
            rangeHits.push(`${rel} 的 ${field}.${dep}=${val}`);
          }
        }
      }
    }
    record(
      rangeHits.length === 0,
      '仓内依赖无范围匹配（D-T-17）',
      rangeHits.length ? rangeHits.join('；') : '未发现仓内包的范围依赖',
    );
  }

  const reportDir = join(root, 'artifacts', 'check', v ? fmt4(v) : 'unknown');
  mkdirSync(reportDir, { recursive: true });
  const reportPath = join(reportDir, 'version-check.txt');
  writeFileSync(reportPath, lines.join('\n') + '\n');
  for (const line of lines) console.log(line);
  console.log(`版本校验明细：${reportPath}`);
  return failed ? 1 : 0;
}

function main() {
  const args = process.argv.slice(2);
  const rootIdx = args.indexOf('--root');
  const root = findRoot(rootIdx >= 0 ? args[rootIdx + 1] : undefined);
  const cmd = (args.find((a, i) => a !== '--root' && args[i - 1] !== '--root' && !a.startsWith('--')) ?? 'show');

  if (args.includes('--check')) process.exit(runCheck(root));

  if (cmd === 'show') {
    const v = readVersion(root);
    console.log(fmt4(v));
    console.log(`semver=${fmt3(v)} tag=${fmtTag(v)}`);
    return;
  }
  if (cmd === 'bump') {
    const tier = args[args.indexOf('bump') + 1];
    const next = bumpVersion(readVersion(root), tier);
    validateLimits(next, `bump ${tier}`);
    const synced = writeAll(root, next);
    console.log(`${fmt4(next)} (semver=${fmt3(next)} tag=${fmtTag(next)})`);
    console.log(synced.length ? `已同步：${synced.join(', ')}` : '工程文件尚未合入，仅更新 VERSION（合入后 bump 会同步四处三段号）');
    return;
  }
  if (cmd === 'set') {
    const target = args[args.indexOf('set') + 1];
    if (!target) throw new Error('set 需要参数：node scripts/version.mjs set <A.B.C.D>');
    const next = parseVersion(target, 'set 参数');
    const synced = writeAll(root, next);
    console.log(`${fmt4(next)} (semver=${fmt3(next)} tag=${fmtTag(next)})`);
    console.log(synced.length ? `已同步：${synced.join(', ')}` : '工程文件尚未合入，仅更新 VERSION');
    return;
  }
  throw new Error(`未知命令 ${JSON.stringify(cmd)}；支持 show | bump d|c|b | set <A.B.C.D> | --check`);
}

try {
  main();
} catch (e) {
  console.error(`version.mjs：${e.message}`);
  process.exit(1);
}
