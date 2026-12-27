#!/usr/bin/env python3
"""Patch the npx-cached notebooklm-mcp chat placeholder list with zh-CN phrases.

NotebookLM's Chinese UI streams "正在深入了解详情..." into the answer container
while Gemini thinks. The upstream package only lists EN/DE/FR/ES/PT/IT/NL/JA
phrases, so the stability detector locks onto the placeholder and returns it as
the final answer (9-char answers). Idempotent: safe to run on every rebuild.
Run from rebuild-app.sh after (re)installing the npx cache.
"""
import pathlib
import sys

ANCHOR = '"後でもう一度お試しください",'
ADDITION = ANCHOR + """
    // Chinese (zh-CN) loading phrases observed 2026-12 (MatrixStudy patch)
    "正在深入了解详情",
    "正在阅读页面",
    "正在生成回答",
    "正在创建回答",
    "正在获取要点",
    "正在获取上下文",
    "正在浏览来源",
    "正在读取资料",
    "正在读取完整章节",
    "正在查看范围",
    "正在打开笔记",
    "正在分析文件",
    "正在搜索文档",
    "正在搜索来源",
    "正在扫描来源",
    "正在处理请求",
    "正在解析数据",
    "正在收集事实",
    "加载中",
    "请稍候",
    "思考中","""


def main() -> int:
    base = pathlib.Path.home() / ".npm/_npx"
    hits = sorted(base.glob("*/node_modules/notebooklm-mcp/dist/notebooklm/chat.js"))
    if not hits:
        print("notebooklm-mcp not found in npx cache; skipping patch")
        return 0
    patched = 0
    for path in hits:
        text = path.read_text(encoding="utf-8")
        if "MatrixStudy patch" in text and "正在阅读页面" in text:
            print(f"already patched: {path}")
            continue
        if ANCHOR not in text:
            print(f"anchor missing, skipped: {path}")
            continue
        path.write_text(text.replace(ANCHOR, ADDITION, 1), encoding="utf-8")
        print(f"patched: {path}")
        patched += 1
    return 0 if patched or hits else 1


if __name__ == "__main__":
    sys.exit(main())
