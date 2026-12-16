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

  it("is no longer draggable: the strip and the card sit in a rail on the right", () => {
    const src = viewer();
    expect(src).not.toContain("onCardPointerDown");
    expect(src).not.toContain("cardPos");
    expect(src).toContain('data-role="note-rail"');
  });

  it("widens the selection to the surrounding sentence", () => {
    const src = viewer();
    expect(src).toMatch(/import \{[^}]*expandToSentence[^}]*\} from "\.\.\/lib\/sentence"/);
    expect(src).toMatch(/expandToSentence\(pageText\.value, picked\)/);
  });

  it("clamps the strip and the card into the visible rail height", () => {
    const src = viewer();
    expect(src).toMatch(/function anchorTop\(height: number, centre: boolean, floor = DOCK_MARGIN\)/);
    expect(src).toMatch(/bodySize\.value\.height - height - DOCK_MARGIN/);
  });

  it("ties the note to the page the words came from", () => {
    const src = viewer();
    expect(src).toContain("const textSelPage = ref");
    expect(src).toContain("selectionOnThisPage");
    expect(src).toMatch(/watch\(\s*\(\) => props\.page/);
  });

  it("is a Word-style markup column: folded it overlays nothing that matters, open it takes real width beside the page", () => {
    const src = viewer();
    // folded: an overlay, so picking a sentence never re-fits the page
    expect(src).toMatch(/\.note-rail\s*\{[^}]*position:\s*absolute/);
    // open: in the flex row, so the scroller gives up the width instead of being covered
    expect(src).toMatch(/\.note-rail\.open\s*\{[^}]*position:\s*relative[^}]*width:\s*clamp\(220px, 30%, 300px\)/);
    // the rail is a direct child of the flex row, after the translation pane
    const body = src.slice(src.indexOf('class="pdf-body"'), src.lastIndexOf("</template>"));
    expect(body.indexOf('data-role="note-rail"')).toBeGreaterThan(body.indexOf('data-test="mix-pane"'));
    expect(src).toMatch(/\.annotation-layer\s*\{[^}]*position:\s*absolute[^}]*inset:\s*0/);
    // an anchor measured at an earlier scale is carried to the pixels of now
    expect(src).toMatch(/scaleBox\(textSel\.value\.box, textSel\.value\.scale, pageScale\.value\)/);
  });
});
