import { describe, it, expect } from "vitest";
import {
  renderMarkdown,
  renderMathText,
  extractMath,
  hideImageMarkers,
  stripCitationMarkers,
} from "./renderMarkdown";

// Markdown rendering shared by the chat panel. The chat panel renders only
// (a) the user's question — always shown verbatim — and (b) the assistant's
// streaming reply from the LLM, which we treat as Markdown with KaTeX math.

describe("renderMarkdown", () => {
  it("renders bold next to CJK punctuation (CommonMark flanking fix)", () => {
    const html = renderMarkdown("进入**【阶段三：证据审视】**——核对。");
    expect(html).toContain("<strong>【阶段三：证据审视】</strong>");
    expect(html).not.toContain("**");
  });

  it("converts \\(...\\) and \\[...\\] delimiters to dollar math", () => {
    const html = renderMarkdown("梯度是 \\(\\nabla_\\theta J\\)，块公式 \\[E=mc^2\\] 结束。");
    expect(html).toContain('class="katex"');
    expect(html).not.toContain("\\(");
    expect(html).not.toContain("\\[");
  });

  it("leaves \\(...\\) inside code spans untouched", () => {
    const html = renderMarkdown("写法 `\\(x+1\\)` 保持原样。");
    expect(html).toContain("<code>\\(x+1\\)</code>");
    expect(html).not.toContain('class="katex"');
  });

  it("keeps an unpaired \\ opener verbatim mid-stream", () => {
    const html = renderMarkdown("梯度 \\(\\nabla_\\theta 还没写完");
    expect(html).toContain("还没写完");
  });

  it("returns an empty string for empty input", () => {
    expect(renderMarkdown("")).toBe("");
  });

  it("renders bold/italic/links as HTML", () => {
    const html = renderMarkdown("**bold** and *italic* and [x](https://e.x)");
    expect(html).toMatch(/<strong>bold<\/strong>/);
    expect(html).toMatch(/<em>italic<\/em>/);
    expect(html).toMatch(/<a href="https:\/\/e\.x">x<\/a>/);
  });

  it("renders fenced code blocks with a language tag", () => {
    const html = renderMarkdown("```python\nA = 1\n```");
    expect(html).toMatch(/<pre><code class="language-python">/);
  });

  it("renders $...$ inline math via KaTeX", () => {
    const html = renderMarkdown("Let $x^2 + y^2 = r^2$ hold.");
    expect(html).toContain("katex");
    expect(html).toContain("x");
    expect(html).toContain("y");
    // KaTeX output contains span.katex-mathml (the math source for AT) and
    // span.katex-html (the visually rendered formula). Either is fine.
    expect(/katex-(mathml|html)/.test(html)).toBe(true);
  });

  it("renders $$...$$ block math via KaTeX", () => {
    const html = renderMarkdown(
      "$$\nA = \\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\end{pmatrix}\n$$",
    );
    expect(html).toContain("katex-display");
    expect(html).toMatch(/pmatrix/);
  });

  it("escapes raw HTML in the source so the user cannot inject scripts", () => {
    const html = renderMarkdown('<script>alert(1)</script> visible');
    expect(html).not.toContain("<script>");
    // markdown-it keeps the visible text after escaping the script tag.
    expect(html).toContain("visible");
  });

  it("renders bullet lists", () => {
    const html = renderMarkdown("- one\n- two");
    expect(html).toMatch(/<ul>/);
    expect(html).toContain("<li>one</li>");
    expect(html).toContain("<li>two</li>");
  });

  it("auto-wraps bare LaTeX commands so they still typeset", () => {
    // The model occasionally forgets $ delimiters. This is the exact kind of
    // derivation line the user reported rendering as raw text.
    const src =
      "\\boldsymbol{\\alpha}+(-1)\\boldsymbol{\\alpha} = [1+(-1)]\\boldsymbol{\\alpha} = 0\\boldsymbol{\\alpha} = \\mathbf{0}";
    const html = renderMarkdown(src);
    // It must be typeset by KaTeX (bold-italic α comes from \boldsymbol).
    expect(html).toContain("katex-display");
    expect(html).toContain("bold-italic");
    // KaTeX must not have emitted a parse-error fallback (which renders the
    // command as colored literal text). The source itself legitimately lives
    // in a hidden <annotation> for copy/AT, so don't match on that.
    expect(html).not.toContain("katex-error");
    // The only place \boldsymbol may appear is inside the hidden annotation;
    // there must be no raw paragraph text starting with the command.
    expect(html).not.toMatch(/<p>\\boldsymbol/);
  });

  it("keeps $-math with pipes intact inside table cells (|h_k| norm bars)", () => {
    // THE reported bug: the table tokenizer splits cells on `|` before the
    // math plugin runs, so `\mathcal{E}\{|h_k|^2\}` shredded the whole ROW
    // into unpaired `$` fragments. Math must be extracted before markdown.
    // Fixture reproduces the user's actual 课程问答 table (bare pipes in math).
    const src = [
      "| 机制 | 尺度 | 线性域模型 | dB 域表现 |",
      "| --- | --- | --- | --- |",
      "| path-loss | 大尺度、确定性 | $\\Lambda_0 = K(R/R_0)^\\eta$ | $L_0 = 10\\lg(\\bar{\\Lambda}_0)$ |",
      "| shadowing | 大尺度、随机 | $S$，$S$ 对数正态 | $S_{dB} = 10\\lg S \\sim N(\\xi_{dB}, \\sigma_{dB}^2)$ |",
      "| fading | 小尺度 | $h_k$，$\\mathcal{E}\\{|h_k|^2\\}$ | $|h_k| \\le 1$ |",
    ].join("\n");
    const html = renderMarkdown(src);
    // Three body rows × four cells — no pipe-split spill-over anywhere.
    expect((html.match(/<td>/g) ?? []).length).toBe(12);
    expect((html.match(/class="katex"/g) ?? []).length).toBe(8);
    // No raw unpaired dollar fragment may survive.
    expect(html).not.toMatch(/\$\\(mathcal|Lambda|lg)/);
    expect(html).not.toContain("%%MATH"); // placeholders are internal
  });

  it("keeps math operators safe from markdown emphasis inside cells", () => {
    const src = "| a | b |\n| --- | --- | | --- |\n| $x$ | $a*b*c + i_1$ |".replace("| --- | --- | | --- |", "| --- | --- |");
    const html = renderMarkdown(src);
    expect((html.match(/<td>/g) ?? []).length).toBe(2);
    expect(html).not.toContain("<em>"); // `*` inside math is not emphasis
    expect(html).toContain("katex");
  });

  it("renders a $$ block on its own line without a wrapping paragraph", () => {
    const html = renderMarkdown("前文\n\n$$\ny = h^{\\mathsf{T}}x + n\n$$\n\n后文");
    expect(html).toContain("katex-display");
    expect(html).not.toMatch(/<p>\s*<span class="katex-display/);
    expect(html).toContain("前文");
    expect(html).toContain("后文");
  });

  it("never pairs currency dollars across prose", () => {
    const html = renderMarkdown("一部卖 $100，另一部卖 $200。");
    expect(html).not.toContain("katex");
    expect(html).toContain("$100");
  });

  it("treats \\$ as a literal dollar and never pairs across it", () => {
    const html = renderMarkdown("成本 \\$5，运费 \\$2。");
    expect(html).not.toContain("katex");
    expect(html).toContain("$5");
  });
});

describe("extractMath (pairing rules, unit level)", () => {
  it("extracts inline and display spans with placeholders in the text", () => {
    const { text, spans } = extractMath("前 $a_1+b$ 中\n\n$$\ny=hx\n$$\n后");
    expect(spans).toEqual([
      { display: false, tex: "a_1+b" },
      { display: true, tex: "\ny=hx\n" },
    ]);
    expect(text).toContain("%%MATH0%%");
    expect(text).toContain("%%MATH1%%");
    expect(text).not.toContain("$a_1");
  });

  it("skips a closer followed by a digit (currency stays prose)", () => {
    // Without the digit rule, "$100元，运费 $200元" would pair the two dollars
    // and typeset "100元，运费" as math.
    const { spans, text } = extractMath("价格 $100元，运费 $200元");
    expect(spans).toEqual([]);
    expect(text).toContain("$100元，运费 $200元");
  });

  it("lets \$ live inside math (escaped dollar command)", () => {
    const { spans } = extractMath("$p(\\$x)$");
    expect(spans.map((s) => s.tex)).toEqual(["p(\\$x)"]);
  });

  it("keeps unclosed $$ verbatim for streaming", () => {
    const { text, spans } = extractMath("推导 $$\ny = A");
    expect(spans).toEqual([]);
    expect(text).toContain("$$");
  });
});

describe("renderMathText", () => {
  it("converts \\(theta\\)-style chips into KaTeX and escapes the rest", () => {
    const html = renderMathText("控制器参数 \\(\\theta\\) 与 <b>标记</b>");
    expect(html).toContain("katex");
    expect(html).toContain("&lt;b&gt;标记&lt;/b&gt;");
    expect(html).not.toContain("\\(\\theta\\)");
  });

  it("leaves an unpaired dollar sign as plain text", () => {
    expect(renderMathText("价格 $5 起")).not.toContain("katex");
    expect(renderMathText("价格 $5 起")).toContain("$5");
  });
});

describe("hideImageMarkers (paper chat image protocol)", () => {
  it("replaces a complete marker with a progress note", () => {
    const out = hideImageMarkers("说明 [[GEN_IMAGE: a diagram]] 完毕");
    expect(out).toContain("【生图中…】");
    expect(out).not.toContain("GEN_IMAGE");
    expect(out).toContain("说明");
    expect(out).toContain("完毕");
  });

  it("hides an unclosed streaming prefix too", () => {
    expect(hideImageMarkers("回答中 [[GEN_IMAGE: a diag")).not.toContain("a diag");
    expect(hideImageMarkers("回答中 [[GEN_IMAGE: a diag")).toContain("【生图中…】");
  });

  it("keeps normal text untouched", () => {
    expect(hideImageMarkers("纯文本 $x^2$")).toBe("纯文本 $x^2$");
  });
});

describe("stripCitationMarkers", () => {
  it("strips single and list markers with surrounding whitespace", () => {
    expect(stripCitationMarkers("结论如下 [S1]。")).toBe("结论如下。");
    expect(stripCitationMarkers("结果 [S1][S2] 双标")).toBe("结果 双标");
    expect(stripCitationMarkers("对比 [S1, S2] 与 [S3、S4]")).toBe("对比 与");
    expect(stripCitationMarkers("依据 [S2 §V-C p.6] 和 [S1 §4.2 p.10]。")).toBe("依据 和。");
  });
  it("keeps math delimiters and plain brackets intact", () => {
    expect(stripCitationMarkers("块公式 \\[E=mc^2\\] 结束")).toBe("块公式 \\[E=mc^2\\] 结束");
    expect(stripCitationMarkers("普通 [笔记] 保留")).toBe("普通 [笔记] 保留");
  });
});
