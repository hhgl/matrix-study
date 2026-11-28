// Source-level guards for the formula mode wiring in the PDF viewer and App.
// These keep the crop → explain path from regressing (the mode buttons must
// exist, be mutually exclusive, and route the crop to the explainer).
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const app = readFileSync(join(process.cwd(), "src/App.vue"), "utf8");
const viewer = readFileSync(join(process.cwd(), "src/components/PdfViewer.vue"), "utf8");

describe("formula mode wiring", () => {
  it("offers a toolbar button only for papers", () => {
    const button = app.match(/<button[^>]*data-action="toggle-formula-mode"[\s\S]*?<\/button>/)?.[0] ?? "";
    expect(button).not.toBe("");
    expect(button).toContain('v-if="isPaper"');
    expect(button).toMatch(/解释公式/);
  });

  it("keeps formula mode and figure mode mutually exclusive", () => {
    const toggle = app.match(/function toggleFormulaMode\(\) \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(toggle).toContain("selectionMode.value = true");
    expect(toggle).toContain("figureMode.value = false");
    const figure = app.match(/function toggleFigureMode\(\) \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(figure).toContain("formulaMode.value = false");
  });

  it("every way out of a crop mode clears all three flags (no stuck active button)", () => {
    // One shared exit that resets formula / figure / plain box-select together.
    const exit = app.match(/function exitCropModes\(\) \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(exit).toContain("formulaMode.value = false");
    expect(exit).toContain("figureMode.value = false");
    expect(exit).toContain("selectionMode.value = false");
    // Toggling an active mode off, the plain box-select button, the confirm
    // bar's "取消", and Escape all route through it.
    for (const name of ["toggleFormulaMode", "toggleFigureMode", "toggleSelectionMode", "onPdfSelectCancel"]) {
      const fn = app.match(new RegExp(`function ${name}\\(\\)? ?\\{[\\s\\S]*?\\n\\}`))?.[0] ?? "";
      expect(fn, name).toContain("exitCropModes()");
    }
    const escape = app.match(/function onEscape\(event: KeyboardEvent\) \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(escape).toContain("exitCropModes()");
  });

  it("routes a crop to the explainer before the figure branch and passes the level", () => {
    const select = app.match(/async function onPdfSelect\([\s\S]*?\n\}\n/)?.[0] ?? "";
    const formulaAt = select.indexOf("formulaMode.value");
    const figureAt = select.indexOf("figureMode.value");
    expect(formulaAt).toBeGreaterThan(-1);
    expect(figureAt).toBeGreaterThan(formulaAt);
    expect(app).toContain('data-tab="formulas"');
    expect(app).toMatch(/<FormulaPanel[\s\S]*?@level="onFormulaLevel"/);
  });

  it("asks about a step by filling the chat draft with the LaTeX and the reason", () => {
    const ask = app.match(/function onFormulaAsk\([\s\S]*?\n\}\n/)?.[0] ?? "";
    expect(ask).toContain("chat.setDraft");
    expect(ask).toContain("why");
  });

  it("loads the KaTeX stylesheet so formulas are typeset instead of shown as literal $…$", () => {
    const main = readFileSync(join(process.cwd(), "src/main.ts"), "utf8");
    expect(main).toContain('import "katex/dist/katex.min.css"');
  });

  it("the viewer exposes textNear so the explainer gets the surrounding sentences", () => {
    expect(viewer).toMatch(/defineExpose\(\{[\s\S]*?textNear/);
    expect(viewer).toContain("positionedText");
  });
});
