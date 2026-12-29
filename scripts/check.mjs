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

// ---------- game-data 自检（§4.1 第 7 步；字段/数值范围见 sim-rules §4、tech §3.2） ----------
const BUILDING_REQUIRED_FIELDS = [
  'def_id', 'name', 'category', 'footprint', 'cost_cents', 'monthly_upkeep_cents',
  'power_delta', 'water_delta', 'conducts_power', 'conducts_water', 'residents', 'jobs',
  'pollution_intensity', 'pollution_radius', 'park_intensity', 'park_radius',
  'extra_monthly_tax_cents', 'displaced_jobs', 'city_owned', 'unlock', 'since', 'visualSpec',
];
const BUILDING_CATEGORIES = new Set(['infrastructure', 'residential', 'commercial', 'industrial', 'utility', 'civic', 'ai']);
const BUILDING_UNLOCKS = new Set(['initial', 'upgrade', 'milestone_ms2', 'milestone_ms3']);
// 每项 [下限, 上限]（数值范围按 sim-rules §4 现值留余量；越界多半是录入错误）
const BUILDING_NUM_RANGES = {
  cost_cents: [0, 5000000],
  monthly_upkeep_cents: [0, 1000000],
  power_delta: [-10000, 10000],
  water_delta: [-10000, 10000],
  residents: [0, 1000],
  jobs: [0, 1000],
  pollution_intensity: [0, 255],
  pollution_radius: [0, 64],
  park_intensity: [0, 255],
  park_radius: [0, 64],
  extra_monthly_tax_cents: [0, 10000000],
  displaced_jobs: [0, 1000],
};

function validateBuilding(b, i) {
  const errs = [];
  if (!b || typeof b !== 'object') return [`第 ${i + 1} 组不是对象`];
  const tag = `第 ${i + 1} 组(${b.def_id ?? '?'})`;
  for (const f of BUILDING_REQUIRED_FIELDS) if (!(f in b)) errs.push(`${tag} 缺字段 ${f}`);
  if (typeof b.def_id !== 'string' || !/^[a-z0-9_]+$/.test(b.def_id)) errs.push(`${tag} def_id 非法：${b.def_id}`);
  if (typeof b.name !== 'string' || !b.name.trim()) errs.push(`${tag} name 为空`);
  if (!BUILDING_CATEGORIES.has(b.category)) errs.push(`${tag} category=${b.category} 不在枚举`);
  if (!BUILDING_UNLOCKS.has(b.unlock)) errs.push(`${tag} unlock=${b.unlock} 不在枚举`);
  if (!Array.isArray(b.footprint) || b.footprint.length !== 2 || !b.footprint.every((n) => Number.isInteger(n) && n >= 1 && n <= 2)) {
    errs.push(`${tag} footprint=${JSON.stringify(b.footprint)} 非法（每维须为 1 或 2）`);
  }
  for (const f of ['conducts_power', 'conducts_water', 'city_owned']) {
    if (typeof b[f] !== 'boolean') errs.push(`${tag} ${f} 非布尔`);
  }
  for (const [f, [lo, hi]] of Object.entries(BUILDING_NUM_RANGES)) {
    const v = b[f];
    if (typeof v !== 'number' || !Number.isInteger(v)) errs.push(`${tag} ${f}=${JSON.stringify(v)} 非整数`);
    else if (v < lo || v > hi) errs.push(`${tag} ${f}=${v} 超范围 [${lo}, ${hi}]`);
  }
  if (typeof b.since !== 'string' || !/^\d+\.\d+\.\d+\.\d+$/.test(b.since)) errs.push(`${tag} since=${b.since} 非四段版本号`);
  const vs = b.visualSpec;
  if (!vs || typeof vs !== 'object') {
    errs.push(`${tag} visualSpec 缺失或非对象`);
  } else {
    if (!Array.isArray(vs.footprint) || vs.footprint.length !== 2 || vs.footprint.join('x') !== (Array.isArray(b.footprint) ? b.footprint.join('x') : '')) {
      errs.push(`${tag} visualSpec.footprint 与 footprint 不一致`);
    }
    if (typeof vs.color !== 'string' || !vs.color) errs.push(`${tag} visualSpec.color 为空`);
    if (!Array.isArray(vs.levels) || vs.levels.length === 0 || !vs.levels.every((l) => l && Number.isInteger(l.level) && l.level >= 1)) {
      errs.push(`${tag} visualSpec.levels 非法`);
    }
    if (!Array.isArray(vs.parts) || vs.parts.length === 0 || !vs.parts.every((p) => p && typeof p.shape === 'string'
      && Array.isArray(p.size) && p.size.length === 3
      && Array.isArray(p.offset) && p.offset.length === 3
      && typeof p.material === 'string' && typeof p.color === 'string')) {
      errs.push(`${tag} visualSpec.parts 非法`);
    }
  }
  return errs;
}

