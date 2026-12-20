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

interface MathSpan {
  display: boolean;
  tex: string;
}

// Placeholder must be ASCII with no Markdown meaning (NUL cannot be used —
// markdown-it replaces it with U+FFFD, breaking post-render substitution).
// A literal "%%MATH0%%" in model output could collide; astronomically
// unlikely and only ever cosmetic, so accepted.
const mathPlaceholder = (n: number) => `%%MATH${n}%%`;

function isEscapedDollar(s: string, at: number): boolean {
  let backslashes = 0;
  for (let k = at - 1; k >= 0 && s[k] === "\\"; k--) backslashes++;
  return backslashes % 2 === 1;
}

/**
 * Pulls $...$ / $$...$$ spans out of the source and replaces them with inert
 * placeholders, before Markdown parsing runs. This is the universal fix for
 * math interacting with Markdown rules: the table tokenizer splits cells on
 * `|` BEFORE the math plugin sees the cell, so `$\mathcal{E}\{|h_k|^2\}$`
 * shredded the whole row into unpaired `$` fragments; emphasis/underscores
 * inside formulas had the same class of problem. With math reduced to
 * %%MATHn%%, no formula character can ever reach a Markdown rule.
 *
 * Pairing rules (pandoc-style, to survive ordinary prose):
 * - code spans/fences are masked first, so `$` in code never pairs;
 * - display `$$...$$` may span lines; inline `$...$` stays on one line;
 * - an opener must not be followed by whitespace;
 * - a closer must not be preceded by whitespace nor followed by a digit
 *   (currency "卖 $100，另一部卖 $200" must never typeset);
 * - `\$` is copied verbatim (markdown-it renders it as a literal `$`) and
 *   skipped when scanning for closers;
 * - unclosed openers (mid-stream) stay verbatim until their closer arrives.
 */
// Exported for unit tests — pure function, no markdown state.
export function extractMath(src: string): { text: string; spans: MathSpan[] } {
  // Mask code so `$` inside code never pairs, then restore after scanning
  // (the restored `$` can no longer be seen by this pass).
  const codeMasks: string[] = [];
  const masked = src
    .replace(/```[\s\S]*?```/g, (m) => {
      codeMasks.push(m);
      return `%%CODE${codeMasks.length - 1}%%`;
    })
    .replace(/`[^`\n]*`/g, (m) => {
      codeMasks.push(m);
      return `%%CODE${codeMasks.length - 1}%%`;
    });

  const spans: MathSpan[] = [];
  let out = "";
  let i = 0;
  while (i < masked.length) {
    const ch = masked[i];
    // Copy a backslash together with the char it escapes verbatim: `\$` is a
    // literal dollar, `\\` is a linebreak, and bare commands (\alpha, \{, …)
    // must reach autoWrapMath untouched.
    if (ch === "\\") {
      out += masked.slice(i, i + 2);
      i += 2;
      continue;
    }
    if (ch !== "$") {
      out += ch;
      i++;
      continue;
    }
    if (masked[i + 1] === "$") {
      // Display math: find the next unescaped closing $$ (may span lines).
      let close = -1;
      let j = i + 2;
      for (;;) {
        const c = masked.indexOf("$$", j);
        if (c < 0) break;
        if (isEscapedDollar(masked, c)) {
          j = c + 2;
          continue;
        }
        close = c;
        break;
      }
      const tex = close >= 0 ? masked.slice(i + 2, close) : "";
      if (close >= 0 && tex.trim()) {
        spans.push({ display: true, tex });
        out += mathPlaceholder(spans.length - 1);
        i = close + 2;
        continue;
      }
      out += "$$"; // unclosed (mid-stream) — stay verbatim
      i += 2;
      continue;
    }
    // Inline math: opener must not be followed by whitespace.
    const next = masked[i + 1];
    if (!next || /\s/.test(next)) {
      out += "$";
      i++;
      continue;
    }
    const lineEnd = masked.indexOf("\n", i + 1);
    let close = -1;
    let j = i + 1;
    for (;;) {
      const c = masked.indexOf("$", j);
      if (c < 0 || (lineEnd >= 0 && c > lineEnd)) break;
      if (isEscapedDollar(masked, c)) {
        j = c + 1;
        continue;
      }
      const prev = masked[c - 1];
      if (!prev || /\s/.test(prev)) {
        j = c + 1;
        continue;
      }
      if (/\d/.test(masked[c + 1] ?? "")) {
        j = c + 1; // "$100 … $200" — a closer followed by a digit is currency
        continue;
      }
      close = c;
      break;
    }
    if (close > i && masked.slice(i + 1, close).trim()) {
      spans.push({ display: false, tex: masked.slice(i + 1, close) });
      out += mathPlaceholder(spans.length - 1);
      i = close + 1;
      continue;
    }
    out += "$"; // unpaired opener — stay verbatim
    i++;
  }

  return {
    // `out` is the scan buffer carrying the %%MATHn%% placeholders — NOT
    // `masked`, which is the untouched input (the placeholders would be
    // silently discarded and extraction would be a no-op).
    text: out.replace(/%%CODE(\d+)%%/g, (_m, n: string) => codeMasks[Number(n)]),
    spans,
  };
}

/**
 * Restores the extracted spans as KaTeX HTML. Runs on the RENDERED html, so
 * it must run after md.render; a paragraph that consists solely of a display
 * placeholder is unwrapped so block math keeps the same DOM shape the katex
 * plugin used to produce.
 */
function substituteMath(html: string, spans: MathSpan[]): string {
  let out = html.replace(/<p>\s*(%%MATH\d+%%)\s*<\/p>/g, "$1");
  for (let n = 0; n < spans.length; n++) {
    const rendered = katex.renderToString(spans[n].tex.trim(), {
      throwOnError: false,
      displayMode: spans[n].display,
    });
    out = out.split(mathPlaceholder(n)).join(rendered);
  }
  return out;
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
  const normalized = normalizeMathDelimiters(src);
  // Extract math BEFORE markdown runs (see extractMath) so pipes in `\{|h_k|^2\}`
  // can no longer split table cells, then repair any bare LaTeX the model
  // emitted without $...$ delimiters before markdown runs — otherwise it
  // shows as raw text (and markdown's text escaping mangles the backslashes).
  // Already-delimited math/code is left untouched by autoWrapMath.
  const { text, spans } = extractMath(normalized);
  return substituteMath(md.render(autoWrapMath(text)), spans);
}

// Plain-text surfaces that must still show math (followup-question chips get
// the model's `\(theta\)`-style lines verbatim). Normalizes the delimiters,
// extracts $...$ / $$...$$ spans, and HTML-escapes everything else.
export function renderMathText(text: string): string {
  const { text: masked, spans } = extractMath(normalizeMathDelimiters(text));
  return substituteMath(escapeHtml(masked), spans);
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
