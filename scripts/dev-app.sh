#!/bin/bash
# 开发模式运行应用：vite build（~7s）+ debug 二进制（嵌入 dist，增量编译）。
# 比 release 重建快得多；不依赖 vite dev server（tauri debug 不加载 devUrl）。
# 用法：bash scripts/dev-app.sh
set -e
cd "$(dirname "$0")/.."

echo "[dev] vite build…"
(cd app && npm run build >/tmp/matrixstudy-vitebuild.log 2>&1)

cd app/src-tauri
echo "[dev] cargo build (debug)…"
cargo build
echo "[dev] 启动应用…"
exec ./target/debug/app
