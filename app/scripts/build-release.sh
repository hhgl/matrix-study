#!/bin/bash
# MatrixStudy release 构建脚本。
# 背景：tauri CLI (2.11.4) 环境下调 cargo build --bins 会把 target/release/app 写成
# paper_overview 的产物（cargo bin 输出错位，坏产物恒为 5844688 字节 / md5 6ae5ab70…）。
# 规避：cargo 手动构建（此路径产物正确），tauri CLI 只负责打包（tauri bundle 不触发 cargo）。
set -euo pipefail
cd "$(dirname "$0")/.."
APP_BIN=src-tauri/target/release/app

npm run build

(cd src-tauri && cargo build --bins --features tauri/custom-protocol --release)

SIZE=$(stat -f %z "$APP_BIN")
if [ "$SIZE" -lt 10000000 ]; then
  echo "build-release: target/release/app 异常 ($SIZE B)，从 deps 恢复" >&2
  GOOD=$(ls -S src-tauri/target/release/deps/app-* 2>/dev/null | head -1)
  [ "$(stat -f %z "$GOOD")" -gt 10000000 ] || { echo "build-release: 恢复失败" >&2; exit 1; }
  cp "$GOOD" "$APP_BIN"
fi
echo "build-release: app 二进制 $(stat -f %z "$APP_BIN") 字节 ✓"

PATH="/opt/homebrew/opt/node@22/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:$HOME/.cargo/bin" \
  npx tauri bundle --bundles app,dmg

echo "build-release: 产物位于 src-tauri/target/release/bundle/"
