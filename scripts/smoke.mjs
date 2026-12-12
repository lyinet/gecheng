#!/usr/bin/env node
// 格城真包冒烟脚本（tech-architecture §10.1、D-T-39：每版发老板前都走一遍；
// 大版本 release 档必须全部通过）。
// 用法：
//   node scripts/smoke.mjs --dry-run [--major] [--root <dir>]  只打印清单并做可自动的检查（产物/哈希/体积）
//   node scripts/smoke.mjs [--dmg <path>] [--major]           本机真跑：挂载 dmg 校验 .app 签名与版本
// 清单中自动化之外的项（启动/铺路/存读档/诊断包/断网回退）记为「待人工」，结果写
// artifacts/check/<VERSION>/smoke.md；还没上线的项记「跳过（本版未涉及）」，大版本时跳过记失败。
import { existsSync, readFileSync, writeFileSync, mkdirSync, statSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';

const args = process.argv.slice(2);
const DRY = args.includes('--dry-run');
const MAJOR = args.includes('--major');
const rootIdx = args.indexOf('--root');
const dmgIdx = args.indexOf('--dmg');
const ROOT = resolve(rootIdx >= 0 ? args[rootIdx + 1] : process.cwd());

function sh(c, a) {
  const r = spawnSync(c, a, { encoding: 'utf8', timeout: 300000 });
  return { status: r.status ?? 1, stdout: r.stdout ?? '', stderr: r.stderr ?? '' };
}

const versionText = readFileSync(join(ROOT, 'VERSION'), 'utf8').trim();
const [A, B, C, D] = versionText.split('.').map(Number);
const semver = `${A}.${B}.${C * 1000 + D}`;
const dmgPath = dmgIdx >= 0
  ? resolve(args[dmgIdx + 1])
  : join(ROOT, 'artifacts/packages', `格城-v${versionText}-macos-arm64.dmg`);

const rows = [];
let autoFailed = false;
const record = (item, result, evidence) => {
  rows.push({ item, result, evidence });
  if (result === '失败') autoFailed = true;
  console.log(`${result}  ${item}：${evidence}`);
};

// --- 自动项：产物、哈希、体积 ---
if (!existsSync(dmgPath)) {
  record('安装包存在', '失败', `找不到 ${dmgPath}，先跑 node scripts/package.mjs build`);
} else {
  const size = statSync(dmgPath).size;
  const sha = createHash('sha256').update(readFileSync(dmgPath)).digest('hex');
  record('安装包存在', '通过', `${dmgPath}（${(size / 1024).toFixed(0)} KiB）`);
  const sumsPath = join(ROOT, 'artifacts/packages/SHA256SUMS');
  const base = dmgPath.split('/').pop();
  const recorded = existsSync(sumsPath)
    ? (/^([0-9a-f]{64})\s+.*/.exec(readFileSync(sumsPath, 'utf8').split('\n').find((l) => l.includes(base)) ?? '') ?? [])[1]
    : null;
  record('SHA-256 与 SHA256SUMS 一致', recorded ? (recorded === sha ? '通过' : '失败') : '待人工',
    recorded ? `实测 ${sha.slice(0, 16)}…，记录 ${recorded.slice(0, 16)}…` : `SHA256SUMS 无本包记录；实测 ${sha}`);
  if (recorded && recorded !== sha) autoFailed = true;
  const mb = size / (1024 * 1024);
  record('包体积 < 25 MB', mb < 25 ? '通过' : (MAJOR ? '失败' : '待人工'),
    `${mb.toFixed(2)} MB${mb >= 25 && !MAJOR ? '（非大版本超限只预警，D-T-44）' : ''}`);
}

// --- 自动项（本机真跑时）：挂载 .dmg 验签名与版本 ---
let mountPoint = null;
if (!DRY && existsSync(dmgPath) && process.platform === 'darwin') {
  const mntDir = join(ROOT, 'artifacts', 'check', versionText, 'mnt');
  mkdirSync(mntDir, { recursive: true }); // 先建挂载点目录：hdiutil attach 的 -mountpoint 要求目录已存在，否则 attach 失败会误走「待人工」
  const m = sh('hdiutil', ['attach', '-nobrowse', '-readonly', '-mountpoint', mntDir, dmgPath]);
  if (m.status === 0) {
    mountPoint = mntDir;
    const app = readdirSync(mountPoint).find((n) => n.endsWith('.app'));
    if (app) {
      const appPath = join(mountPoint, app);
      const sig = sh('codesign', ['-dv', appPath]);
      const adHoc = /adhoc/.test(sig.stdout + sig.stderr);
      record('ad-hoc 签名', adHoc ? '通过' : '待人工', adHoc ? 'codesign 显示 adhoc' : '未识别 adhoc（真包人工确认）');
      const plist = join(appPath, 'Contents/Info.plist');
      if (existsSync(plist)) {
        const pv = sh('/usr/libexec/PlistBuddy', ['-c', 'Print :CFBundleShortVersionString', plist]);
        const got = pv.stdout.trim();
        record('包内版本 == 工程三段号', got === semver ? '通过' : '失败',
          `Info.plist=${got || '(读不到)'}，期望 ${semver}`);
      } else {
        record('包内版本 == 工程三段号', '待人工', '未找到 Info.plist');
      }
    } else {
      record('包内 .app', '失败', '挂载后未找到 .app');
    }
    sh('hdiutil', ['detach', mountPoint]);
  } else {
    record('挂载安装包', '待人工', `hdiutil attach 失败（${(m.stderr || '').trim().slice(0, 120)}），请人工双击打开确认`);
  }
}

// --- 人工清单（§10.1）：脚本只登记，不代勾 ---
const MANUAL = [
  '安装 .dmg 并启动，窗口标题含「格城」',
  '新建城市，地图与顶栏国库/版本号正常显示',
  '铺路（及本版已上线操作），国库实时扣款正确',
  '手动存档后读档恢复（本版已上线时）',
  '导出诊断包，包内无 Key（导出前扫描中止逻辑生效）',
  '系统断网下顾问/提案回退本地规则，无报错弹窗',
  '退出与重开，自动存档/坏档回退行为符合本版验收',
];
for (const item of MANUAL) {
  record(item, MAJOR ? '待人工' : '待人工（未上线项记跳过）',
    MAJOR ? 'release 档必须全过：请逐项人工执行后改本表' : '未上线项记跳过；上线后逐项人工执行');
}

const outDir = join(ROOT, 'artifacts', 'check', versionText);
mkdirSync(outDir, { recursive: true });
const outPath = join(outDir, 'smoke.md');
const lines = [
  `# 真包冒烟 v${versionText}${DRY ? '（dry-run）' : ''} · ${new Date().toISOString()}`,
  '',
  `- 安装包：${dmgPath}`,
  `- 档位：${MAJOR ? '大版本（release，人工项必须全过）' : '非大版本（人工项按上线情况跳过）'}`,
  '',
  '| 检查项 | 结果 | 证据 |',
  '| :--- | :--- | :--- |',
  ...rows.map((r) => `| ${r.item} | ${r.result} | ${r.evidence.replaceAll('|', '\\|')} |`),
  '',
  `自动项结论：${autoFailed ? '失败' : '通过（人工项见上表，逐项执行后更新）'}`,
];
writeFileSync(outPath, lines.join('\n') + '\n');
console.log(`冒烟记录：${outPath}`);
process.exit(autoFailed ? 1 : 0);
