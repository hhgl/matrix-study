import { describe, expect, it } from "vitest";
import { groupLines, groupParagraphs, layoutPage, wrapByCharacters, type ReflowItem } from "./pdfReflow";

/** Build a text item the way pdf.js does: `y` is the top of its box. */
function item(str: string, x: number, y: number, w = str.length * 6, h = 10): ReflowItem {
  return { str, x, y, w, h };
}

function wrap(text: string, width: number, fontPx: number): string[] {
  return wrapByCharacters(text, width, fontPx);
}

describe("groupLines", () => {
  it("puts items that share a baseline on one line, left to right", () => {
    const lines = groupLines([item("world", 60, 100.5), item("Hello", 10, 100), item("!", 100, 101)]);
    expect(lines).toHaveLength(1);
    expect(lines[0].text).toBe("Hello world !");
    expect(lines[0].left).toBe(10);
    expect(lines[0].right).toBe(106);
  });

  it("keeps lines that are far apart apart, top to bottom", () => {
    const lines = groupLines([item("second", 10, 140), item("first", 10, 100)]);
    expect(lines.map((l) => l.text)).toEqual(["first", "second"]);
    expect(lines[0].bottom).toBe(110);
  });

  it("drops whitespace items and zero-width glyphs", () => {
    expect(groupLines([item("   ", 0, 0), item("", 0, 0), item("a", 0, 0, 0)])).toHaveLength(0);
  });
});

describe("groupParagraphs", () => {
  it("joins lines with a small gap and splits on a big one", () => {
    const lines = groupLines([
      item("Line one of the abstract.", 10, 100),
      item("Line two of the abstract.", 10, 114),
      item("A new paragraph starts here.", 10, 150),
      item("And it continues.", 10, 164),
    ]);
    const paragraphs = groupParagraphs(lines);
    expect(paragraphs).toHaveLength(2);
    expect(paragraphs[0].lines).toHaveLength(2);
    expect(paragraphs[1].top).toBe(150);
    expect(lines[2].paragraph).toBe(1);
  });

  it("treats an indented line as the start of a paragraph", () => {
    const lines = groupLines([item("end of previous", 10, 100), item("Indented first line of a paragraph", 24, 114)]);
    const paragraphs = groupParagraphs(lines);
    expect(paragraphs).toHaveLength(2);
  });

  it("does not join a right-aligned page number to the last body line", () => {
    const lines = groupLines([item("last body line of the page.", 10, 700), item("7", 500, 712, 6)]);
    const paragraphs = groupParagraphs(lines);
    expect(paragraphs).toHaveLength(2);
    expect(paragraphs[1].text).toBe("7");
  });
});

describe("layoutPage", () => {
  it("inserts a band after the paragraph's last line and pushes everything below down", () => {
    const lines = groupLines([
      item("The quick brown fox jumps over the lazy dog again.", 10, 100),
      item("Second paragraph that is long enough to translate too.", 10, 140),
    ]);
    const paragraphs = groupParagraphs(lines);
    const translations = new Map([[0, "敏捷的棕色狐狸再次跳过懒狗。"], [1, "第二段也足够长，可以翻译。"]]);
    const layout = layoutPage(lines, paragraphs, { fontPx: 10, wrap, translations });
    // one Chinese line of 14.5px plus 5px padding above and below
    const band = 14.5 + 10;
    // first paragraph stays put, its band sits right under its last line
    expect(layout.placements[0].top).toBe(100);
    expect(layout.bands[0]).toMatchObject({ paragraph: 0, top: 110 + 5, height: band, left: 10, width: 300 });
    expect(layout.bands[0].lines).toEqual(["敏捷的棕色狐狸再次跳过懒狗。"]);
    // the second paragraph moves down by exactly the first band and gets its own
    expect(layout.placements[1].top).toBe(140 + band);
    expect(layout.bands[1].top).toBe(140 + band + 10 + 5);
    expect(layout.height).toBe(140 + band + 10 + band);
    expect(layout.grown).toBe(2 * band);
  });

  it("leaves short paragraphs (captions, numbers) alone", () => {
    const lines = groupLines([item("7", 480, 100, 6), item("Figure 1: the model.", 10, 112)]);
    const paragraphs = groupParagraphs(lines);
    const translations = new Map([[0, "图 7"], [1, "图 1：模型。"]]);
    const layout = layoutPage(lines, paragraphs, { fontPx: 10, wrap, translations });
    expect(layout.bands).toHaveLength(0);
    expect(layout.grown).toBe(0);
    // the page number keeps its place and its column
    expect(layout.placements[0].top).toBe(100);
  });

  it("passes a paragraph without a translation through untouched", () => {
    const lines = groupLines([item("First paragraph of the introduction.", 10, 100), item("Second paragraph of the introduction.", 10, 140)]);
    const paragraphs = groupParagraphs(lines);
    const layout = layoutPage(lines, paragraphs, { fontPx: 10, wrap, translations: new Map([[1, "引言的第二段。"]]) });
    expect(layout.bands).toHaveLength(1);
    expect(layout.bands[0].paragraph).toBe(1);
    expect(layout.placements[0].top).toBe(100);
    expect(layout.placements[1].top).toBe(140);
    expect(layout.height).toBe(150 + 5 + 14.5 + 5);
  });

  it("measures the band with the caller's wrap function", () => {
    const lines = groupLines([item("A paragraph wide enough to need two lines of Chinese.", 10, 100, 300)]);
    const paragraphs = groupParagraphs(lines);
    const layout = layoutPage(lines, paragraphs, {
      fontPx: 10,
      // half the width: 300px / 10px / 2 = 15 chars per line, the text has 17
      wrap: (text, width, px) => wrapByCharacters(text, width / 2, px),
      translations: new Map([[0, "一段足够宽的中文需要两行来显示哦。"]]),
    });
    expect(layout.bands[0].lines).toHaveLength(2);
    expect(layout.bands[0].height).toBe(layout.bands[0].lines.length * 14.5 + 10);
  });
});

describe("wrapByCharacters", () => {
  it("breaks after punctuation when it can", () => {
    // 10 chars per line: prefer the last full stop before the limit
    expect(wrapByCharacters("第一句。第二句很长很长。", 60, 6)).toEqual(["第一句。第二句很长很", "长。"]);
    expect(wrapByCharacters("第一句。第二句。第三句。", 54, 6)).toEqual(["第一句。第二句。", "第三句。"]);
  });
  it("returns a single short line as is", () => {
    expect(wrapByCharacters("短句。", 300, 12)).toEqual(["短句。"]);
  });
});
