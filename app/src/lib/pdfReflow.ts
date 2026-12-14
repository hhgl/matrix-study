/**
 * Group a PDF page's text items into visual lines and paragraphs so the viewer
 * can translate paragraph by paragraph.
 *
 * A PDF is a drawing: the text has no flow. What we can do is group the page's
 * text items into lines (same baseline) and the lines into paragraphs
 * (vertical gaps larger than the line pitch). The viewer shows those paragraphs
 * and their translations in a reading pane beside the original PDF page.
 *
 * Everything here is pure (numbers in, numbers out) so it can be unit tested
 * without a canvas.
 */

/** One text item as pdf.js reports it, already in page-local CSS pixels. */
export type ReflowItem = { str: string; x: number; y: number; w: number; h: number };

/** A visual line: items sharing a baseline, sorted left to right. */
export interface ReflowLine {
  items: ReflowItem[];
  text: string;
  /** Top of the line's box (min y over items). */
  top: number;
  /** Bottom of the line's box (max y + h). */
  bottom: number;
  left: number;
  right: number;
  /** Index of the paragraph the line belongs to. */
  paragraph: number;
  /** Max glyph height in the line (font-size proxy). */
  font: number;
}

/** A paragraph: consecutive lines that are close together. */
export interface ReflowParagraph {
  lines: ReflowLine[];
  top: number;
  bottom: number;
  left: number;
  right: number;
  text: string;
  /** Max glyph height over the lines (font-size proxy). */
  font: number;
}

/** The printed heading can use small caps or lettered subsections such as
 * "A." while the index calls the same heading "II-A". */
export function findPaperHeading(paragraphs: ReflowParagraph[], section: { number: string; title: string }) {
  const normalize = (text: string) => text.normalize("NFKC").toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
  const indexed = `${section.number} ${section.title}`.trim();
  const lettered = /^[IVXLCDM]+[-–]([A-Z])\.?\s+(.+)$/i.exec(indexed);
  const labels = [normalize(indexed), ...(lettered ? [normalize(`${lettered[1]} ${lettered[2]}`)] : [])].filter(Boolean);
  const candidates = paragraphs.flatMap((paragraph, index) => paragraph.lines.map((line) => ({ index, line })));
  const exact = candidates.find(({ line }) => labels.includes(normalize(line.text)));
  if (exact) return exact;

  for (const { index, line } of candidates) {
    // The line grouper can join a heading to text across the column gutter.
    // Match complete runs of PDF spans to recover the heading's own bounds.
    const parts = line.items.map((item) => normalize(item.str));
    for (let start = 0; start < parts.length; start++) {
      if (!parts[start] || !labels.some((label) => label.startsWith(parts[start]))) continue;
      let text = "";
      for (let end = start; end < parts.length; end++) {
        text += parts[end];
        if (labels.includes(text)) {
          return { index, line: { ...line, left: line.items[start].x, right: line.items[end].x + line.items[end].w } };
        }
        if (!labels.some((label) => label.startsWith(text))) break;
      }
    }
  }
  const wholeTitle = normalize(section.title);
  const wrapped = paragraphs.findIndex((paragraph) => labels.includes(normalize(paragraph.text))
    || (paragraph.lines.length > 1 && normalize(paragraph.text) === wholeTitle));
  if (wrapped >= 0) return { index: wrapped, line: paragraphs[wrapped].lines[0] };
  return candidates.find(({ line }) =>
    normalize(line.text) === wholeTitle || (wholeTitle === "abstract" && /^abstract\s*[:：–—-]/iu.test(line.text)),
  ) ?? null;
}

const DEFAULTS = {
  lineTolerance: 3,
  paragraphGap: 1.4,
};

/** Paragraphs shorter than this are not translated (captions, labels, page numbers). */
export const MIN_CHARS = 25;

const TOP_LEVEL_WORDS = /^(Abstract|References|Appendix|Acknowledg?ements?|Conclusions?|Introduction)\b/i;

/** A pixel counts as drawn ink only if it is opaque *and* not near-white.
 * Transparent pixels (pdf.js leaves blank page areas at alpha 0, RGB 0) must
 * not read as black ink. */
export function isInk(r: number, g: number, b: number, a: number): boolean {
  return a > 16 && (r < 232 || g < 232 || b < 232);
}

