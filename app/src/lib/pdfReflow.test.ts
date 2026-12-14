import { describe, expect, it } from "vitest";
import { bodyFontOf, figureRegions, findGutter, groupLines, groupParagraphs, headingLevel, isJunkLine, ruledTableRows, signatureBlock, trimBandTop, type ReflowItem, type ReflowLine, type ReflowParagraph } from "./pdfReflow";

/** Build a text item the way pdf.js does: `y` is the top of its box. */
function item(str: string, x: number, y: number, w = str.length * 6, h = 10): ReflowItem {
  return { str, x, y, w, h };
}

describe("groupLines", () => {
  it("puts items that share a baseline on one line, left to right", () => {
    const lines = groupLines([item("world", 40, 100.5), item("Hello", 10, 100), item("!", 70, 101)]);
    expect(lines).toHaveLength(1);
    expect(lines[0].text).toBe("Hello world!");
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

  it("carves a generous band above a full-width figure caption", () => {
    const paras = page2();
    const cap = paras.findIndex((p) => p.text.startsWith("Figure 1"));
    const regions = figureRegions(paras, { gutterX: 300, pageBottom: 760 });
    const region = regions.find((r) => r.caption === cap);
    expect(region).toBeDefined();
    expect(region!.kind).toBe("figure");
    // generous: from the page top down to the caption — the canvas ink scan
    // (trimBandTop) cuts body text above the figure out of the clip
    expect(region!.top).toBe(8);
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
    // generous band: nothing bounds it, the ink scan trims the clip later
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
    expect(region!.top).toBe(8);
    expect(region!.bottom).toBeCloseTo(328, 0);
  });

  it("trimBandTop cuts the band above a long white run but keeps small figure gaps", () => {
    // rows: body line, big gap, legend, small gap, chart ink down to the end
    const rows = [
      true, true, false, false, false, false, false, false, false, false,
      true, false, false, true, true, false, true, true, true, true,
    ];
    // 8 white rows between body and legend > gapLimit 4 → block starts at
    // the legend's top ink row + one margin row
    expect(trimBandTop(rows, 4)).toBe(11);
    // a 2-row gap inside the figure (legend → chart) does not split it
    const tight = [false, true, true, false, false, true, true, true];
    expect(trimBandTop(tight, 4)).toBe(1);
    // all white → last row (degenerate, caller rejects earlier)
    expect(trimBandTop([false, false, false], 4)).toBe(2);
  });

  it("includes table header and data rows in the search band below the caption", () => {
    const paragraphs = groupParagraphs(groupLines([
      item("Table 1: Architecture comparison.", 10, 120, 250),
      item("Method", 10, 145, 50),
      item("Loops", 200, 145, 50),
      item("Baseline", 10, 165, 60),
      item("1", 200, 165, 10),
      item("Proposed", 10, 180, 60),
      item("2", 200, 180, 10),
      item("Table 2: Training cost.", 10, 230, 220),
    ]), 1.4, null);
    const [region] = figureRegions(paragraphs, { gutterX: null, pageBottom: 300 });
    expect(region.kind).toBe("table");
    expect(region.top).toBeLessThan(140);
    expect(region.bottom).toBeGreaterThan(185);
    expect(region.bottom).toBeLessThan(230);
  });

  it("ignores ordinary paragraphs", () => {
    const paras = page2().filter((p) => !/^(Figure|Table|Fig\.)/.test(p.text.trim()));
    expect(figureRegions(paras, { gutterX: 300, pageBottom: 760 })).toHaveLength(0);
  });
});

describe("ruledTableRows", () => {
  it("retains every row up to the last rule and leaves later prose outside", () => {
    const image = new ImageData(120, 190);
    image.data.fill(255);
    const ink = (row: number, start: number, count: number) => {
      for (let x = start; x < start + count; x++) {
        const i = (row * image.width + x) * 4;
        image.data.fill(224, i, i + 3);
      }
    };
    // Caption continuation split by text extraction.
    [4, 17, 30].forEach((row) => ink(row, 8, 25));
    [50, 70, 112].forEach((row) => ink(row, 8, 105));
    [55, 62, 79, 90, 103, 145, 156].forEach((row) => ink(row, 8, 18));
    ink(170, 8, 105);
    expect(ruledTableRows(image, 1)).toEqual({ top: 50, bottom: 112 });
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

describe("isJunkLine", () => {
  it("drops superscript marker rows and bare ellipses", () => {
    expect(isJunkLine("1 , 2")).toBe(true);
    expect(isJunkLine("2 , †")).toBe(true);
    expect(isJunkLine("…")).toBe(true);
    expect(isJunkLine("1,000 2,000")).toBe(true);
  });

  it("keeps every line that carries a letter", () => {
    expect(isJunkLine("1 Introduction")).toBe(false);
    expect(isJunkLine("Lianghui Zhu , Shijie Wang")).toBe(false);
    expect(isJunkLine("Huazhong University of Science & Technology")).toBe(false);
    expect(isJunkLine("")).toBe(true);
  });
});

describe("groupLines mixed-script absorption", () => {
  const sup = (str: string, x: number, y: number): ReflowItem => ({ str, x, y, w: str.length * 4, h: 8 });
  const body = (str: string, x: number, y: number): ReflowItem => ({ str, x, y, w: str.length * 6, h: 12 });

  it("keeps author superscripts attached to the author line", () => {
    // Raised 4pt on a smaller font: within half the taller glyph.
    const lines = groupLines([
      body("Lianghui Zhu", 108, 210),
      sup("1,2", 188, 206),
      body(", Shijie Wang", 200, 210),
    ]);
    expect(lines).toHaveLength(1);
    expect(lines[0].text).toBe("Lianghui Zhu 1,2, Shijie Wang");
  });

  it("attaches a leading superscript to the affiliation text that follows it", () => {
    const lines = groupLines([
      sup("1", 108, 330),
      body("Huazhong University", 116, 334),
    ]);
    expect(lines).toHaveLength(1);
    expect(lines[0].text).toBe("1 Huazhong University");
  });

  it("still breaks at a real next line", () => {
    const lines = groupLines([
      body("Abstract", 108, 100),
      body("We introduce Mistral 7B.", 108, 118),
    ]);
    expect(lines).toHaveLength(2);
  });
});

describe("headingLevel by font size", () => {
  it("promotes clearly larger text to document title (level 3)", () => {
    expect(headingLevel("Mixture-of-Loops Transformer", 14.4, 10)).toBe(3);
  });

  it("keeps author lines at body size out of the heading tiers", () => {
    expect(headingLevel("Lianghui Zhu 1 , Shijie Wang, Xinggang Wang", 10, 10)).toBe(0);
    expect(headingLevel("Huazhong University of Science & Technology, ByteDance Seed", 10.9, 10)).toBe(0);
  });

  it("still reads section numbers at body size", () => {
    expect(headingLevel("1 Introduction", 10, 10)).toBe(1);
    expect(headingLevel("2.1 Related Work", 10, 10)).toBe(2);
    expect(headingLevel("Abstract", 10, 10)).toBe(1);
  });

  it("aggregates the max font over a paragraph's lines", () => {
    const mk = (str: string, y: number, h: number): ReflowItem => ({ str, x: 10, y, w: str.length * 5, h });
    const lines = groupLines([mk("Big Title of the Paper", 100, 18), mk("a body paragraph long enough to count for sure", 130, 10)]);
    const paras = groupParagraphs(lines);
    expect(paras.map((p) => p.font)).toEqual([18, 10]);
    expect(bodyFontOf(paras)).toBe(10);
    expect(headingLevel("1 Introduction", 10, 12.1)).toBe(0); // oversized body: not a heading tier
  });
});

describe("signatureBlock", () => {
  const para = (text: string, font: number): ReflowParagraph => {
    const line: ReflowLine = { items: [{ str: text, x: 10, y: 0, w: text.length * 5, h: font }], text, top: 0, bottom: font, left: 10, right: 10 + text.length * 5, paragraph: 0, font };
    return { lines: [line], top: 0, bottom: font, left: 10, right: 10 + text.length * 5, text, font };
  };

  it("takes the author and affiliation lines after the title, ending at the abstract", () => {
    const paras = [
      para("Mixture-of-Loops Transformer", 18),
      para("Lianghui Zhu 1 , Shijie Wang, Xinggang Wang, Jinze Bai", 12),
      para("Huazhong University of Science & Technology, ByteDance Seed, University of Toronto", 10),
      para("Abstract. We introduce Mistral 7B, a language model with 7 billion parameters.", 10),
      para("1 Introduction. Language models are everywhere these days, are they not?", 10),
    ];
    expect([...signatureBlock(paras)]).toEqual([1, 2]);
  });

  it("is empty without a document title", () => {
    const paras = [para("Just some body text that runs long enough to count as body text here.", 10)];
    expect(signatureBlock(paras).size).toBe(0);
  });
});
