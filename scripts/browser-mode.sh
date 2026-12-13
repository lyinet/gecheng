#!/usr/bin/env bash
# 浏览器验收模式一键启动：真内核服务（sim_http，8787）+ Vite 前端（1420，经 /api 代理转发），
# 然后在默认浏览器打开真内核模式页面。Ctrl-C 退出时两个进程一起停。
# 前提：已在仓库根执行过一次 pnpm install；Rust 工具链与 rust-toolchain.toml 一致。
# 端口：SIMCITY_HTTP_PORT 可改真内核服务端口（缺省 8787，Vite 代理同步读取该变量）。
set -euo pipefail

cd "$(dirname "$0")/.."
HTTP_PORT="${SIMCITY_HTTP_PORT:-8787}"
URL="http://127.0.0.1:1420/index.html?backend=http"
SERVER_PID=""
VITE_PID=""

cleanup() {
  trap - EXIT INT TERM
  [ -n "$SERVER_PID" ] && kill "$SERVER_PID" 2>/dev/null || true
  [ -n "$VITE_PID" ] && kill "$VITE_PID" 2>/dev/null || true
  wait 2>/dev/null || true
}
trap cleanup EXIT INT TERM

echo "[1/3] 构建真内核服务 sim_http（增量构建，首次约一分钟）…"
cargo build -p gecheng-desktop --bin sim_http

echo "[2/3] 启动真内核服务 http://127.0.0.1:${HTTP_PORT}/api/health …"
SIMCITY_HTTP_PORT="$HTTP_PORT" ./target/debug/sim_http &
SERVER_PID=$!
for _ in $(seq 1 40); do
  curl -fsS "http://127.0.0.1:${HTTP_PORT}/api/health" >/dev/null 2>&1 && break
  sleep 0.5
done
curl -fsS "http://127.0.0.1:${HTTP_PORT}/api/health" || {
  echo "真内核服务没有起来，请看上面 sim_http 的输出" >&2
  exit 1
}
echo "真内核服务就绪。"

echo "[3/3] 启动前端并打开浏览器：$URL"
SIMCITY_HTTP_PORT="$HTTP_PORT" pnpm --filter @gecheng/desktop dev &
VITE_PID=$!
for _ in $(seq 1 60); do
  curl -fsS "http://127.0.0.1:1420/api/health" >/dev/null 2>&1 && break
  sleep 0.5
done

echo ""
echo "============================================================"
echo "浏览器模式已就绪，地址：$URL"
echo "验收步骤见 docs/browser-acceptance.md（先重置城市再点）"
echo "按 Ctrl-C 停止（两个进程一起停）；服务日志就在本窗口上方"
echo "============================================================"
if command -v open >/dev/null 2>&1; then
  open "$URL" || true
fi

# 前台等任意一个进程退出，trap 负责收尾另一个
wait "$VITE_PID" 2>/dev/null || true