/** Find a ruled table directly below its caption in the rendered page band. */
export function ruledTableRows(image: ImageData, scale: number): { top: number; bottom: number } | null {
  const { data, width, height } = image;
  const ruleWidth = Math.max(24 * scale, width * 0.55);
  // A multi-line caption can be split into several paragraphs by PDF.js.
  const firstRuleLimit = 64 * scale;
  const gapLimit = 17 * scale;
  let top = -1;
  let bottom = -1;
  let lastInk = -1;
  let hasData = false;
  for (let y = 0; y < height; y++) {
    if (top < 0 ? y > firstRuleLimit : y - lastInk > gapLimit) break;
    let run = 0;
    let longest = 0;
    let hasInk = false;
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      // Thin rules can soften to light gray at small render scales.
      if (Math.min(data[i], data[i + 1], data[i + 2]) < 246 && data[i + 3] > 16) {
        hasInk = true;
        longest = Math.max(longest, ++run);
      } else {
        run = 0;
      }
    }
    if (!hasInk) continue;
    lastInk = y;
    if (longest >= ruleWidth) {
      if (top < 0) top = y;
      bottom = y;
    } else if (top >= 0) {
      hasData = true;
    }
  }
  return hasData && bottom - top >= 10 * scale ? { top, bottom } : null;
}

/**
 * Heading level for the reading pane, judged by glyph size first:
 * 3 = document title (clearly larger than body text), 1 = top-level section
 * ("2 Related Work", "Abstract"), 2 = subsection or unnumbered short line,
 * 0 = body text. Number/keyword rules only fire at body size, so an author
 * line starting with a superscript digit never reads as a heading.
 */
export function headingLevel(text: string, font?: number, bodyFont?: number): 0 | 1 | 2 | 3 {
  const t = text.trim();
  if (font !== undefined && bodyFont !== undefined && bodyFont > 0) {
    if (font >= bodyFont * 1.3) return 3;
    // Footnotes and captions render smaller than body: never headings.
    if (font < bodyFont * 0.9) return 0;
    const atBodySize = font <= bodyFont * 1.2;
    if (!atBodySize) return 0;
  }
  if (TOP_LEVEL_WORDS.test(t)) return 1;
  const m = /^(\d+(?:\.\d+)*)\.?\s+\S/.exec(t);
  if (!m) return 0;
  if (Number.parseInt(m[1].split(".")[0] ?? "0", 10) > 99) return 0;
  return m[1].includes(".") ? 2 : 1;
}

/**
 * Signature block: the regular paragraphs that immediately follow the
 * document title (author line, affiliations) and end at the abstract.
 * Returns their indices in the given array so the pane can size them
 * between the title and body text.
 */
export function signatureBlock(paragraphs: ReflowParagraph[]): Set<number> {
  const out = new Set<number>();
  const fonts = paragraphs
    .filter((p) => p.text.length >= MIN_CHARS)
    .map((p) => p.font)
    .sort((a, b) => a - b);
  const bodyFont = fonts.length ? fonts[Math.floor(fonts.length / 2)] : 0;
  const title = paragraphs.findIndex((p) => headingLevel(p.text, p.font, bodyFont) === 3);
  if (title === -1) return out;
  for (let i = title + 1; i < paragraphs.length && i <= title + 4; i++) {
    const p = paragraphs[i];
    if (headingLevel(p.text, p.font, bodyFont) !== 0) break;
    if (/^(Abstract\b|摘要)/i.test(p.text.trim())) break;
    out.add(i);
  }
  return out;
}

/** Body font estimate: median glyph height over the long paragraphs. */
export function bodyFontOf(paragraphs: ReflowParagraph[]): number {
  const fonts = paragraphs
    .filter((p) => p.text.length >= MIN_CHARS)
    .map((p) => p.font)
    .sort((a, b) => a - b);
  return fonts.length ? fonts[Math.floor(fonts.length / 2)] : 0;
}

/**
 * Start row of the ink block that ends at the last inked row: walking upward,
 * white runs longer than `gapLimit` rows end the block. Figure internals
 * (legend above a chart) have small white gaps; body text above the figure
 * sits behind a big one.
 */
