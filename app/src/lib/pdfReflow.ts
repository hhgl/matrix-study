/**
 * Reflow a PDF page so that a Chinese translation can be printed under each
 * paragraph — on the canvas itself.
 *
 * A PDF is a drawing: the text has no flow. What we can do is
 *
 *   1. group the page's text items into lines (same baseline) and the lines
 *      into paragraphs (vertical gaps larger than the line pitch),
 *   2. decide, for every paragraph, how much room its translation needs at a
 *      given font size,
 *   3. rebuild the page as a stack of bands: each original line keeps its
 *      pixels and its x position, and the translation of a paragraph is
 *      inserted right after its last line.
 *
 * The result is a *layout*: for every original line the y position it moves
 * to, plus the translation bands. `PdfViewer` paints the original page strip
 * by strip at those offsets and then draws the Chinese in the bands.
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
}

/** A paragraph: consecutive lines that are close together. */
export interface ReflowParagraph {
  lines: ReflowLine[];
  top: number;
  bottom: number;
  left: number;
  right: number;
  text: string;
}

/** Where an original line ends up after the insert. */
export interface ReflowPlacement {
  /** Index into `lines`. */
  line: number;
  /** New top of the line, in output coordinates. */
  top: number;
}

/** A Chinese translation band. */
export interface ReflowBand {
  paragraph: number;
  top: number;
  height: number;
  left: number;
  width: number;
  /** The translation, already wrapped by the caller's measure. */
  lines: string[];
}

export interface ReflowLayout {
  placements: ReflowPlacement[];
  bands: ReflowBand[];
  /** Total height of the rebuilt page. */
  height: number;
  /** How much the content was shifted by at the bottom (0 when nothing moved). */
  grown: number;
}

export interface ReflowOptions {
  /** Lines whose baselines are within this distance are the same line. */
  lineTolerance?: number;
  /** A vertical gap larger than this many line heights starts a new paragraph. */
  paragraphGap?: number;
  /** Paragraphs shorter than this are not translated (captions, labels, page numbers). */
  minChars?: number;
  /** Font size of the Chinese, in page CSS pixels. */
  fontPx: number;
  /** Line height of the Chinese as a multiple of the font size. */
  zhLineHeight?: number;
  /** Space above and below a translation band. */
  bandPadding?: number;
  /** Measures how a text wraps inside a width: returns the wrapped lines. */
  wrap: (text: string, width: number, fontPx: number) => string[];
  /** Translations by paragraph index; missing means "no translation". */
  translations: Map<number, string>;
}

const DEFAULTS = {
  lineTolerance: 3,
  paragraphGap: 1.6,
  minChars: 25,
  zhLineHeight: 1.45,
  bandPadding: 5,
};

/** Group items into visual lines (same baseline, within a tolerance), top of the page first. */
export function groupLines(items: ReflowItem[], tolerance = DEFAULTS.lineTolerance): ReflowLine[] {
  const kept = items.filter((it) => it.str.trim() !== "" && it.w > 0).map((it) => ({ ...it, str: it.str }));
  kept.sort((a, b) => a.y - b.y || a.x - b.x);
  const lines: ReflowLine[] = [];
  for (const item of kept) {
    const last = lines[lines.length - 1];
    if (last && Math.abs(item.y - last.items[0].y) <= tolerance) {
      last.items.push(item);
    } else {
      lines.push({ items: [item], text: "", top: item.y, bottom: item.y + item.h, left: item.x, right: item.x + item.w, paragraph: -1 });
    }
  }
  for (const line of lines) {
    line.items.sort((a, b) => a.x - b.x);
    line.text = joinItems(line.items);
    line.top = Math.min(...line.items.map((it) => it.y));
    line.bottom = Math.max(...line.items.map((it) => it.y + it.h));
    line.left = Math.min(...line.items.map((it) => it.x));
    line.right = Math.max(...line.items.map((it) => it.x + it.w));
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
    const gap = /^[\s（(【[]$/.test(prev) || /^[\s）)】].,;:!?，。；：！？]/.test(it.str) ? "" : " ";
    out += gap + it.str;
  }
  return out.replace(/\s+/g, " ").trim();
}