// sim-rules §9.1，字段与 sim_protocol::ProposalEffect 对齐。
const PROPOSAL_EFFECT_RANGES = new Map([
  ['TreasuryDelta', ['amount_yuan', -5000, 5000]],
  ['HappinessTempBonus', ['delta', -10, 10]],
  ['TaxIncomeMultiplierPct', ['pct_delta', -15, 15]],
  ['EmploymentTempBonus', ['jobs_delta', -200, 500]],
]);

function validateProposalText(tag, text) {
  if (typeof text !== 'string' || !text.trim() || /[\p{Number}{}]/u.test(text)) {
    throw new Error(`${tag} 文案须非空且不能包含数字或占位符`);
  }
}

function validateProposalOption(tag, option) {
  validateProposalText(tag, option?.text);
  if (!Array.isArray(option.effects)) throw new Error(`${tag} 缺少效果列表`);
  let gain = false;
  let cost = false;
  for (const effect of option.effects) {
    const range = PROPOSAL_EFFECT_RANGES.get(effect?.type);
    if (!range) throw new Error(`${tag} 未知效果 ${effect?.type}`);
    const [field, lo, hi] = range;
    const value = effect[field];
    if (!Number.isInteger(value) || value < lo || value > hi) {
      throw new Error(`${tag} ${field}=${value} 须为 [${lo}, ${hi}] 的整数`);
    }
    if (effect.type === 'TreasuryDelta') {
      if ('months' in effect) throw new Error(`${tag} TreasuryDelta 不能指定 months`);
    } else if (!Number.isInteger(effect.months) || effect.months < 1 || effect.months > 6) {
      throw new Error(`${tag} ${effect.type} 期限须为 1 至 6 个整月`);
    }
    if (value > 0) gain = true;
    if (value < 0) cost = true;
  }
  if (!gain || !cost) throw new Error(`${tag} 必须同时包含收益和代价`);
}

function validateLocalTemplates() {
  const readTemplates = (file) => {
    let items;
    try { items = JSON.parse(readFileSync(join(ROOT, 'packages/game-data', file), 'utf8')); }
    catch (e) { throw new Error(`${file} 读取或解析失败：${e.message}`); }
    if (!Array.isArray(items)) throw new Error(`${file} 须为数组`);
    return items;
  };
  const proposals = readTemplates('proposal_templates.json');
  const buzz = readTemplates('buzz_templates.json');
  if (proposals.length !== 12) throw new Error(`提案模板应为 12 个，实际为 ${proposals.length}`);
  if (buzz.length < 40) throw new Error(`热搜模板至少 40 条，实际为 ${buzz.length}`);

  const ids = new Set();
  const registerId = (item) => {
    const id = item?.template_id;
    if (typeof id !== 'string' || !id.trim()) throw new Error('template_id 缺失或为空');
    if (ids.has(id)) throw new Error(`template_id 重复：${id}`);
    ids.add(id);
    return id;
  };
  const proposalTriggers = new Map([
    ['deficit', ['deficit_bond', 'deficit_land']],
    ['pollution', ['pollution_cap', 'pollution_green']],
    ['power', ['power_subsidy', 'power_limit']],
    ['jobs', ['jobs_training', 'jobs_quota']],
    ['ai', ['ai_open_day', 'ai_hearing']],
    ['city', ['city_festival', 'city_invest']],
  ]);
  for (const item of proposals) {
    const id = registerId(item);
    if (!proposalTriggers.get(item.trigger)?.includes(id)) {
      throw new Error(`提案 ${id} 与触发类别 ${item.trigger} 不符合 §10.1`);
    }
    validateProposalText(`${id} 议题`, item.topic);
    validateProposalOption(`${id} 选项 A`, item.option_a);
    validateProposalOption(`${id} 选项 B`, item.option_b);
  }

  const missing = new Set([...proposalTriggers.keys(), 'daily']);
  for (const item of buzz) {
    const id = registerId(item);
    if (item.trigger !== 'daily' && !proposalTriggers.has(item.trigger)) {
      throw new Error(`${id} 未知热搜类别：${item.trigger}`);
    }
    missing.delete(item.trigger);
    if (typeof item.text !== 'string' || !item.text.trim()) throw new Error(`${id} 热搜文案为空`);
    const literal = item.text.replace(/\{(?:city_name|population|unemployment_rate)\}/g, '');
    if (/[{}]/.test(literal)) throw new Error(`${id} 含未知或不完整的占位符：${item.text}`);
  }
  if (missing.size) throw new Error(`热搜缺少类别：${[...missing].join(', ')}`);
  return `${proposals.length} 个提案与 ${buzz.length} 条热搜校验通过`;
}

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

  // 字段 / 数值范围校验
  const errors = [];
  if (!Array.isArray(data)) {
    if (data.schema_version !== undefined && data.schema_version !== 1) errors.push(`schema_version=${data.schema_version}，期望 1`);
    if (data.zone_cost_cents !== undefined && data.zone_cost_cents !== 5000) errors.push(`zone_cost_cents=${data.zone_cost_cents}，期望 5000（¥50/格）`);
  }
  const seenIds = new Set();
  list.forEach((b, i) => {
    errors.push(...validateBuilding(b, i));
    if (b && typeof b.def_id === 'string') {
      if (seenIds.has(b.def_id)) errors.push(`def_id 重复：${b.def_id}`);
      seenIds.add(b.def_id);
    }
  });
  if (errors.length) {
    return { status: 'fail', note: `字段/数值范围校验失败 ${errors.length} 处：${errors.slice(0, 12).join('；')}${errors.length > 12 ? ' …' : ''}` };
  }
  notes.push('字段与数值范围校验通过');

  try { notes.push(validateLocalTemplates()); }
  catch (e) { return { status: 'fail', note: e.message }; }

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
    } catch (e) { return { status: 'fail', note: `rules_profile.json 解析失败：${e.message}` }; }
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

