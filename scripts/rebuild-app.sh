#!/bin/bash
# 重新编译 release 并把新二进制同步进 .app bundle（cargo build 不会更新 bundle 内的拷贝）。
# 用法: scripts/rebuild-app.sh [--frontend-only]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT/app"
# 先构建前端，cargo 再把它嵌进二进制（顺序反了会嵌入上一轮的旧 dist）
npm run build
if [[ "${1:-}" != "--frontend-only" ]]; then
  (cd src-tauri && cargo build --release)
fi
BIN=src-tauri/target/release/app
BUNDLE=src-tauri/target/release/bundle/macos/MatrixStudy.app/Contents/MacOS/app
cp "$BIN" "$BUNDLE"
codesign --force -s - src-tauri/target/release/bundle/macos/MatrixStudy.app
# notebooklm-mcp zh-CN loading-phrase + discover_notebooks patches (idempotent; MCP daemon spawns fresh per app start)
python3 "$ROOT/scripts/patch-notebooklm-mcp.py"
echo "bundle updated: $BUNDLE"
