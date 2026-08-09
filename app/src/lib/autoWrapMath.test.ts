import { describe, it, expect } from "vitest";
import { autoWrapMath } from "./autoWrapMath";

// The model frequently emits bare LaTeX commands (no $...$ delimiters):
// e.g. `\boldsymbol{\alpha}+(-1)\boldsymbol{\alpha}`. markdown-it-katex
// only typesets math wrapped in $...$ / $$...$$, so this helper wraps
// such bare math as a last-resort before markdown rendering. It must not
// double-wrap math that is already delimited, and must not corrupt prose.

describe("autoWrapMath", () => {
  it("wraps a standalone line of bare LaTeX as a display block", () => {
    const out = autoWrapMath(
      "\\boldsymbol{\\alpha}+(-1)\\boldsymbol{\\alpha} = 1\\boldsymbol{\\alpha}+(-1)\\boldsymbol{\\alpha} = \\mathbf{0}",
    );
    expect(out).toContain("$$");
    expect(out).toContain("\\boldsymbol{\\alpha}");
    // exactly one block pair
    expect(out.match(/\$\$/g)?.length).toBe(2);
  });

  it("wraps inline bare LaTeX inside prose with single $", () => {
    const out = autoWrapMath(
      "由公理知 \\boldsymbol{x}=1\\boldsymbol{x}，然后继续推导。",
    );
    expect(out).toBe(
      "由公理知 $\\boldsymbol{x}=1\\boldsymbol{x}$，然后继续推导。",
    );
  });

  it("does not double-wrap already-delimited inline math", () => {
    const src = "结果是 $\\boldsymbol{\\alpha}=0$ 成立。";
    expect(autoWrapMath(src)).toBe(src);
  });

  it("does not double-wrap already-delimited display math", () => {
    const src = "$$\n\\mathbf{0} = 0\\boldsymbol{\\alpha}\n$$";
    expect(autoWrapMath(src)).toBe(src);
  });

  it("leaves plain prose without LaTeX commands untouched", () => {
    const src = "这是一句没有任何公式的中文，不要被改动。";
    expect(autoWrapMath(src)).toBe(src);
  });

  // Regression: mid-stream the model may have emitted a truncated command
  // name with no closing delimiter yet (e.g. "\b" while "\boldsymbol{...}" is
  // still being typed). consumeCommand scanned past the end without a boundary
  // check; /[a-zA-Z]/.test(undefined) is true (undefined → "undefined"), so j
  // incremented forever and froze the UI thread. These must return promptly.
  it("does not infinite-loop on a truncated command at end of string", () => {
    for (const src of [
      "x $\\b",
      "线性变换 $\\bold",
      "结果是 \\",
      "\\a",
      "abc \\boldsymbol",
      "$\\beta$ then \\x",
    ]) {
      const t = Date.now();
      const out = autoWrapMath(src);
      expect(Date.now() - t).toBeLessThan(100);
      expect(typeof out).toBe("string");
    }
  });

  it("absorbs a parenthesized/numeric coefficient preceding the command", () => {
    // Regression: the backward expansion included `(-1)` but it was emitted
    // twice (once raw, once inside the wrap).
    const out = autoWrapMath(
      "得到(-1)\\boldsymbol{\\alpha}=-\\boldsymbol{\\alpha}，成立。",
    );
    expect(out).toBe(
      "得到$(-1)\\boldsymbol{\\alpha}=-\\boldsymbol{\\alpha}$，成立。",
    );
    expect(out).not.toContain("(-1)$(-1)");
  });

  it("splits separate bare-math runs at Chinese punctuation", () => {
    const out = autoWrapMath("于是\\alpha+\\beta=0，可知\\beta=-\\alpha。");
    expect(out).toBe("于是$\\alpha+\\beta=0$，可知$\\beta=-\\alpha$。");
  });

  // Regression: a multiline environment (\begin...\end) set a "spans lines"
  // flag, but the newline branch returned true without advancing the cursor,
  // causing an infinite loop that froze the page as soon as a matrix appeared.
  it("wraps a matrix environment without hanging", () => {
    const src =
      "矩阵为 \\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\end{pmatrix}，这是结果。";
    const out = autoWrapMath(src);
    expect(out).toContain("$$");
    expect(out).toContain("\\begin{pmatrix}");
    expect(out).toContain("\\end{pmatrix}");
  });

  it("handles a long multi-matrix derivation without hanging", () => {
    // Mimics the kind of streamed answer that previously froze the UI: several
    // matrices, each on its own line, mixed with \boldsymbol prose. If the
    // cursor ever stops advancing, this test times out (default 5s).
    const lines = [
      "我们有 \\boldsymbol{A}=\\begin{pmatrix} 1 & 0 \\\\ 0 & 1 \\end{pmatrix}，",
      "于是 \\boldsymbol{B}=\\begin{pmatrix} 2 & 1 \\\\ 1 & 2 \\end{pmatrix}。",
      "由 \\boldsymbol{A}+\\boldsymbol{B}=\\boldsymbol{C} 得",
      "\\boldsymbol{C}=\\begin{pmatrix} 3 & 1 \\\\ 1 & 3 \\end{pmatrix}",
      "所以 \\boxed{\\lambda=3}，证毕。",
    ];
    const src = lines.join("\n");
    const out = autoWrapMath(src);
    expect(out).toContain("\\begin{pmatrix}");
    expect(out).toContain("\\boxed");
    // Each of the 3 standalone matrix lines becomes a display block.
    expect(out.match(/\$\$/g)?.length).toBeGreaterThanOrEqual(6);
  });

  it("renders the user's actual pasted derivation into KaTeX", () => {
    // Real snippet the model returned that previously showed as raw text.
    const src =
      "\\boldsymbol{\\alpha}+(-1)\\boldsymbol{\\alpha} = 1\\boldsymbol{\\alpha}+(-1)\\boldsymbol{\\alpha} = [1+(-1)]\\boldsymbol{\\alpha} = 0\\boldsymbol{\\alpha} = \\mathbf{0}";
    const out = autoWrapMath(src);
    expect(out.trim().startsWith("$$")).toBe(true);
    expect(out.trim().endsWith("$$")).toBe(true);
    // No bare command should remain outside the delimiters.
    const stripped = out.replace(/\$\$[\s\S]*?\$\$/g, "");
    expect(stripped).not.toMatch(/\\(boldsymbol|mathbf|alpha)\b/);
  });

  // Regression: streaming frequently produces an UNCLOSED $$ before the closing
  // pair arrives in a later chunk (e.g. "你笔记里$$ \forall...在"). If we
  // treat the unclosed opener as a normal character, wrapRuns injects a
  // single $ between it and the next command, producing "$$ $\forall...$"
  // which markdown-it-katex refuses to render. The fix closes the unclosed
  // block with an empty $$ pair immediately, then wraps the following
  // commands normally.
  it("drops an unclosed $$ opener so subsequent commands can be wrapped", () => {
    const src =
      "第一个例子（你笔记里$$ \\forall \\alpha \\in W\n在\n\n\\forall \\beta \\in W\n中的例子）。";
    const out = autoWrapMath(src);
    // The classic "$$ $..." malformed sandwich must never appear.
    expect(out).not.toContain("$$ $");
    expect(out).not.toMatch(/\$\$\s*\$/);
    // The unclosed $$ itself is dropped (it was never going to close, and
    // leaving it in the output makes markdown-it-katex extend the display
    // block to the next line-end $$, swallowing Chinese prose).
    expect(out).not.toContain("你笔记里$$");
    // Each bare command still gets a wrap.
    expect(out).toMatch(/\$\$[\s\S]*?\\forall/);
    expect(out.match(/\$\$/g)?.length ?? 0).toBeGreaterThanOrEqual(2);
  });

  it("does not break a chunk that ends mid-stream with an unclosed $$", () => {
    const src = "推理：$$ \\forall \\alpha \\in W, \\forall k, k\\alpha \\in W";
    const out = autoWrapMath(src);
    expect(out).not.toContain("$$ $");
    expect(out).not.toContain("$$\n$");
    // The unclosed $$ is dropped so the bare command is wrapped normally
    // (single-$ inline is fine here).
    expect(out).toMatch(/\$\\[\s\S]*?\\forall/);
    expect(out.startsWith("推理：")).toBe(true);
  });

  it("renders the user's full streaming snippet with bare LaTeX wrapped and no sandwich", () => {
    const src =
      "第一个例子（你笔记里$$ \\forall \\alpha,\\beta \\in W \\implies k\\alpha \\in W\n" +
      "在\n\n" +
      "\\forall \\alpha,\\beta \\in W \\implies k\\alpha \\in W\n" +
      "中的例子），是直接用**线性子空间**判断。";
    const out = autoWrapMath(src);
    expect(out).not.toMatch(/\$\$\s*\$/);
    // No dangling unclosed $$ from the user.
    expect(out).not.toContain("你笔记里$$");
    // Each visible bare command should be inside a delimiter.
    const stripped = out.replace(/\$\$[\s\S]*?\$\$|\$[^$\n]+?\$/g, "");
    expect(stripped).not.toMatch(/\\(forall|alpha|beta|in|mathbb|implies)\b/);
  });
});
