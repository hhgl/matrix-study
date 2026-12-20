// Renders assistant chat text as Markdown with KaTeX math (inline $..$ and
// block $$..$$). Pure function so the markup can be unit-tested without a DOM.
// The output is raw HTML: callers (e.g. ChatPanel) must use v-html and trust
// the source — in this app only the LLM stream flows through here, never raw
// user input.

import MarkdownIt from "markdown-it";
// markdown-it-katex is published as a CJS module whose export IS the plugin
// function. The `* as` form yields a Module namespace which markdown-it's
// `use()` rejects, so we import the default and pass it through.
import mdKatex from "markdown-it-katex";
import mdCjkFriendly from "markdown-it-cjk-friendly";
import "katex/dist/katex.min.css";
import katex from "katex";
import { autoWrapMath } from "./autoWrapMath";

/**
 * Models frequently ignore the "$...$ only" instruction and emit the other
 * standard LaTeX delimiters \(...\) / \[...\], which markdown-it-katex cannot
 * parse (they render as raw text — and worse, autoWrapMath then treats `\(`
 * as a bare command and partially wraps fragments, mangling tables). Convert
 * paired delimiters to dollars up front; code spans are left untouched. An
 * unpaired opener (mid-stream) stays verbatim until its closer arrives.
 */
function normalizeMathDelimiters(src: string): string {
  const masks: string[] = [];
  const masked = src
    .replace(/```[\s\S]*?```/g, (m) => {
      masks.push(m);
      return `\u0000CODE${masks.length - 1}\u0000`;
    })
    .replace(/`[^`\n]*`/g, (m) => {
      masks.push(m);
      return `\u0000CODE${masks.length - 1}\u0000`;
    });
  const out = masked
    .replace(/\\\(([\s\S]*?)\\\)/g, (_m, inner: string) => `$${inner}$`)
    .replace(/\\\[([\s\S]*?)\\\]/g, (_m, inner: string) => `$$${inner}$$`);
  return out.replace(/\u0000CODE(\d+)\u0000/g, (_m, i: string) => masks[Number(i)]);
}

const md = new MarkdownIt({
  html: false, // escape raw HTML; the LLM output is not trusted
  linkify: true,
  breaks: false,
  typographer: false,
});

md.use(mdKatex);
// CommonMark's emphasis flanking rules leave `**` literal when it sits next
// to CJK punctuation (e.g. 进入**【阶段三】**) — the plugin fixes exactly that.
md.use(mdCjkFriendly);

/**
 * Hides unanswered [[GEN_IMAGE: ...]] markers while the stream is running
 * or while the backend is generating: the marker is a backend protocol,
 * not content, so the bubble shows a progress note until ChatEvent::image
 * swaps in the finished markdown. Global: text may carry several markers.
 */
export function hideImageMarkers(src: string): string {
  return src.replace(/\[\[GEN_IMAGE:[\s\S]*?(?:\]\]|$)/g, "\u3010\u751f\u56fe\u4e2d\u2026\u3011");
}

export function renderMarkdown(src: string): string {
  if (!src) return "";
  // Repair any bare LaTeX the model emitted without $...$ delimiters before
  // markdown runs, otherwise it shows as raw text (and markdown's text
  // escaping mangles the backslashes). Already-delimited math/code is left
  // untouched by autoWrapMath.
  return md.render(autoWrapMath(normalizeMathDelimiters(src)));
}

// Plain-text surfaces that must still show math (followup-question chips get
// the model's `\(theta\)`-style lines verbatim). Normalizes the delimiters,
// renders $...$ / $$...$$ spans with KaTeX, and HTML-escapes everything else.
export function renderMathText(text: string): string {
  const normalized = normalizeMathDelimiters(text);
  const pattern = /\$\$([\s\S]+?)\$\$|\$([^$\n]+?)\$/g;
  let out = "";
  let cursor = 0;
  for (const match of normalized.matchAll(pattern)) {
    out += escapeHtml(normalized.slice(cursor, match.index));
    const display = match[1] !== undefined;
    const tex = (match[1] ?? match[2] ?? "").trim();
    out += katex.renderToString(tex, { throwOnError: false, displayMode: display });
    cursor = match.index + match[0].length;
  }
  out += escapeHtml(normalized.slice(cursor));
  return out;
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

/**
 * 研究助手展示层剥掉 [S1] / [S1, S2] / [S2 §V-C p.6] 式来源标注：引用折叠卡已从回答下方
 * 移除，这些标记没有可见锚点，只剩阅读噪音。仅在渲染/复制前使用——
 * 持久化的 turn.text 保留原标注，溯源能力不受影响。
 * 数学定界符 \[...\] 以反斜杠开头，不会被此匹配误伤。
 */
export function stripCitationMarkers(src: string): string {
  return src.replace(/\s*\[S\d+[^\[\]]*\]/g, "");
}
