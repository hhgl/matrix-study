import { describe, expect, it } from "vitest";
import { figureRegions, findGutter, groupLines, groupParagraphs, headingLevel, type ReflowItem } from "./pdfReflow";

/** Build a text item the way pdf.js does: `y` is the top of its box. */
function item(str: string, x: number, y: number, w = str.length * 6, h = 10): ReflowItem {
  return { str, x, y, w, h };
}

describe("groupLines", () => {
  it("puts items that share a baseline on one line, left to right", () => {
    const lines = groupLines([item("world", 40, 100.5), item("Hello", 10, 100), item("!", 70, 101)]);
    expect(lines).toHaveLength(1);
    expect(lines[0].text).toBe("Hello world !");
    expect(lines[0].left).toBe(10);
    expect(lines[0].right).toBe(76);
  });

  it("splits two items on the same baseline when a gutter lies between them", () => {
    const lines = groupLines([item("left column", 10, 100, 200), item("right column", 300, 100, 200)]);
    expect(lines.map((l) => l.text)).toEqual(["left column", "right column"]);
    expect(lines.map((l) => l.left)).toEqual([10, 300]);
  });

  it("joins items separated by a word gap", () => {
    expect(groupLines([item("left", 10, 100, 200), item("right", 220, 100, 200)])[0].text).toBe("left right");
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

  it("splits when the vertical gap is a paper-style paragraph break (1.7x the pitch)", () => {
    const lines = groupLines([
      item("changes made to FlashAttention and xFormers bring a solid speed", 10, 100, 500),
      item("Rolling Buffer Cache. A fixed attention span means we can use a", 10, 117, 500),
    ]);
    const paragraphs = groupParagraphs(lines);
    expect(paragraphs.map((p) => p.text.split(" ")[0])).toEqual(["changes", "Rolling"]);
  });

  it("splits when a line returns to the main column from a float beside it", () => {
    const lines = groupLines([
      item("Mistral 7B is based on a transformer architecture with notable", 10, 100, 500),
      item("dim", 420, 111, 30),
      item("4096", 470, 111, 30),
      item("parameters of the architecture compared to Llama, it introduces", 10, 122, 500),
    ]);
    const paragraphs = groupParagraphs(lines);
    // the table row stays its own paragraph; the body text continues as one
    expect(paragraphs.map((p) => p.text.slice(0, 8))).toEqual(["Mistral ", "dim 4096", "paramete"]);
  });

  it("keeps a centred title and a centred author block apart", () => {
    const lines = groupLines([
      item("Mistral 7B", 300, 100, 120),
      item("Albert Q. Jiang, ..., William El Sayed", 150, 112, 420),
      item("We introduce Mistral 7B, a 7-billion-parameter language model.", 60, 150, 540),
    ]);
    const paragraphs = groupParagraphs(lines);
    expect(paragraphs.map((p) => p.text.split(" ")[0])).toEqual(["Mistral", "Albert", "We"]);
  });

  it("does not join a right-aligned page number to the last body line", () => {
    const lines = groupLines([item("last body line of the page.", 10, 700), item("7", 500, 712, 6)]);
    const paragraphs = groupParagraphs(lines);
    expect(paragraphs).toHaveLength(2);
    expect(paragraphs[1].text).toBe("7");
  });
});

describe("two-column pages", () => {
  // Left column x 10..280, right column x 370..640, gutter 280..370.
  const two = (l: string, r: string, y: number) => [item(l, 10, y, 270), item(r, 370, y, 270)];
  function body() {
    return groupLines([
      item("A title that spans the whole width of the page", 100, 40, 380),
      ...two("Left column paragraph one, line one.", "Right column paragraph one, line one.", 100),
      ...two("Left column paragraph one, line two.", "Right column paragraph one, line two.", 114),
      ...two("Left column paragraph one, line three.", "Right column paragraph one, line three.", 128),
      ...two("Left paragraph two, line one of it.", "Right paragraph two, line one of it.", 170),
      ...two("Left paragraph two, line two of it.", "Right paragraph two, line two of it.", 184),
      ...two("Left paragraph two, line three.", "Right paragraph two, line three.", 198),
    ]);
  }

  it("finds the gutter when no line crosses the middle", () => {
    expect(findGutter(body())?.x).toBeGreaterThan(280);
    expect(findGutter(body())?.x).toBeLessThan(370);
    expect(findGutter(groupLines([item("single column text", 10, 100), item("more text", 10, 114)]))).toBeNull();
  });

  it("keeps the two columns independent: right-column lines do not continue left paragraphs", () => {
    const paragraphs = groupParagraphs(body());
    // title, left para one, right para one, left para two, right para two
    expect(paragraphs).toHaveLength(5);
    expect(paragraphs[1].text).toContain("Left column paragraph one");
    expect(paragraphs[2].text).not.toContain("Left column");
    expect(paragraphs[3].text).toContain("Left paragraph two");
    expect(paragraphs[4].text).toContain("Right paragraph two");
  });

  it("treats a wide block between the columns as its own paragraph", () => {
    const lines = groupLines([
      ...two("Left column paragraph one, line one.", "Right column paragraph one, line one.", 100),
      ...two("Left column paragraph one, line two.", "Right column paragraph one, line two.", 114),
      item("A wide table that crosses the gutter with a lot of cells", 10, 160, 630),
      ...two("Left column paragraph two, line one.", "Right column paragraph two, line one.", 200),
      ...two("Left column paragraph two, line two.", "Right column paragraph two, line two.", 214),
    ]);
    const paragraphs = groupParagraphs(lines);
    // left1, right1, table, left2, right2
    expect(paragraphs).toHaveLength(5);
    expect(paragraphs[2].text).toContain("wide table");
    expect(paragraphs[2].lines).toHaveLength(1);
  });
});

describe("figureRegions", () => {
  /** A two-column page: gutter at 300, text block 10..640, like the trace of
   * the Mistral paper's page 2. y grows downward (top of page = 0). */
  function page2() {
    const lines = groupLines([
      // heading
      item("2 Architectural details", 10, 215, 123),
      // the figure (vector drawing — no text items here)
      // full-width caption under it
      item("Figure 1: Sliding Window Attention. The number of operations in", 10, 395, 396),
      // right column holds a float table next to body text
      item("Parameter Value", 406, 477, 87),
      item("dim 4096", 406, 492, 87),
      item("Mistral 7B is based on a transformer architecture. The main", 10, 471, 277),
      item("Table 1: Model architecture.", 395, 592, 109),
      item("Rolling Buffer Cache. A fixed attention span means that we can limit", 10, 624, 396),
    ]);
    return groupParagraphs(lines, 1.4, 300);
  }

  it("carves the band above a full-width figure caption, bounded by the text above", () => {
    const paras = page2();
    const cap = paras.findIndex((p) => p.text.startsWith("Figure 1"));
    const regions = figureRegions(paras, { gutterX: 300, pageBottom: 760 });
    const region = regions.find((r) => r.caption === cap);
    expect(region).toBeDefined();
    expect(region!.kind).toBe("figure");
    // top = bottom of the heading above, bottom = caption top
    expect(region!.top).toBeCloseTo(225, 0);
    expect(region!.bottom).toBeCloseTo(393, 0);
    // full-width caption spans the whole text block (out to the float table)
    expect(region!.left).toBeLessThanOrEqual(10);
    expect(region!.right).toBeGreaterThanOrEqual(490);
  });

  it("bounds a column figure band by same-column text only", () => {
    const paras = page2();
    // put a figure caption in the right column under the float table
    const withCaption = [
      ...paras,
      {
        lines: groupLines([item("Figure 2: Benchmark plots.", 395, 700, 180)]),
        top: 700,
        bottom: 710,
        left: 395,
        right: 575,
        text: "Figure 2: Benchmark plots.",
      } as unknown as ReturnType<typeof groupParagraphs>[number],
    ];
    const regions = figureRegions(withCaption, { gutterX: 300, pageBottom: 760 });
    const region = regions.find((r) => r.kind === "figure" && r.left > 300);
    expect(region).toBeDefined();
    // the left-column paragraph beside it must not bound the band, and the
    // narrow table rows above it (single-line, not headings) don't either —
    // a text-bearing figure's labels must not collapse the carve band
    expect(region!.top).toBe(8);
    expect(region!.left).toBeGreaterThanOrEqual(300);
  });

  it("keeps body text above a figure out of the carve band but lets labels stay inside", () => {
    const lines = groupLines([
      item("Body text above the figure spans", 10, 60, 250),
      item("a second line of the same block.", 10, 72, 250),
      item("700M - OLMo3  700M - U-MoLT", 60, 290, 180),
      item("15.76  38.2  COPA", 60, 302, 110),
      item("Figure 3: Panel plots.", 10, 330, 160),
    ]);
    const paras = groupParagraphs(lines, 1.4, 300);
    const regions = figureRegions(paras, { gutterX: 300, pageBottom: 760 });
    const region = regions.find((r) => r.kind === "figure");
    expect(region).toBeDefined();
    // the multi-line body block bounds the band; the narrow label rows don't
    expect(region!.top).toBeCloseTo(82, 0);
    expect(region!.bottom).toBeCloseTo(328, 0);
  });

  it("offers the band below a table caption", () => {
    const paras = page2();
    const cap = paras.findIndex((p) => p.text.startsWith("Table 1"));
    const regions = figureRegions(paras, { gutterX: 300, pageBottom: 760 });
    const region = regions.find((r) => r.caption === cap);
    expect(region).toBeDefined();
    expect(region!.kind).toBe("table");
    expect(region!.top).toBeCloseTo(604, 0);
    expect(region!.bottom).toBeCloseTo(622, 0);
  });

  it("ignores ordinary paragraphs", () => {
    const paras = page2().filter((p) => !/^(Figure|Table|Fig\.)/.test(p.text.trim()));
    expect(figureRegions(paras, { gutterX: 300, pageBottom: 760 })).toHaveLength(0);
  });
});

describe("headingLevel", () => {
  it("ranks numbered top-level sections as h1 and subsections as h2", () => {
    expect(headingLevel("1 Introduction")).toBe(1);
    expect(headingLevel("2 Related Work")).toBe(1);
    expect(headingLevel("2.1 Grouped-Query Attention.")).toBe(2);
    expect(headingLevel("4.2.1 Rolling buffer cache")).toBe(2);
  });

  it("ranks unnumbered section words as h1", () => {
    expect(headingLevel("Abstract")).toBe(1);
    expect(headingLevel("References")).toBe(1);
    expect(headingLevel("Appendix A. Table details")).toBe(1);
  });

  it("keeps ordinary prose out of the heading styles", () => {
    expect(headingLevel("We introduce Mistral 7B, a 7-billion-parameter language model.")).toBe(0);
    expect(headingLevel("4096 dim vectors feed the attention block.")).toBe(0);
    expect(headingLevel("2020 was a productive year for scaling laws.")).toBe(0);
    expect(headingLevel("")).toBe(0);
  });
});
