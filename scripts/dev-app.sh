#!/bin/bash
# 开发模式运行应用：vite dev server + debug 二进制（增量编译，秒级）。
# 用法：bash scripts/dev-app.sh   （Ctrl+C 停止）
set -e
cd "$(dirname "$0")/.."

# 1) vite dev server（若 1432 未在监听）
if ! lsof -iTCP:1432 -sTCP:LISTEN >/dev/null 2>&1; then
  echo "[dev] 启动 vite dev server (端口 1432)…"
  (cd app && npm run dev >/tmp/matrixstudy-vite.log 2>&1 &)
  sleep 3
else
  echo "[dev] vite 已在运行"
fi

# 2) debug 构建 + 运行（增量，通常 <10s）
cd app/src-tauri
echo "[dev] cargo build (debug)…"
cargo build
echo "[dev] 启动应用…"
exec ./target/debug/app
