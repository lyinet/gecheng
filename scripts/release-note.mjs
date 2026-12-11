#!/usr/bin/env node
// 格城迭代记录生成脚本（tech-architecture §3.4，格式照 docs/iterations/TEMPLATE.md）。
// 用法（门禁通过后、打 tag 前运行）：
//   node scripts/release-note.mjs --tier <首版|小|稍大|大|热修|回滚> --summary "<一句话>" [--root <dir>]
// 自动部分：版本号/档位/日期/上一版本/commit、git log 与 diff --stat 原文、报告路径与 SHA-256。
// 其余部分（做了哪些事、测试结果细节、遗留问题、签收）由各角色人工补写；缺「测试与门禁结果」不放行。
import { existsSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';

const args = process.argv.slice(2);
const getArg = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : null;
};
const ROOT = resolve(getArg('--root') ?? process.cwd());
const TIER = getArg('--tier');
const SUMMARY = getArg('--summary');
const TIERS = ['首版', '小', '稍大', '大', '热修', '回滚'];

function fail(msg) {
  console.error(`release-note.mjs：${msg}`);
  process.exit(1);
}
if (!TIER || !TIERS.includes(TIER)) fail(`--tier 必填且只能是 ${TIERS.join('|')}：收到 ${JSON.stringify(TIER)}`);
if (!SUMMARY) fail('--summary 必填（玩家能看到的新东西，一句话）');

function sh(cmd, cmdArgs) {
  const r = spawnSync(cmd, cmdArgs, { cwd: ROOT, encoding: 'utf8' });
  return { status: r.status ?? 1, stdout: r.stdout ?? '', stderr: r.stderr ?? '' };
}
const gitOut = (a) => {
  const r = sh('git', a);
  return r.status === 0 ? r.stdout.trim() : '';
};

const versionText = readFileSync(join(ROOT, 'VERSION'), 'utf8').trim();
const [A, B, C, D] = versionText.split('.').map(Number);
if ([A, B, C, D].some((n) => !Number.isInteger(n))) fail(`VERSION 不是四段号：${versionText}`);
const semver = `${A}.${B}.${C * 1000 + D}`;
const tag = `v${versionText}`;
const today = new Date().toISOString().slice(0, 10);

// 上一个四段号 tag（排除本版 tag 自身）；没有则从首个提交算起。
function previousTag() {
  const r = sh('git', ['tag', '--list', 'v*.*.*.*', '--sort=-version:refname']);
  if (r.status !== 0) return null;
  for (const t of r.stdout.split('\n').map((s) => s.trim()).filter(Boolean)) {
    if (t !== tag) return t;
  }
  return null;
}
const prev = previousTag();
const rootCommit = gitOut(['rev-list', '--max-parents=0', 'HEAD']);
const range = prev ? `${prev}..HEAD` : rootCommit ? `${rootCommit}^..HEAD` : 'HEAD';
const logText = prev || rootCommit
  ? gitOut(['log', '--oneline', range])
  : gitOut(['log', '--oneline']);
const diffText = prev || rootCommit
  ? gitOut(['diff', '--stat', range])
  : gitOut(['diff', '--stat', rootCommit, 'HEAD']);
const head = gitOut(['rev-parse', 'HEAD']) || '(未知)';

const templatePath = join(ROOT, 'docs/iterations/TEMPLATE.md');
if (!existsSync(templatePath)) fail(`找不到模板：${templatePath}`);
let text = readFileSync(templatePath, 'utf8');

// 删掉模板头部的「使用说明」注释段（生成后删除本段）。
text = text.replace(/<!--[\s\S]*?使用说明[\s\S]*?-->\s*/, '');

text = text.replace(/^# v<A\.B\.C\.D> 迭代记录/m, `# ${tag} 迭代记录`);
text = text.replace('| 版本号 | v<A.B.C.D>（工程三段号 <A.B.(C×1000+D)>） |',
  `| 版本号 | ${tag}（工程三段号 ${semver}） |`);
text = text.replace('| 日期 | YYYY-MM-DD |', `| 日期 | ${today} |`);
text = text.replace('| 档位 | 首版 / 小（D+1）/ 稍大（C+1）/ 大（B+1）/ 热修 / 回滚 |',
  `| 档位 | ${TIER} |`);
text = text.replace('| 上一版本 | v<…> |', `| 上一版本 | ${prev ?? '无（首版）'} |`);
text = text.replace('| Tag / commit | `v<A.B.C.D>` / `<commit hash>`（自动） |',
  `| Tag / commit | \`${tag}\` / \`${head}\`（自动） |`);
text = text.replace(/^一句话：玩家在这一版能看到、能玩到什么。/m, `一句话：${SUMMARY}`);
text = text.replace('<粘贴 git diff --stat <上一 tag>..HEAD 的原始输出（打 tag 前采集）>',
  diffText || '(无输出：区间内无文件改动或 git 不可用)');
text = text.replace('<粘贴输出>', logText || '(无提交记录)');

const reportRel = `artifacts/check/${versionText}/report.md`;
const reportPath = join(ROOT, reportRel);
const reportSha = existsSync(reportPath)
  ? createHash('sha256').update(readFileSync(reportPath)).digest('hex')
  : null;
if (reportSha) {
  text = text.replace('报告：`artifacts/check/<版本号>/report.md`。',
    `报告：\`${reportRel}\`（SHA-256：${reportSha}）。`);
} else {
  text = text.replace('报告：`artifacts/check/<版本号>/report.md`。',
    `报告：\`${reportRel}\`（⚠️ 未生成：先跑 pnpm check，缺测试与门禁结果不放行）。`);
}

const outRel = `docs/iterations/${tag}.md`;
const outPath = join(ROOT, outRel);
if (existsSync(outPath)) fail(`${outRel} 已存在，不覆盖。人工部分未补完时请直接编辑，不要重跑生成。`);
mkdirSync(join(ROOT, 'docs/iterations'), { recursive: true });
writeFileSync(outPath, text.endsWith('\n') ? text : text + '\n');
console.log(`已生成 ${outRel}`);

// CHANGELOG：插入标记下方加一条摘要。
const changelogPath = join(ROOT, 'docs/CHANGELOG.md');
if (!existsSync(changelogPath)) fail(`找不到 ${changelogPath}，迭代记录已生成但 CHANGELOG 未更新`);
let changelog = readFileSync(changelogPath, 'utf8');
const entry = `## ${tag} · ${today} · ${TIER}\n- ${SUMMARY}（[迭代记录](${outRel.replace('docs/', '')}））\n\n`;
const marker = '<!-- 新版本插在这一行下面 -->';
if (changelog.includes(`## ${tag} ·`)) {
  console.log('CHANGELOG 已有本版摘要，不重复插入');
} else if (changelog.includes(marker)) {
  changelog = changelog.replace(marker, `${marker}\n\n${entry.trimEnd()}`);
  writeFileSync(changelogPath, changelog.endsWith('\n') ? changelog : changelog + '\n');
  console.log('已更新 docs/CHANGELOG.md');
} else {
  fail('CHANGELOG 找不到插入标记 <!-- 新版本插在这一行下面 -->，未更新 CHANGELOG');
}

console.log('下一步：人工补写「做了哪些事 / 测试与门禁结果 / 遗留问题 / 签收」，再跑 pnpm check --release-note 通过后打 tag。');
