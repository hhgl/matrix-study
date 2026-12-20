import { describe, it, expect } from "vitest";
import { renderMarkdown, renderMathText , hideImageMarkers, stripCitationMarkers } from "./renderMarkdown";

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
