import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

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
});
