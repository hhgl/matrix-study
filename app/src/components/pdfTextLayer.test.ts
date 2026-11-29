import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = process.cwd();

describe("pdf.js text layer integration", () => {
  it("imports the official viewer css so spans get their scaling variables", () => {
    const main = readFileSync(join(root, "src/main.ts"), "utf8");
    expect(main).toContain("pdfjs-dist/web/pdf_viewer.css");
  });

  it("ships the span rules the text layer depends on", () => {
    const css = readFileSync(
      join(root, "node_modules/pdfjs-dist/web/pdf_viewer.css"),
      "utf8",
    );
    expect(css).toContain("--min-font-size");
    expect(css).toContain("font-size:calc(var(--text-scale-factor) * var(--font-height))");
    expect(css).toMatch(/\.textLayer\s*\{/);
  });

  it("uses the official textLayer class name in the viewer", () => {
    const viewer = readFileSync(join(root, "src/components/PdfViewer.vue"), "utf8");
    expect(viewer).toContain('class="textLayer"');
    expect(viewer).not.toContain('class="text-layer"');
  });

  it("never centres the page with flex, so an overflowing page can scroll to its top", () => {
    // A flex item centred inside a shorter container overflows on both sides and
    // the start side becomes unreachable (the "can't scroll to the top" bug).
    const css = readFileSync(resolve(root, "src/components/PdfViewer.vue"), "utf8");
    const wrap = css.match(/\.canvas-wrap\s*\{([^}]*)\}/)?.[1] ?? "";
    const page = css.match(/\.page\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(wrap).not.toMatch(/justify-content\s*:\s*center/);
    expect(wrap).not.toMatch(/align-items\s*:\s*center/);
    expect(page).not.toMatch(/align-self\s*:\s*center/);
    expect(wrap).toMatch(/overflow\s*:\s*auto/);
    expect(page).toMatch(/margin\s*:\s*0 auto/);
  });
});
