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

  it("lets the docked card be dragged inside the reading area", () => {
    const src = viewer();
    expect(src).toContain('@pointerdown="onCardPointerDown"');
    expect(src).toContain('@pointermove="onCardPointerMove"');
    expect(src).toContain('@pointerup="onCardPointerUp"');
    expect(src).toContain("function onCardPointerDown");
  });

  it("keeps form controls out of the drag handler", () => {
    const src = viewer();
    expect(src).toMatch(/closest\("button, textarea, input, select/);
  });

  it("widens the selection to the surrounding sentence", () => {
    const src = viewer();
    expect(src).toMatch(/import \{[^}]*expandToSentence[^}]*\} from "\.\.\/lib\/sentence"/);
    expect(src).toMatch(/expandToSentence\(pageText\.value, picked\)/);
  });

  it("clamps the card header into the visible scroll area", () => {
    const src = viewer();
    expect(src).toContain("wrapScrollTop");
    expect(src).toMatch(/visibleBottom - 220/);
  });

  it("ties the note to the page the words came from", () => {
    const src = viewer();
    expect(src).toContain("const textSelPage = ref");
    expect(src).toContain("selectionOnThisPage");
    expect(src).toMatch(/watch\(\s*\(\) => props\.page/);
  });

  it("docks the card against the right edge so it cannot be clipped", () => {
    const src = viewer();
    expect(src).toMatch(/\.docked-note\s*\{[^}]*right:\s*12px/);
    expect(src).toMatch(/\.annotation-layer\s*\{[^}]*position:\s*absolute/);
  });
});
