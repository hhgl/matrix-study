import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const root = process.cwd();
const viewer = () => readFileSync(join(root, "src/components/PdfViewer.vue"), "utf8");

describe("margin annotation", () => {
  it("keeps a persistent mark over the picked words", () => {
    const src = viewer();
    expect(src).toContain('data-role="selection-mark"');
    expect(src).toContain("const markBox = computed");
  });

  it("is no longer draggable: the strip and the card are docked on the right edge", () => {
    const src = viewer();
    expect(src).not.toContain("onCardPointerDown");
    expect(src).not.toContain("cardPos");
    expect(src).toMatch(/const STRIP_WIDTH = 36;/);
  });

  it("widens the selection to the surrounding sentence", () => {
    const src = viewer();
    expect(src).toMatch(/import \{[^}]*expandToSentence[^}]*\} from "\.\.\/lib\/sentence"/);
    expect(src).toMatch(/expandToSentence\(pageText\.value, picked\)/);
  });

  it("clamps the strip and the card into the visible scroll area", () => {
    const src = viewer();
    expect(src).toContain("wrapScrollTop");
    expect(src).toMatch(/function anchorTop\(height: number\)/);
    expect(src).toMatch(/visibleBottom - height - DOCK_MARGIN/);
  });

  it("ties the note to the page the words came from", () => {
    const src = viewer();
    expect(src).toContain("const textSelPage = ref");
    expect(src).toContain("selectionOnThisPage");
    expect(src).toMatch(/watch\(\s*\(\) => props\.page/);
  });

  it("docks the strip and the card against the right edge so they cannot be clipped", () => {
    const src = viewer();
    expect(src).toMatch(/\.note-strip\s*\{[^}]*right:\s*12px/);
    expect(src).toMatch(/right: `\$\{DOCK_MARGIN\}px`/);
    expect(src).toMatch(/\.annotation-layer\s*\{[^}]*position:\s*absolute/);
  });
});
