#!/usr/bin/env node
// 格城装好的 .app 真机点击冒烟（v0.0.0.4 「点击无反应」回归）。
//
// 浏览器 E2E 走 ?e2e=1 的 MockSimBridge，测不到 Tauri 壳层；这里直接启动装好的程序，
// 用 cua-driver 发系统级点击与鼠标拖拽（真实 pointer 事件进 WKWebView），
// 从点工具到地图上落下道路，断言国库确实被内核扣款。
//
// 用法：node scripts/gui-smoke.mjs [--app /Applications/格城.app]
// 依赖：cua-driver（需要辅助功能与录屏权限）。结果打印到终端，任一项失败退出码 1。
import { spawnSync, spawn } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const args = process.argv.slice(2);
const appIdx = args.indexOf('--app');
const APP = resolve(appIdx >= 0 ? args[appIdx + 1] : '/Applications/格城.app');
const BIN = join(APP, 'Contents/MacOS/gecheng-desktop');
const shotDir = mkdtempSync(join(tmpdir(), 'gecheng-gui-'));

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// 所有调用共用一个会话：drag 的像素坐标依赖同一会话里最近一次截图
function cua(tool, payload) {
  const r = spawnSync('cua-driver', [tool, JSON.stringify({ session: 'gecheng-gui-smoke', ...payload })], { encoding: 'utf8', timeout: 60000 });
  const out = r.stdout ?? '';
  try {
    return JSON.parse(out);
  } catch {
    return { ok: false, raw: out + (r.stderr ?? '') };
  }
}

let failed = false;
const results = [];
function check(item, ok, evidence) {
  results.push({ item, ok, evidence });
  if (!ok) failed = true;
  console.log(`${ok ? '通过' : '失败'}  ${item}：${evidence}`);
}

// 读窗口：返回无障碍树文本与元素表（同时刷新截图坐标系，供拖拽使用）
function readTree(win) {
  const s = cua('get_window_state', {
    pid: win.pid,
    window_id: win.window_id,
    max_elements: 120,
    tree_format: 'both',
    screenshot_out_file: join(shotDir, `w-${Date.now()}.png`),
  });
  const elements = s.elements ?? [];
  return { tree: s.tree_markdown ?? '', elements, width: s.screenshot_width, height: s.screenshot_height };
}

// 「国库余额」标签后紧跟的那一行就是金额
function treasuryOf(elements) {
  const i = elements.findIndex((e) => e.label === '国库余额');
  return i >= 0 ? elements[i + 1]?.value ?? null : null;
}

// WebKit 把 aria-pressed=true 映射为 AXCheckBox value "1"
function pressedOf(elements, label) {
  return elements.find((e) => e.role === 'AXCheckBox' && e.label === label)?.value ?? null;
}
const yuan = (s) => (s && /¥[\d,]+/.test(s) ? Number(s.replace(/[¥,]/g, '')) : NaN);

function press(app, role, name) {
  const r = cua('run_steps', { app, steps: [{ click: { role, name } }] });
  return r.ok === true;
}

async function main() {
  spawnSync('pkill', ['-f', BIN]);
  await sleep(800);
  const child = spawn(BIN, [], { stdio: 'ignore', detached: true });
  child.unref();

  // 等窗口与首屏快照
  let win = null;
  for (let i = 0; i < 30 && !win; i++) {
    await sleep(500);
    const list = cua('list_windows', {});
    win = (list.windows ?? []).find((w) => w.pid === child.pid && w.title === '格城') ?? null;
  }
  if (!win) {
    check('启动出窗口', false, `pid ${child.pid} 15 秒内没有「格城」窗口`);
    return;
  }
  check('启动出窗口', true, `pid ${win.pid} window ${win.window_id}`);

  // WebView 首次挂上无障碍树要一点时间；等到 HUD 出现，最多 10 秒
  let tree, elements, width, height;
  for (let i = 0; i < 20; i++) {
    ({ tree, elements, width, height } = readTree(win));
    if (elements.some((e) => e.label === '国库余额')) break;
    await sleep(500);
  }
  await sleep(800);
  ({ tree, elements, width, height } = readTree(win));
  const t0 = treasuryOf(elements);
  check('首屏全量快照到达（国库不是 ¥--）', yuan(t0) > 0, `国库 ${t0}`);

  // 顶栏倍速：按下后由内核回推帧决定高亮
  for (const label of ['1x', '2x', '4x', '暂停']) {
    const ok = press('格城', 'checkbox', label);
    await sleep(600);
    ({ elements } = readTree(win));
    const v = pressedOf(elements, label);
    check(`顶栏「${label}」高亮（内核回推）`, ok && v === '1', `pressed=${v}`);
  }

  // 财政抽屉开、关
  press('格城', 'button', '财政');
  await sleep(500);
  ({ tree } = readTree(win));
  check('财政抽屉打开', tree.includes('财政收支'), tree.includes('财政收支') ? '出现「财政收支」' : '抽屉未出现');
  press('格城', 'button', '关闭财政抽屉');
  await sleep(500);
  ({ elements } = readTree(win));
  check('财政抽屉关闭', !elements.some((e) => e.label === '关闭财政抽屉'), '');

  check('回正按钮可按', press('格城', 'button', '回正'), '');

  // 工具切换：模式徽标跟着变
  for (const [name, mode] of [['住宅区', '区划模式'], ['推土机', '拆除模式'], ['普通道路', '道路模式']]) {
    press('格城', 'button', name);
    await sleep(400);
    ({ tree } = readTree(win));
    check(`浮岛「${name}」`, tree.includes(mode), tree.includes(mode) ? mode : '模式徽标没变');
  }

  // 道路模式下在地图中央真鼠标拖拽一段，松手后内核扣款
  ({ elements, width, height } = readTree(win));
  const before = yuan(treasuryOf(elements));
  const cx = Math.round(width * 0.45);
  const cy = Math.round(height * 0.5);
  const drag = cua('drag', {
    pid: win.pid, window_id: win.window_id,
    from_x: cx, from_y: cy, to_x: cx + 120, to_y: cy, duration_ms: 800, steps: 24,
  });
  await sleep(1200);
  ({ elements } = readTree(win));
  const after = yuan(treasuryOf(elements));
  check('地图拖拽铺路（国库扣款）', after < before,
    `拖拽 ${drag.ok === false ? '下发失败 ' + (drag.raw ?? '') : '已下发'}；国库 ${before} → ${after}`);
}

await main();
spawnSync('pkill', ['-f', BIN]);
console.log(`\n${failed ? '有失败项' : '全部通过'}（截图目录 ${shotDir}）`);
process.exit(failed ? 1 : 0);
