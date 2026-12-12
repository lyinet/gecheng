#!/usr/bin/env node
// 格城迭代记录生成脚本（tech-architecture §3.4、D-V-21，格式照 docs/iterations/TEMPLATE.md）。
// 用法（门禁通过后、打 tag 前运行）：
//   node scripts/release-note.mjs --tier <首版|小|稍大|大|热修|回滚> --summary "<一句话>" [--root <dir>]
// 自动部分：版本号/档位/日期/上一版本/commit、git log 与 diff --stat 原文、报告路径与 SHA-256。
// D-V-21：目标 docs/iterations/v<VERSION>.md 已存在时，以它为底稿，仅填写仍保持模板原样的
// 自动占位符，不动其余内容；若这些自动占位符已全部填过则报错退出，不改文件。
import { existsSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';

// Git 标准空树对象哈希，用于首版（无上一个 tag 时）完整统计从首次提交到 HEAD 的文件改动。
const EMPTY_TREE_HASH = '4b825dc642cb6eb9a060e54bf8d69288fbee4904';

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
const logText = prev
  ? gitOut(['log', '--oneline', `${prev}..HEAD`])
  : gitOut(['log', '--oneline', 'HEAD']);
const diffText = prev
  ? gitOut(['diff', '--stat', `${prev}..HEAD`])
  : gitOut(['diff', '--stat', EMPTY_TREE_HASH, 'HEAD']);
const head = gitOut(['rev-parse', 'HEAD']) || '(未知)';

const reportRel = `artifacts/check/${versionText}/report.md`;
const reportPath = join(ROOT, reportRel);
const reportSha = existsSync(reportPath)
  ? createHash('sha256').update(readFileSync(reportPath)).digest('hex')
  : null;
const reportReplacement = reportSha
  ? `报告：\`${reportRel}\`（SHA-256：${reportSha}）。`
  : `报告：\`${reportRel}\`（⚠️ 未生成：先跑 pnpm check，缺测试与门禁结果不放行）。`;

// 按模板定义的自动占位符清单逐项替换，返回替换后的文本与实际命中的占位符数量。
function fillAutoPlaceholders(source) {
  const replacements = [
    { pattern: /^# v<A\.B\.C\.D> 迭代记录/m, value: `# ${tag} 迭代记录` },
    {
      pattern: '| 版本号 | v<A.B.C.D>（工程三段号 <A.B.(C×1000+D)>） |',
      value: `| 版本号 | ${tag}（工程三段号 ${semver}） |`,
    },
    { pattern: '| 日期 | YYYY-MM-DD |', value: `| 日期 | ${today} |` },
    {
      pattern: '| 档位 | 首版 / 小（D+1）/ 稍大（C+1）/ 大（B+1）/ 热修 / 回滚 |',
      value: `| 档位 | ${TIER} |`,
    },
    { pattern: '| 上一版本 | v<…> |', value: `| 上一版本 | ${prev ?? '无（首版）'} |` },
    {
      pattern: '| Tag / commit | `v<A.B.C.D>` / `<commit hash>`（自动） |',
      value: `| Tag / commit | \`${tag}\` / \`${head}\`（自动） |`,
    },
    {
      pattern: /^一句话：玩家在这一版能看到、能玩到什么。/m,
      value: `一句话：${SUMMARY}`,
    },
    {
      pattern: '<粘贴 git diff --stat <上一 tag>..HEAD 的原始输出（打 tag 前采集）>',
      value: diffText || '(无输出：区间内无文件改动或 git 不可用)',
    },
    {
      pattern: '<粘贴输出>',
      value: logText || '(无提交记录)',
    },
    {
      pattern: '报告：`artifacts/check/<版本号>/report.md`。',
      value: reportReplacement,
    },
  ];

  let text = source;
  let filledCount = 0;
  for (const { pattern, value } of replacements) {
    const matched = typeof pattern === 'string' ? text.includes(pattern) : pattern.test(text);
    if (matched) {
      text = text.replace(pattern, () => value);
      filledCount += 1;
    }
  }
  return { text, filledCount };
}

const outRel = `docs/iterations/${tag}.md`;
const outPath = join(ROOT, outRel);
const existed = existsSync(outPath);

let baseText;
if (existed) {
  baseText = readFileSync(outPath, 'utf8');
} else {
  const templatePath = join(ROOT, 'docs/iterations/TEMPLATE.md');
  if (!existsSync(templatePath)) fail(`找不到模板：${templatePath}`);
  baseText = readFileSync(templatePath, 'utf8');
}

const { text: filledText, filledCount } = fillAutoPlaceholders(baseText);
if (existed && filledCount === 0) {
  fail(`${outRel} 的自动占位符已全部填写，拒绝覆盖。请直接人工编辑该文件，不要重跑生成。`);
}

// 仅在首次生成或本次确实回填了占位符时，清理模板头部的「使用说明」注释段。
const finalText = filledText.replace(/<!--[\s\S]*?使用说明[\s\S]*?-->\s*/, '');

mkdirSync(join(ROOT, 'docs/iterations'), { recursive: true });
writeFileSync(outPath, finalText.endsWith('\n') ? finalText : finalText + '\n');
console.log(existed ? `已以 ${outRel} 为底稿回填 ${filledCount} 处自动占位符` : `已生成 ${outRel}`);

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