export function trimBandTop(rowInk: boolean[], gapLimit: number): number {
  let top = rowInk.length - 1;
  let whiteRun = 0;
  let seen = false;
  for (let y = rowInk.length - 1; y >= 0; y--) {
    if (rowInk[y]) {
      seen = true;
      top = y;
      whiteRun = 0;
    } else if (seen) {
      whiteRun++;
      // Still white after gapLimit rows above the block top: everything
      // further up is outside the figure.
      if (whiteRun > gapLimit) return top + 1;
    }
  }
  return Math.max(0, top);
}

/** Group items into visual lines (same baseline, within a tolerance), top of the page first. */
export function groupLines(items: ReflowItem[], tolerance = DEFAULTS.lineTolerance): ReflowLine[] {
  const kept = items.filter((it) => it.str.trim() !== "" && it.w > 0).map((it) => ({ ...it, str: it.str }));
  kept.sort((a, b) => a.y - b.y || a.x - b.x);
  const lines: ReflowLine[] = [];
  for (const item of kept) {
    const last = lines[lines.length - 1];
    // Same baseline *and* close enough to be the same run of text. A big
    // horizontal gap on the same baseline is the gutter of a two-column page:
    // the right-column line starts a new line object so the two columns can be
    // laid out independently.
    // `last.right` is only up to date after the final pass below, so compute
    // the running right edge of the line being built here.
    const lastRight = last ? Math.max(...last.items.map((it) => it.x + it.w)) : 0;
    const h0 = last?.items[0]?.h ?? 0;
    const baselineGap = Math.abs(item.y - (last?.items[0]?.y ?? item.y));
    // Superscripts (author marks, footnote daggers) render smaller *and* on a
    // shifted baseline; either size may dominate. Absorb when the baselines
    // still overlap within half the larger glyph, so signature blocks keep
    // their marks attached instead of shredding into stray heading rows.
    const mixedScript =
      (item.h <= h0 * 0.75 || h0 <= item.h * 0.75) &&
      baselineGap <= Math.max(tolerance, Math.max(item.h, h0) * 0.5);
    const sameRun =
      last &&
      (baselineGap <= tolerance || mixedScript) &&
      item.x - lastRight <= Math.max(40, item.h * 3);
    if (sameRun) {
      last.items.push(item);
    } else {
      lines.push({ items: [item], text: "", top: item.y, bottom: item.y + item.h, left: item.x, right: item.x + item.w, paragraph: -1, font: item.h });
    }
  }
  for (const line of lines) {
    line.items.sort((a, b) => a.x - b.x);
    line.text = joinItems(line.items);
    line.top = Math.min(...line.items.map((it) => it.y));
    line.bottom = Math.max(...line.items.map((it) => it.y + it.h));
    line.left = Math.min(...line.items.map((it) => it.x));
    line.right = Math.max(...line.items.map((it) => it.x + it.w));
    line.font = Math.max(...line.items.map((it) => it.h));
  }
  return lines;
}

