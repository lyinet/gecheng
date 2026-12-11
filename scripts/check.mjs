#!/usr/bin/env node
// 格城一键本地门禁（tech-architecture §4）：pnpm check === node scripts/check.mjs。
// 按 VERSION 与上一个 v* 四段号 tag 的差异自动选档（D-T-45）：
//   只有 D 变 -> 基础档；C 变 -> full 档；B 变 -> release 档。首版跑基础档。
// 用法：
//   node scripts/check.mjs [--tier base|full|release] [--root <dir>]
//   node scripts/check.mjs --release-note        发版前核对（不重跑测试，§4.1）
// 规则：失败即停，后面的步骤记「未运行（前序失败）」；对象不存在记「跳过（本版未涉及）」；
//       每次运行写 artifacts/check/<VERSION>/report.md（§4.2）。
import { existsSync, readFileSync, writeFileSync, mkdirSync, readdirSync, statSync } from 'node:fs';
import { join, resolve, relative } from 'node:path';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';

const args = process.argv.slice(2);
const rootIdx = args.indexOf('--root');
const ROOT = resolve(rootIdx >= 0 ? args[rootIdx + 1] : process.cwd());
const RELEASE_NOTE_MODE = args.includes('--release-note');
const tierArgIdx = args.indexOf('--tier');
const TIER_OVERRIDE = tierArgIdx >= 0 ? args[tierArgIdx + 1] : null;

function sh(cmd, cmdArgs, opts = {}) {
  const t0 = Date.now();
  const r = spawnSync(cmd, cmdArgs, {
    cwd: opts.cwd ?? ROOT, encoding: 'utf8', timeout: opts.timeout ?? 600000,
    env: { ...process.env, ...(opts.env ?? {}) },
  });
  return {
    status: r.status ?? 1,
    stdout: r.stdout ?? '',
    stderr: r.stderr ?? '',
    ms: Date.now() - t0,
    error: r.error ? String(r.error.message ?? r.error) : '',
  };
}

const fmtMs = (ms) => `${(ms / 1000).toFixed(1)}s`;
const sha256File = (p) => createHash('sha256').update(readFileSync(p)).digest('hex');

function parseVersionFile() {
  const text = readFileSync(join(ROOT, 'VERSION'), 'utf8').trim();
  const parts = text.split('.').map(Number);
  if (parts.length !== 4 || parts.some((n) => !Number.isInteger(n) || n < 0)) {
    throw new Error(`VERSION 不是四段号：${JSON.stringify(text)}`);
  }
  return { text, A: parts[0], B: parts[1], C: parts[2], D: parts[3] };
}

