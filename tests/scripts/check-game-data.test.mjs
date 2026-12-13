#!/usr/bin/env node
// 第 7 步 game-data 自检的单测（v0.0.1.0 缺陷修复）：覆盖 rules_profile「到期仍开着」与解析失败。
// 运行：node tests/scripts/check-game-data.test.mjs
// 做法：每个用例建一个 --root 临时 fixture（VERSION + buildings.json + rules_profile.json），
//       子进程调用 `node scripts/check.mjs --game-data-only --root <fixture>`，解析其 JSON 结果断言。
import { spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const CHECK = join(REPO, 'scripts/check.mjs');
const BUILDINGS = readFileSync(join(REPO, 'packages/game-data/buildings.json'), 'utf8');

const roots = [];
function makeRoot(rulesProfileText) {
  const d = mkdtempSync(join(tmpdir(), 'gc-gamedata-'));
  roots.push(d);
  mkdirSync(join(d, 'packages/game-data'), { recursive: true });
  writeFileSync(join(d, 'VERSION'), '0.0.1.0\n');
  writeFileSync(join(d, 'packages/game-data/buildings.json'), BUILDINGS);
  writeFileSync(join(d, 'packages/game-data/rules_profile.json'), rulesProfileText);
  return d;
}
function runGameDataOnly(root) {
  const r = spawnSync('node', [CHECK, '--game-data-only', '--root', root], { encoding: 'utf8' });
  const tail = (r.stdout || '').trim().split('\n').filter(Boolean).pop();
  let json = null;
  try { json = JSON.parse(tail); } catch { /* 保留 null */ }
  return { code: r.status, json, raw: `${r.stdout}${r.stderr}`.trim() };
}

let failures = 0;
function check(cond, label, detail) {
  if (cond) {
    console.log(`PASS  ${label}`);
  } else {
    failures += 1;
    console.log(`FAIL  ${label}\n      详情：${detail}`);
  }
}

try {
  // 用例 1：E1 到期（removedAt=0.0.1.0）仍开启 → 失败并点名 E1
  const r1 = runGameDataOnly(makeRoot(JSON.stringify([
    { id: 'E1', effectiveAt: '0.0.0.3', removedAt: '0.0.1.0', enabled: true },
    { id: 'E2', effectiveAt: '0.0.0.3', removedAt: '0.0.2.0', enabled: false },
  ])));
  check(
    r1.code !== 0 && r1.json && r1.json.status === 'fail' && /E1/.test(r1.json.note || ''),
    'E1 到移除版本仍开启 → 判失败并点名 E1',
    JSON.stringify(r1.json || r1.raw),
  );

  // 用例 2：E2–E4 未到移除版本（removedAt 均 > 0.0.1.0）→ 通过；E1 已关闭
  const r2 = runGameDataOnly(makeRoot(JSON.stringify([
    { id: 'E1', effectiveAt: '0.0.0.3', removedAt: '0.0.1.0', enabled: false },
    { id: 'E2', effectiveAt: '0.0.0.3', removedAt: '0.0.2.0', enabled: true },
    { id: 'E3', effectiveAt: '0.0.0.3', removedAt: '0.0.3.0', enabled: true },
    { id: 'E4', effectiveAt: '0.0.0.3', removedAt: '0.0.5.0', enabled: true },
  ])));
  check(
    r2.code === 0 && r2.json && r2.json.status === 'pass',
    'E2–E4 未到期 → 判通过',
    JSON.stringify(r2.json || r2.raw),
  );

  // 用例 3：rules_profile.json 坏 JSON → 判失败
  const r3 = runGameDataOnly(makeRoot('{ this is not json '));
  check(
    r3.code !== 0 && r3.json && r3.json.status === 'fail' && /解析失败/.test(r3.json.note || ''),
    'rules_profile.json 解析失败 → 判失败',
    JSON.stringify(r3.json || r3.raw),
  );
} finally {
  for (const d of roots) { try { rmSync(d, { recursive: true, force: true }); } catch { /* 忽略清理失败 */ } }
}

if (failures) {
  console.error(`\n${failures} 个用例失败`);
  process.exit(1);
}
console.log('\n全部用例通过');
