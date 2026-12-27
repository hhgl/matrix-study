#!/usr/bin/env python3
"""Patch the npx-cached notebooklm-mcp package for MatrixStudy.

Two idempotent patches, re-applied safely on every rebuild:
1. chat.js — add zh-CN loading phrases to PLACEHOLDER_SNIPPETS so the
   stability detector does not return "正在深入了解详情..." as a final answer.
2. discover_notebooks tool — handlers.js/index.js/definitions.js gain a real
   remote scrape of notebook.google.com (the stock list_notebooks only reads
   the local library.json cache, which misses most notebooks).

Run from rebuild-app.sh after (re)installing the npx cache.
"""
import pathlib
import sys

HOME = pathlib.Path.home()


def patch_chat_placeholders(path: pathlib.Path) -> str:
    text = path.read_text(encoding="utf-8")
    if "MatrixStudy patch" in text and "正在阅读页面" in text:
        return "already"
    new_block = '''    // Chinese (zh-CN) loading phrases observed 2026-12 (MatrixStudy patch)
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
    "思考中",'''
    if "MatrixStudy patch" in text:
        start = text.find("    // Chinese (zh-CN) loading phrases observed 2026-12 (MatrixStudy patch)")
        end = text.find('"思考中",', start) + len('"思考中",')
        text = text[:start] + new_block + text[end:]
    elif '"後でもう一度お試しください",' in text:
        text = text.replace(
            '"後でもう一度お試しください",', '"後でもう一度お試しください",\n' + new_block, 1)
    else:
        return "anchor-missing"
    path.write_text(text, encoding="utf-8")
    return "patched"


DISCOVER_HANDLER = '''
// === MatrixStudy patch: discover_notebooks (real remote scrape) ===
ToolHandlers.prototype.handleDiscoverNotebooks = async function () {
    log.info(`🔧 [TOOL] discover_notebooks called (MatrixStudy patch)`);
    try {
        const context = await this.sessionManager.sharedContextManager.getOrCreateContext();
        const page = await context.newPage();
        let notebooks = [];
        try {
            await page.goto("https://notebook.google.com/", { waitUntil: "domcontentloaded", timeout: 60000 });
            await page.waitForTimeout(4000);
            // Dismiss cookie-consent dialogs (block the list DOM otherwise)
            for (const label of ["Accept all", "Agree", "I agree", "Accept", "Alle akzeptieren", "我同意", "全部接受"]) {
                const btn = page.locator(`button:has-text("${label}")`).first();
                if (await btn.isVisible({ timeout: 1000 }).catch(() => false)) {
                    await btn.click().catch(() => {});
                    await page.waitForTimeout(2000);
                    break;
                }
            }
            log.info(`  🌐 discover URL after consent: ${page.url()}`);
            await page.waitForSelector('a[href*="/notebook/"]', { timeout: 30000 });
            let stable = 0, lastCount = 0, lastHeight = 0;
            for (let i = 0; i < 60 && stable < 3; i++) {
                const info = await page.evaluate(() => ({
                    count: document.querySelectorAll('a[href*="/notebook/"]').length,
                    height: document.body ? document.body.scrollHeight : 0,
                }));
                if (info.count === lastCount && info.height === lastHeight) stable += 1; else stable = 0;
                lastCount = info.count; lastHeight = info.height;
                await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
                await page.waitForTimeout(700);
            }
            notebooks = await page.evaluate(() => {
                const seen = new Set(); const out = [];
                document.querySelectorAll('a[href*="/notebook/"]').forEach((a) => {
                    const m = (a.getAttribute("href") || "").match(/\\/notebook\\/([0-9a-f-]{8,})/i);
                    if (!m || seen.has(m[1])) return;
                    let title = (a.getAttribute("aria-label") || "").trim();
                    if (!title) {
                        const card = a.closest("mat-card, .notebook-card, li") || a;
                        title = ((card.innerText || a.innerText || "").trim().split("\\n")[0] || "").trim();
                    }
                    title = title.replace(/\\s+/g, " ").slice(0, 80);
                    if (!title) return;
                    seen.add(m[1]);
                    out.push({ id: m[1], title });
                });
                return out;
            });
        } finally {
            try { await page.close(); } catch {}
        }
        log.success(`✅ [TOOL] discover_notebooks completed (${notebooks.length} notebooks)`);
        return { success: true, data: { notebooks, count: notebooks.length } };
    } catch (error) {
        const errorMessage = error instanceof Error ? error.message : String(error);
        log.error(`❌ [TOOL] discover_notebooks failed: ${errorMessage}`);
        return { success: false, error: errorMessage };
    }
};
//# sourceMappingURL=handlers.js.map
'''


def patch_discover_handlers(path: pathlib.Path) -> str:
    text = path.read_text(encoding="utf-8")
    if "MatrixStudy patch: discover_notebooks" in text:
        return "already"
    if "//# sourceMappingURL=handlers.js.map" not in text:
        return "anchor-missing"
    text = text.replace("//# sourceMappingURL=handlers.js.map", DISCOVER_HANDLER.lstrip("\n"), 1)
    path.write_text(text, encoding="utf-8")
    return "patched"


def patch_discover_index(path: pathlib.Path) -> str:
    text = path.read_text(encoding="utf-8")
    if '"discover_notebooks"' in text:
        return "already"
    anchor = 'case "list_notebooks":\n                        result = await this.toolHandlers.handleListNotebooks();\n                        break;'
    if anchor not in text:
        return "anchor-missing"
    text = text.replace(
        anchor,
        anchor + '\n                    case "discover_notebooks":\n                        result = await this.toolHandlers.handleDiscoverNotebooks();\n                        break;',
        1,
    )
    path.write_text(text, encoding="utf-8")
    return "patched"


def patch_discover_definitions(path: pathlib.Path) -> str:
    text = path.read_text(encoding="utf-8")
    if "discoverNotebooksTool" in text:
        return "already"
    anchor = "export function buildToolDefinitions(library) {"
    if anchor not in text:
        return "anchor-missing"
    inject = anchor + '''
    const discoverNotebooksTool = {
        name: "discover_notebooks",
        description:
            "Scrape the FULL remote notebook list from notebook.google.com (MatrixStudy patch). " +
            "Slow (~1 min, scrolls the library page); use instead of list_notebooks when the local cache is stale.",
        inputSchema: { type: "object", properties: {}, additionalProperties: false },
    };'''
    text = text.replace(anchor, inject, 1)
    text = text.replace("...sourceTools,\n    ];", "...sourceTools,\n        discoverNotebooksTool,\n    ];", 1)
    path.write_text(text, encoding="utf-8")
    return "patched"


def main() -> int:
    base = HOME / ".npm/_npx"
    hits = sorted(base.glob("*/node_modules/notebooklm-mcp/dist/notebooklm/chat.js"))
    if not hits:
        print("notebooklm-mcp not found in npx cache; skipping patch")
        return 0
    for chat in hits:
        root = chat.parent.parent
        results = {
            "chat.js placeholders": patch_chat_placeholders(chat),
            "handlers.js discover": patch_discover_handlers(root / "tools/handlers.js"),
            "index.js discover": patch_discover_index(root / "index.js"),
            "definitions.js discover": patch_discover_definitions(root / "tools/definitions.js"),
        }
        rel = root.relative_to(base)
        for name, status in results.items():
            print(f"{rel}: {name}: {status}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