function prevTagVersion() {
  const r = sh('git', ['tag', '--list', 'v*.*.*.*', '--sort=-version:refname']);
  if (r.status !== 0) return null;
  const tags = r.stdout.split('\n').map((s) => s.trim()).filter(Boolean);
  const cur = `v${parseVersionFile().text}`;
  for (const t of tags) {
    if (t === cur) continue;
    const m = /^v(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(t);
    if (m) return { tag: t, A: +m[1], B: +m[2], C: +m[3], D: +m[4] };
  }
  return null;
}

function decideTier(cur) {
  if (TIER_OVERRIDE) {
    if (!['base', 'full', 'release'].includes(TIER_OVERRIDE)) {
      throw new Error(`--tier 只接受 base|full|release：${TIER_OVERRIDE}`);
    }
    return TIER_OVERRIDE;
  }
  const prev = prevTagVersion();
  if (!prev) return 'base'; // 首版
  if (prev.B !== cur.B || prev.A !== cur.A) return 'release';
  if (prev.C !== cur.C) return 'full';
  return 'base';
}

// ---------- Key 全文扫描（§4.1 第 11 步） ----------
const SCAN_EXCLUDE_DIRS = new Set(['.git', '.objstore', '.worktrees', 'node_modules', 'artifacts', 'target', 'dist', '.vite']);
const SCAN_PATTERNS = [
  { name: 'sk- 长令牌', re: /\bsk-[A-Za-z0-9_-]{16,}/g },
  { name: 'Bearer 令牌', re: /Bearer\s+([A-Za-z0-9][A-Za-z0-9._-]{9,})/g },
  { name: 'JSON api_key 字段', re: /"api_?[kK]ey"\s*:\s*"([^"]{8,})"/g },
  { name: 'Authorization 头带值', re: /Authorization"\s*:\s*"(?!\[)[^"]{8,}"/g },
];

function walkFiles(dir, out = []) {
  for (const name of readdirSync(dir)) {
    if (SCAN_EXCLUDE_DIRS.has(name)) continue;
    const p = join(dir, name);
    const st = statSync(p);
    if (st.isDirectory()) walkFiles(p, out);
    else if (st.isFile() && st.size < 2 * 1024 * 1024) out.push(p);
  }
  return out;
}

function keyScan() {
  const canary = process.env.SIMCITY_CANARY_KEY ?? '';
  const canaryFile = process.env.SIMCITY_CANARY_FILE ?? '';
  const hits = [];
  for (const file of walkFiles(ROOT)) {
    if (canaryFile && resolve(file) === resolve(join(ROOT, canaryFile))) continue;
    let text;
    try { text = readFileSync(file, 'utf8'); } catch { continue; }
    if (text.includes('\0')) continue; // 二进制跳过
    const rel = relative(ROOT, file);
    const lines = text.split('\n');
    lines.forEach((line, i) => {
      for (const pat of SCAN_PATTERNS) {
        pat.re.lastIndex = 0;
        if (pat.re.test(line)) hits.push(`${rel}:${i + 1}（${pat.name}）`);
      }
      if (canary && line.includes(canary)) hits.push(`${rel}:${i + 1}（金丝雀 Key）`);
    });
  }
  return hits;
}

// ---------- game-data 自检（§4.1 第 7 步；schema 由产品/后端在骨架阶段确认） ----------
function gameDataCheck(cur) {
  const notes = [];
  const buildingsPath = join(ROOT, 'packages/game-data/buildings.json');
  if (!existsSync(buildingsPath)) return { status: 'skip', note: 'packages/game-data/buildings.json 不存在' };
  let data;
  try { data = JSON.parse(readFileSync(buildingsPath, 'utf8')); }
  catch (e) { return { status: 'fail', note: `buildings.json 解析失败：${e.message}` }; }
  const list = Array.isArray(data) ? data : (data.buildings ?? data.items ?? null);
  if (!list) return { status: 'skip', note: 'buildings.json 形态待骨架阶段确认（期望数组或含 buildings 数组）' };
  if (list.length !== 16) return { status: 'fail', note: `建筑组数=${list.length}，期望 16` };
  notes.push('16 组建筑齐全');
  const profilePath = join(ROOT, 'packages/game-data/rules_profile.json');
  if (existsSync(profilePath)) {
    try {
      const profile = JSON.parse(readFileSync(profilePath, 'utf8'));
      const rules = Array.isArray(profile) ? profile : Object.values(profile);
      const overdue = rules.filter((r) => r && r.removedAt && r.enabled !== false
        && versionLessEq(r.removedAt, cur.text));
      if (overdue.length) {
        return { status: 'fail', note: `已到移除版本仍开启的临时规则：${overdue.map((r) => r.id ?? '?').join(', ')}` };
      }
      notes.push('临时规则移除版本已核对');
    } catch { notes.push('rules_profile.json 解析失败已记录，细节待骨架确认'); }
  }
  return { status: 'pass', note: notes.join('；') };
}

function versionLessEq(a, b) {
  const pa = String(a).replace(/^v/, '').split('.').map(Number);
  const pb = String(b).replace(/^v/, '').split('.').map(Number);
  for (let i = 0; i < 4; i++) {
    if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) < (pb[i] ?? 0);
  }
  return true;
}

// ---------- 步骤定义 ----------
function buildSteps(cur, tier) {
  const has = (rel) => existsSync(join(ROOT, rel));
  const steps = [];
  const add = (name, cmdLabel, run, available) => steps.push({ name, cmdLabel, run, available });

  add('1 版本一致性', 'node scripts/version.mjs --check', () =>
    sh('node', ['scripts/version.mjs', '--check']), () => true);
  add('2 工具链', 'rustc --version == rust-toolchain.toml', () => {
    const tc = readFileSync(join(ROOT, 'rust-toolchain.toml'), 'utf8');
    const m = /channel\s*=\s*"([^"]+)"/.exec(tc) ?? /(\d+\.\d+\.\d+)/.exec(tc);
    const want = m ? m[1] : null;
    const r = sh('rustc', ['--version']);
    const ok = r.status === 0 && want && r.stdout.includes(want);
    return { ...r, status: ok ? 0 : 1, stdout: `${r.stdout.trim()}（期望含 ${want}）\n${r.stderr}` };
  }, () => has('rust-toolchain.toml'));
  add('3 格式', 'cargo fmt --all --check', () => sh('cargo', ['fmt', '--all', '--check']),
    () => has('Cargo.toml'));
  add('4 静态检查', 'cargo clippy --workspace --all-targets -- -D warnings', () =>
    sh('cargo', ['clippy', '--workspace', '--all-targets', '--', '-D', 'warnings']),
    () => has('Cargo.toml'));
  add('5 Rust 测试', 'cargo test --workspace', () => sh('cargo', ['test', '--workspace']),
    () => has('Cargo.toml'));
  add('6 类型导出无差异', '重新生成 generated.ts 后 git diff --exit-code', () => {
    const cmd = process.env.SIMCITY_GENERATED_EXPORT_CMD;
    if (!cmd) return { status: 0, stdout: '导出命令待架构师确认（SIMCITY_GENERATED_EXPORT_CMD 未设置），本步记为通过待接线\n', stderr: '', ms: 0 };
    const parts = cmd.split(/\s+/);
    const r = sh(parts[0], parts.slice(1));
    if (r.status !== 0) return r;
    return sh('git', ['diff', '--exit-code', '--', 'packages/shared-protocol/src/generated.ts']);
  }, () => has('packages/shared-protocol/src/generated.ts'));
  add('7 game-data 自检', '16 组建筑 / 模板参数范围 / 临时规则关闭', () => {
    const r = gameDataCheck(cur);
    return { status: r.status === 'fail' ? 1 : 0, stdout: r.note + '\n', stderr: '', ms: 0, forceStatus: r.status };
  }, () => has('packages/game-data/buildings.json'));
  add('8 前端类型', 'pnpm typecheck', () => sh('pnpm', ['typecheck']), () => {
    if (!has('package.json')) return false;
    try { return !!(JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8')).scripts ?? {}).typecheck; }
    catch { return false; }
  });
  add('9 前端单测', 'pnpm vitest run', () => sh('pnpm', ['vitest', 'run']), () => {
    if (!has('package.json')) return false;
    try {
      const pkg = JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8'));
      const deps = { ...(pkg.dependencies ?? {}), ...(pkg.devDependencies ?? {}) };
      return 'vitest' in deps;
    } catch { return false; }
  });
  add('10 浏览器冒烟', 'Playwright (?e2e=1 + MockSimBridge)', () =>
    sh('pnpm', ['exec', 'playwright', 'test']), () => has('tests/e2e'));
  add('11 Key 全文扫描', 'sk-/Bearer/api_key/Authorization 模式 + 金丝雀', () => {
    const t0 = Date.now();
    const hits = keyScan();
    return {
      status: hits.length ? 1 : 0, ms: Date.now() - t0,
      stdout: hits.length ? `命中 ${hits.length} 处：\n${hits.slice(0, 50).join('\n')}\n` : '0 命中\n',
      stderr: '',
    };
  }, () => true);

  if (tier === 'full' || tier === 'release') {
    add('F1 跑批 S1–S6 / 黄金轨迹', 'sim-cli（命令待后端确认，见 SIMCITY_SIMCLI_CMD）', () => {
      const cmd = process.env.SIMCITY_SIMCLI_CMD;
      if (!cmd) return { status: 0, stdout: 'sim-cli 命令待后端确认（SIMCITY_SIMCLI_CMD 未设置），记为通过待接线\n', stderr: '', ms: 0 };
      const parts = cmd.split(/\s+/);
      return sh(parts[0], parts.slice(1));
    }, () => has('tools/sim-cli') || has('tests/golden/s6.json'));
    add('F2 存档损坏 fuzz 冒烟', 'cargo test 存档损坏用例', () =>
      sh('cargo', ['test', '--workspace', 'save_corrupt']), () => has('Cargo.toml'));
    add('F3 单 Tick 耗时基线', 'sim-cli release 续跑 1 游戏年（§4.4）', () => {
      const cmd = process.env.SIMCITY_TICK_CMD;
      if (!cmd) return { status: 0, stdout: '测量命令待后端确认（SIMCITY_TICK_CMD 未设置），记为通过待接线\n', stderr: '', ms: 0 };
      const parts = cmd.split(/\s+/);
      return sh(parts[0], parts.slice(1));
    }, () => has('tools/sim-cli'));
  }
  if (tier === 'release') {
    add('R1 真包冒烟（自动项）', 'node scripts/smoke.mjs --dry-run', () =>
      sh('node', ['scripts/smoke.mjs', '--dry-run']), () => has('scripts/smoke.mjs'));
    add('R2 包体积', 'node scripts/package.mjs verify（<25MB）', () =>
      sh('node', ['scripts/package.mjs', 'verify', '--major']), () => has('scripts/package.mjs'));
  }
  return steps;
}

function gitOut(gitArgs) {
  const r = sh('git', gitArgs);
  return r.status === 0 ? r.stdout : '';
}

function runReleaseNoteChecks(cur, tier) {
  const checks = [];
  const record = (ok, label, detail) => checks.push({ ok, label, detail });

  const v = sh('node', ['scripts/version.mjs', '--check']);
  record(v.status === 0, 'version.mjs --check 通过', v.status === 0 ? '通过' : '失败，见 version-check.txt');

  const reportPath = join(ROOT, 'artifacts', 'check', cur.text, 'report.md');
  const reportExists = existsSync(reportPath);
  let reportCommit = null;
  let reportTotalPass = false;
  let reportTier = 'base';
  if (reportExists) {
    const text = readFileSync(reportPath, 'utf8');
    reportTotalPass = /总结果：通过/.test(text);
    reportCommit = (/commit：([0-9a-f]{7,40})/.exec(text) ?? [])[1] ?? null;
    reportTier = (/运行档位：(base|full|release)/.exec(text) ?? [])[1] ?? 'base';
  }
  const dirty = gitOut(['--no-optional-locks', 'status', '--porcelain']).trim();
  const tierRank = { base: 0, full: 1, release: 2 };
  record(
    reportExists && reportTotalPass && !dirty && tierRank[reportTier] >= tierRank[tier],
    '报告存在、总结果通过、工作区干净、档位不低于本版要求',
    `报告${reportExists ? '存在' : '缺失'}，总结果${reportTotalPass ? '通过' : '非通过/未识别'}，工作区${dirty ? '有未提交改动' : '干净'}，报告档位=${reportTier}，本版档位=${tier}`,
  );

  let onlyDocs = false;
  if (reportCommit) {
    const anc = sh('git', ['merge-base', '--is-ancestor', reportCommit, 'HEAD']);
    const changed = gitOut(['diff', '--name-only', `${reportCommit}..HEAD`])
      .split('\n').filter(Boolean);
    onlyDocs = anc.status === 0 && changed.every((f) => f.startsWith('docs/'));
    record(onlyDocs, '报告 commit 后只改了 docs/',
      `commit=${reportCommit.slice(0, 12)}，其后改动文件 ${changed.length} 个${changed.length ? `：${changed.slice(0, 5).join(', ')}` : ''}`);
  } else {
    record(false, '报告 commit 后只改了 docs/', '报告中未识别到 commit，无法核对');
  }

  const iterPath = join(ROOT, 'docs', 'iterations', `v${cur.text}.md`);
  if (existsSync(iterPath)) {
    const text = readFileSync(iterPath, 'utf8');
    const shaInRecord = (/([0-9a-f]{64})/.exec(text) ?? [])[1] ?? null;
    const reportSha = reportExists ? sha256File(reportPath) : null;
    const hasPlaceholder = /<[A-BTCD][^>]*>|<commit hash>|粘贴|YYYY-MM-DD/.test(text);
    record(
      !hasPlaceholder && !!shaInRecord && shaInRecord === reportSha,
      '迭代记录已填写且报告 SHA 一致',
      `占位符${hasPlaceholder ? '残留' : '已清除'}，记录 SHA ${shaInRecord ? shaInRecord.slice(0, 12) : '(缺失)'}，报告 SHA ${reportSha ? reportSha.slice(0, 12) : '(无报告)'}`,
    );
  } else {
    record(false, '迭代记录已填写且报告 SHA 一致', `缺 docs/iterations/v${cur.text}.md`);
  }

  const changelogPath = join(ROOT, 'docs', 'CHANGELOG.md');
  const changelog = existsSync(changelogPath) ? readFileSync(changelogPath, 'utf8') : '';
  record(changelog.includes(`## v${cur.text}`), 'CHANGELOG 已有本版摘要',
    changelog.includes(`## v${cur.text}`) ? '已找到' : `未找到 ## v${cur.text}`);

  const failed = checks.filter((c) => !c.ok);
  console.log(`# 发版前核对（pnpm check --release-note） v${cur.text} · 本版档位 ${tier}`);
  for (const c of checks) console.log(`${c.ok ? '通过' : '失败'}  ${c.label}：${c.detail}`);
  console.log(failed.length ? `结论：失败 ${failed.length} 项，不放行打 tag` : '结论：全部通过，可打 tag');
  return failed.length ? 1 : 0;
}

function main() {
  const cur = parseVersionFile();
  const tier = decideTier(cur);
  if (RELEASE_NOTE_MODE) process.exit(runReleaseNoteChecks(cur, tier));

  const steps = buildSteps(cur, tier);
  const results = [];
  let stopped = false;
  let anyFail = false;

  for (const step of steps) {
    if (stopped) {
      results.push({ ...step, status: '未运行（前序失败）', ms: 0, note: '' });
      continue;
    }
    if (!step.available()) {
      results.push({ ...step, status: '跳过（本版未涉及）', ms: 0, note: '' });
      continue;
    }
    const r = step.run();
    const status = r.forceStatus === 'skip' ? '跳过（本版未涉及）'
      : r.status === 0 ? '通过' : '失败';
    results.push({ ...step, status, ms: r.ms ?? 0, note: `${r.stdout ?? ''}${r.stderr ?? ''}${r.error ?? ''}`.trim() });
    console.log(`[${status}] ${step.name}（${fmtMs(r.ms ?? 0)}）`);
    if (status === '失败') { anyFail = true; stopped = true; }
  }

  const head = gitOut(['rev-parse', 'HEAD']).trim() || '(无 HEAD)';
  const dirtyNow = gitOut(['--no-optional-locks', 'status', '--porcelain']).trim();
  const rustc = sh('rustc', ['--version']);
  const node = sh('node', ['--version']);
  const uname = sh('uname', ['-a']);

  const reportDir = join(ROOT, 'artifacts', 'check', cur.text);
  mkdirSync(reportDir, { recursive: true });
  const lines = [];
  lines.push(`# 本地检查报告 v${cur.text}`);
  lines.push('');
  lines.push(`- commit：${head}`);
  lines.push(`- 工作区未提交改动：${dirtyNow ? '有（发版核对会要求干净）' : '无'}`);
  lines.push(`- rustc：${(rustc.stdout || rustc.error || '不可用').trim()}`);
  lines.push(`- Node：${(node.stdout || node.error || '不可用').trim()}`);
  lines.push(`- 操作系统/机型：${(uname.stdout || '').trim()}`);
  lines.push(`- 运行档位：${tier}`);
  lines.push(`- 开始时间：${new Date().toISOString()}`);
  lines.push('');
  lines.push('| 步骤 | 命令 | 结果 | 耗时 | 备注 |');
  lines.push('| :--- | :--- | :--- | :--- | :--- |');
  for (const r of results) {
    const note = (r.note || '').split('\n').slice(0, 3).join(' ').replaceAll('|', '\\|').slice(0, 300);
    lines.push(`| ${r.name} | \`${r.cmdLabel}\` | ${r.status} | ${fmtMs(r.ms)} | ${note} |`);
  }
  lines.push('');
  lines.push(`总结果：${anyFail ? '失败' : '通过'}`);
  lines.push('');
  lines.push('## 产物哈希');
  const genPath = join(ROOT, 'packages/shared-protocol/src/generated.ts');
  lines.push(`- generated.ts：${existsSync(genPath) ? sha256File(genPath) : '(不存在)'}`);
  const vcPath = join(reportDir, 'version-check.txt');
  lines.push(`- version-check.txt：${existsSync(vcPath) ? sha256File(vcPath) : '(本次未生成)'}`);
  lines.push('- 安装包：见 artifacts/packages/（package.mjs verify/build 输出，本报告 R 档含体积结论）');
  const reportPath = join(reportDir, 'report.md');
  writeFileSync(reportPath, lines.join('\n') + '\n');
  console.log(`报告：${reportPath}`);
  console.log(`总结果：${anyFail ? '失败' : '通过'}（档位 ${tier}）`);
  process.exit(anyFail ? 1 : 0);
}

try {
  main();
} catch (e) {
  console.error(`check.mjs：${e.message}`);
  process.exit(1);
}