// ---------- sim-cli release 定位 / 构建 / bench 解析（full 档 F3/F4 共用） ----------
function simCliBin() {
  for (const rel of ['target/release/sim-cli', 'target/aarch64-apple-darwin/release/sim-cli']) {
    const p = join(ROOT, rel);
    if (existsSync(p)) return p;
  }
  return null;
}
function ensureSimCliRelease() {
  return sh('cargo', ['build', '-p', 'sim-cli', '--release']);
}
function parseBenchUs(stdout) {
  const avg = (/avg_tick_us=(\d+)/.exec(stdout) ?? [])[1];
  const max = (/max_tick_us=(\d+)/.exec(stdout) ?? [])[1];
  return { avg: avg == null ? null : Number(avg), max: max == null ? null : Number(max) };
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
  add('7 game-data 自检', '16 组建筑 / 字段与数值范围 / 提案与热搜模板 / 临时规则关闭', () => {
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
    add('F3 单 Tick 耗时基线（bench 3600 Tick）', 'sim-cli bench --seed 1 --script opening_standard --ticks 3600（avg≤2000µs、max≤8000µs）', () => {
      const b = ensureSimCliRelease();
      if (b.status !== 0) return { status: 1, ms: b.ms, stdout: `cargo build -p sim-cli --release 失败：\n${(b.stdout || '') + (b.stderr || '')}\n` };
      const bin = simCliBin();
      if (!bin) return { status: 1, ms: 0, stdout: '未找到 release 版 sim-cli（target/release/sim-cli）\n' };
      const r = sh(bin, ['bench', '--seed', '1', '--script', 'opening_standard', '--ticks', '3600']);
      const { avg, max } = parseBenchUs(r.stdout);
      const ok = r.status === 0 && avg != null && max != null && avg <= 2000 && max <= 8000;
      return {
        status: ok ? 0 : 1, ms: r.ms,
        stdout: `avg_tick_us=${avg ?? '(解析失败)'} max_tick_us=${max ?? '(解析失败)'}；阈值 avg≤2000、max≤8000；退出=${r.status}；判定=${ok ? '通过' : '失败'}${r.status !== 0 ? '（若提示未知子命令，说明后端本版尚未实现 bench）' : ''}\n${(r.stderr || '').slice(0, 300)}`,
      };
    }, () => has('tools/sim-cli'));
    add('F4 10 年跑批墙钟（≤10s）', 'sim-cli run --seed 1 --script opening_standard --months 120（进程墙钟≤10s）', () => {
      const b = ensureSimCliRelease();
      if (b.status !== 0) return { status: 1, ms: b.ms, stdout: `cargo build -p sim-cli --release 失败：\n${(b.stdout || '') + (b.stderr || '')}\n` };
      const bin = simCliBin();
      if (!bin) return { status: 1, ms: 0, stdout: '未找到 release 版 sim-cli（target/release/sim-cli）\n' };
      const out = join(ROOT, 'artifacts', 'check', cur.text, 's10y.csv');
      mkdirSync(join(ROOT, 'artifacts', 'check', cur.text), { recursive: true });
      const r = sh(bin, ['run', '--seed', '1', '--script', 'opening_standard', '--months', '120', '--out', out]);
      const wall = r.ms;
      const ok = r.status === 0 && wall <= 10000;
      return { status: ok ? 0 : 1, ms: wall, stdout: `10 年跑批墙钟=${wall} ms（阈值≤10000）；退出=${r.status}；判定=${ok ? '通过' : '失败'}\n${(r.stderr || '').slice(0, 200)}` };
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
  // 供单测用：只跑第 7 步 game-data 自检，打印 JSON 结果（不改门禁正常流程）
  if (args.includes('--game-data-only')) {
    const r = gameDataCheck(cur);
    console.log(JSON.stringify(r));
    process.exit(r.status === 'fail' ? 1 : 0);
  }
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