/** Join the items of one line: a space where pdf.js left a gap, nothing else. */
function joinItems(items: ReflowItem[]): string {
  let out = "";
  for (const it of items) {
    if (!out) {
      out = it.str;
      continue;
    }
    const prev = out[out.length - 1];
    const gap = /^[\s（(【[]$/.test(prev) || /^[\s）)】、>,.;:!?，。；：！？…%]/.test(it.str) ? "" : " ";
    out += gap + it.str;
  }
  return out.replace(/\s+/g, " ").trim();
}

const JUNK_LINE = /^[\d\s,，、.。;；:：†‡§¶*·+()（）\-—–…]+$/;

/** Signature-area marker rows ("1 , 2", "2 , †", a bare "…"): digits and
 * symbols without a single letter carry nothing for the reading pane. */
export function isJunkLine(text: string): boolean {
  const t = text.trim();
  if (!t) return true;
  return JUNK_LINE.test(t);
}

/** Group lines into paragraphs: a vertical gap larger than `gap × line height` breaks. */
export function groupParagraphs(lines: ReflowLine[], gap = DEFAULTS.paragraphGap, gutterX?: number | null): ReflowParagraph[] {
  const gutter = gutterX === undefined ? findGutter(lines)?.x ?? null : gutterX;
  const paragraphs: ReflowParagraph[] = [];
  // The last paragraph of each column: on a two-column page the right-column
  // line on a baseline comes right after the left-column one in `lines`, but
  // it continues the right column's previous line, not the left one.
  const lastOfColumn: Array<ReflowParagraph | undefined> = [undefined, undefined];
  for (const line of lines) {
    const column = columnOf(line, gutter);
    const last = column === -1 ? undefined : lastOfColumn[column];
    const prevLine = last?.lines[last.lines.length - 1];
    if (last && prevLine && continuesParagraph(prevLine, line, gap, gutter)) {
      line.paragraph = paragraphs.length - 1;
      last.lines.push(line);
      last.top = Math.min(last.top, line.top);
      last.bottom = Math.max(last.bottom, line.bottom);
      last.left = Math.min(last.left, line.left);
      last.right = Math.max(last.right, line.right);
      last.text = `${last.text} ${line.text}`.trim();
      last.font = Math.max(last.font, line.font);
      continue;
    }
    line.paragraph = paragraphs.length;
    const paragraph = { lines: [line], top: line.top, bottom: line.bottom, left: line.left, right: line.right, text: line.text, font: line.font };
    paragraphs.push(paragraph);
    if (column !== -1) lastOfColumn[column] = paragraph;
  }
  return paragraphs;
}

/**
 * Does `line` continue the paragraph of `prev`?
 * - the vertical gap must be smaller than `(gap - 1) ×` the line pitch, and
 * - the line must start at the previous line's left edge (continuation lines
 *   do), or further right only when it is *not* a short orphan far from the
 *   column (a page number, a floating caption). An indented line that is as
 *   long as the column is a new paragraph — but pdf.js gives us no indent
 *   information for justified text, so we only trust the gap for those.
 */
export function continuesParagraph(prev: ReflowLine, line: ReflowLine, gap: number, gutterX: number | null = null): boolean {
  const pitch = Math.max(prev.bottom - prev.top, line.bottom - line.top, 1);
  // Two-column pages: a line never continues a paragraph that lives in the
  // other column (the right-column line on the same baseline follows the
  // left-column one in reading order).
  if (gutterX !== null && columnOf(prev, gutterX) !== columnOf(line, gutterX)) return false;
  // Line pitch is the distance between two consecutive baselines; a paragraph
  // break is a gap clearly larger than that. Using (bottom → top) of the boxes
  // underestimates the pitch for tightly set text, so compare with the pitch
  // itself, scaled by `gap`, minus the box height.
  // The advance between two consecutive lines is (pitch + leading); body text
  // in papers has 15–25% leading, a paragraph break is ≥ 1.8× the pitch. The
  // box height is the font size, so compare the gap between the boxes.
  const advance = line.top - prev.top;
  if (advance > pitch * gap + 2) return false;
  // Different columns of the same page (two-column papers) never join.
  if (line.left > prev.right - pitch) return false;
  // A line that starts noticeably to the right of the previous one and is short
  // is a page number, a heading number or a floating label.
  if (line.left - prev.left > pitch * 1.2 && line.right - line.left < prev.right - prev.left) return false;
  // A line that starts far to the LEFT of the previous one returns to the main
  // text column from a float sitting next to it (a table row, an equation
  // number). Hanging-indent continuations dedent by less than this.
  if (prev.left - line.left > pitch * 2.2) return false;
  // A short line (a paragraph's last line) followed by one that starts further
  // right and does not reach beyond it: the previous paragraph ended.
  if (prev.right - prev.left < (line.right - line.left) * 0.6 && line.left - prev.left > pitch * 0.5) return false;
  // Two centred lines (a title over an author block, a heading over its rule)
  // do not share a left edge with the body text: they are separate paragraphs
  // even when the vertical gap is small.
  if (Math.abs((prev.left + prev.right) / 2 - (line.left + line.right) / 2) <= pitch && Math.abs(prev.left - line.left) > pitch * 1.2) return false;
  return true;
}

/**
 * Which column (text flow) a line belongs to. Two-column pages have a gutter in
 * the middle; a line that starts right of the gutter is in the right column,
 * anything else in the left one. A single-column page puts everything in the
 * left column.
 */
export function columnOf(line: ReflowLine, gutterX: number | null): 0 | 1 | -1 {
  if (gutterX === null) return 0;
  // A line that starts left of the gutter and ends right of it spans both columns.
  if (line.left < gutterX && line.right > gutterX) return -1;
  return line.left >= gutterX ? 1 : 0;
}

/**
 * Find the gutter of a two-column page: the x range that no line crosses. When
 * the lines form two clear groups (left ones end before x, right ones start
 * after x) the page is two-column, otherwise it returns null.
 */
export function findGutter(lines: ReflowLine[]): { x: number } | null {
  // The gutter is the widest vertical gap that (a) is crossed by few lines and
  // (b) leaves a clear majority of the lines on either side of it. Candidates
  // are every line edge; pages with few lines are single-column by decree.
  if (lines.length < 8) return null;
  const pageLeft = Math.min(...lines.map((l) => l.left));
  const pageRight = Math.max(...lines.map((l) => l.right));
  const pageWidth = Math.max(1, pageRight - pageLeft);
  const edges = Array.from(new Set(lines.flatMap((l) => [l.left, l.right]))).sort((a, b) => a - b);
  let best: { x: number; width: number } | null = null;
  for (let i = 0; i < edges.length - 1; i++) {
    const lo = edges[i];
    const hi = edges[i + 1];
    const width = hi - lo;
    // The gutter lies well inside the page, never at its margins.
    if (lo < pageLeft + pageWidth * 0.3 || hi > pageRight - pageWidth * 0.3) continue;
    const crossing = lines.filter((l) => l.left < lo && l.right > hi).length;
    const left = lines.filter((l) => l.right <= lo).length;
    const right = lines.filter((l) => l.left >= hi).length;
    if (crossing > lines.length * 0.3) continue;
    if (left < 2 || right < 2) continue;
    if (!best || width > best.width) best = { x: (lo + hi) / 2, width };
  }
  return best ? { x: best.x } : null;
}


/** Where a figure or table sits on the page, derived from its caption. */
export interface FigureRegion {
  /** Index (into the same paragraph list) of the caption paragraph. */
  caption: number;
  kind: "figure" | "table";
  left: number;
  right: number;
  top: number;
  bottom: number;
}

const CAPTION_FIGURE = /^(Figure|Fig\.|Scheme|Plate|Chart|插图|图)\s*\d+/i;
const CAPTION_TABLE = /^(Table|表)\s*\d+/i;

/**
 * Locate candidate areas for figures above their captions and tables below
 * theirs. Text under a table caption can be a header or a cell, so only
 * another caption ends the search early. The canvas crop finds the actual edge.
 */
export function figureRegions(
  paragraphs: ReflowParagraph[],
  opts: { gutterX: number | null; pageBottom: number },
): FigureRegion[] {
  if (!paragraphs.length) return [];
  const left = Math.min(...paragraphs.map((p) => p.left));
  const right = Math.max(...paragraphs.map((p) => p.right));
  const columnExtent = (cap: ReflowParagraph): [number, number] => {
    const col = columnOf(cap.lines[0], opts.gutterX);
    if (col === 0) return [left, opts.gutterX === null ? right : opts.gutterX - 2];
    if (col === 1) return [(opts.gutterX ?? left) + 2, right];
    return [left, right];
  };
  // Captions in the other column must not bound this search band.
  const overlaps = (p: ReflowParagraph, l: number, r: number) => p.right > l + 4 && p.left < r - 4;
  const captions = paragraphs.flatMap((paragraph, index) => {
    const text = paragraph.text.replace(/\s+/g, " ").trim();
    const kind = CAPTION_FIGURE.test(text) ? "figure" : CAPTION_TABLE.test(text) ? "table" : null;
    return kind ? [{ paragraph, index, kind }] as const : [];
  });
  const regions: FigureRegion[] = [];
  for (const { paragraph: cap, index, kind } of captions) {
    const [l, r] = columnExtent(cap);
    let top: number;
    let bottom: number;
    if (kind === "figure") {
      // The band is generous; the canvas ink scan (trimBandTop in the viewer)
      // cuts it down to the drawn figure. Text geometry cannot do this: the
      // figure's own labels group into body-like paragraphs.
      top = 8;
      bottom = cap.top - 2;
    } else {
      // Grouped text positions start at the glyph baseline. Using the
      // paragraph bottom would include a full font height below that baseline.
      top = cap.lines[cap.lines.length - 1].top + 1;
      bottom = captions.reduce((end, { paragraph: next }) =>
        next.top > top && overlaps(next, l, r) ? Math.min(end, next.top - next.font) : end,
      opts.pageBottom);
    }
    if (bottom - top >= 8) {
      regions.push({ caption: index, kind, left: l, right: r, top, bottom });
    }
  }
  return regions;
}