/** Group lines into paragraphs: a vertical gap larger than `gap × line height` breaks. */
export function groupParagraphs(lines: ReflowLine[], gap = DEFAULTS.paragraphGap): ReflowParagraph[] {
  const paragraphs: ReflowParagraph[] = [];
  for (const line of lines) {
    const last = paragraphs[paragraphs.length - 1];
    const prevLine = last?.lines[last.lines.length - 1];
    if (last && prevLine && continuesParagraph(prevLine, line, gap)) {
      line.paragraph = paragraphs.length - 1;
      last.lines.push(line);
      last.top = Math.min(last.top, line.top);
      last.bottom = Math.max(last.bottom, line.bottom);
      last.left = Math.min(last.left, line.left);
      last.right = Math.max(last.right, line.right);
      last.text = `${last.text} ${line.text}`.trim();
      continue;
    }
    line.paragraph = paragraphs.length;
    paragraphs.push({ lines: [line], top: line.top, bottom: line.bottom, left: line.left, right: line.right, text: line.text });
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
export function continuesParagraph(prev: ReflowLine, line: ReflowLine, gap: number): boolean {
  const pitch = Math.max(prev.bottom - prev.top, line.bottom - line.top, 1);
  // Line pitch is the distance between two consecutive baselines; a paragraph
  // break is a gap clearly larger than that. Using (bottom → top) of the boxes
  // underestimates the pitch for tightly set text, so compare with the pitch
  // itself, scaled by `gap`, minus the box height.
  // The advance between two consecutive lines is (pitch + leading); body text
  // in papers has 15–25% leading, a paragraph break is ≥ 1.8× the pitch. The
  // box height is the font size, so compare the gap between the boxes.
  const advance = line.top - prev.top;
  if (advance > pitch * gap + 4) return false;
  // Different columns of the same page (two-column papers) never join.
  if (line.left > prev.right - pitch) return false;
  // A line that starts noticeably to the right of the previous one and is short
  // is a page number, a heading number or a floating label.
  if (line.left - prev.left > pitch * 1.2 && line.right - line.left < prev.right - prev.left) return false;
  // A short line (a paragraph's last line) followed by one that starts further
  // right and does not reach beyond it: the previous paragraph ended.
  if (prev.right - prev.left < (line.right - line.left) * 0.6 && line.left - prev.left > pitch * 0.5) return false;
  return true;
}

/**
 * Build the layout. Lines keep their relative order and x; translations are
 * inserted after the last line of their paragraph. Paragraphs that are too
 * short or have no translation are passed through untouched.
 */
export function layoutPage(lines: ReflowLine[], paragraphs: ReflowParagraph[], options: ReflowOptions): ReflowLayout {
  const fontPx = options.fontPx;
  const lineHeight = fontPx * (options.zhLineHeight ?? DEFAULTS.zhLineHeight);
  const padding = options.bandPadding ?? DEFAULTS.bandPadding;
  const minChars = options.minChars ?? DEFAULTS.minChars;
  const byParagraph = new Map<number, ReflowLine[]>();
  for (const line of lines) byParagraph.set(line.paragraph, [...(byParagraph.get(line.paragraph) ?? []), line]);

  const placements: ReflowPlacement[] = [];
  const bands: ReflowBand[] = [];
  let cursor = 0;
  let grown = 0;
  for (let p = 0; p < paragraphs.length; p++) {
    const paragraph = paragraphs[p];
    const paragraphLines = byParagraph.get(p) ?? [];
    const translation = options.translations.get(p)?.trim() ?? "";
    const translatable = translation.length > 0 && paragraph.text.replace(/\s+/g, " ").length >= minChars;
    // Keep the original gap above the paragraph: `cursor` is the bottom of the
    // previous band (or of the previous paragraph), in output coordinates.
    const gapAbove = Math.max(0, paragraph.top - (p === 0 ? 0 : paragraphs[p - 1].bottom));
    cursor += gapAbove;
    for (const line of paragraphLines) {
      placements.push({ line: lines.indexOf(line), top: cursor + (line.top - paragraph.top) });
    }
    cursor += paragraph.bottom - paragraph.top;
    if (translatable) {
      const width = Math.max(paragraph.right - paragraph.left, 1);
      const wrapped = options.wrap(translation, width, fontPx);
      const bandHeight = wrapped.length * lineHeight + padding * 2;
      bands.push({ paragraph: p, top: cursor + padding, height: bandHeight, left: paragraph.left, width, lines: wrapped });
      cursor += bandHeight;
      grown += bandHeight;
    }
  }
  return { placements, bands, height: cursor, grown };
}

/** Chinese text of a translation, wrapped by character count when no measurer is available. */
export function wrapByCharacters(text: string, width: number, fontPx: number): string[] {
  const perLine = Math.max(1, Math.floor(width / fontPx));
  const out: string[] = [];
  let rest = text.replace(/\s+/g, " ").trim();
  while (rest.length > perLine) {
    // Prefer a break after punctuation, otherwise a hard break.
    let cut = rest.lastIndexOf("。", perLine);
    if (cut < perLine * 0.5) cut = rest.lastIndexOf("，", perLine);
    if (cut < perLine * 0.5) cut = rest.lastIndexOf(" ", perLine);
    if (cut < perLine * 0.5) cut = perLine - 1;
    out.push(rest.slice(0, cut + 1).trim());
    rest = rest.slice(cut + 1).trim();
  }
  if (rest) out.push(rest);
  return out;
}
