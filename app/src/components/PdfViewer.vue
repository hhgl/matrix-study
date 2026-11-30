<script setup lang="ts">
// Middle pane: renders one PDF page to a canvas with pdf.js. Page navigation
// is controlled by the parent (the linkage store); this component only draws
// the given `page` and emits update:page when the user clicks prev/next.
//
// Box-select: when `selectionMode` is true, a transparent overlay above the
// canvas captures pointer events. The user drags a rectangle, releases, then
// either confirms (emits `select` with a CSS-pixel rect) or cancels (emits
// `selectCancel`). The actual canvas-pixel cropping + PNG encoding is done by
// the parent so PdfViewer stays free of canvas-data concerns.

import { ref, watch, onMounted, onBeforeUnmount, computed, nextTick } from "vue";
import * as pdfjsLib from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { reportError, trace } from "../lib/frontendLog";
import { createBoxSelectState } from "./PdfViewer.select";
import type { Rect } from "../lib/pdfCoords";
import type { Highlight } from "../api";
import MarginNote from "./MarginNote.vue";
import { expandToSentence } from "../lib/sentence";
import { fitScale } from "../lib/pdfFit";
import { translateDocument, onTranslatedLine } from "../api";
import { bodyFontOf, columnOf, figureRegions, findGutter, groupLines, groupParagraphs, headingLevel, isInk, isJunkLine, MIN_CHARS, signatureBlock, trimBandTop, type FigureRegion } from "../lib/pdfReflow";

pdfjsLib.GlobalWorkerOptions.workerSrc = workerUrl;

const WASM_URL = `${import.meta.env.BASE_URL}pdfjs-wasm/`;

const props = defineProps<{
  src: string;
  page: number;
  scale?: number;
  /**
   * How the page is sized when `scale` is not given.
   * - "width": fill the column, scroll vertically (the default, good for reading)
   * - "page": shrink so the whole page fits the viewport at once
   */
  fit?: "width" | "page";
  selectionMode?: boolean;
  highlights?: Highlight[];
  /** Margin annotation (translation + explanation) for the current selection. */
  annotation?: { status: "idle" | "loading" | "ready" | "error"; translation: string; explanation: string };
  /** The user's own note for the highlighted passage, if one was saved. */
  note?: string;
  /** The selected passage text, shown as the first (collapsed) section. */
  annotationText?: string;
  /**
   * Print the Chinese translation under every paragraph of the page, on the
   * canvas itself (the page is re-laid out to make room). Off by default.
   */
  translated?: boolean;
}>();
const emit = defineEmits<{
  (e: "update:page", page: number): void;
  (e: "select", rect: Rect): void;
  (e: "selectCancel"): void;
  (e: "textAction", payload: { action: "explain" | "translate" | "ask"; text: string }): void;
  (e: "textSelect", payload: { text: string; flipped: boolean; rect: { x: number; y: number; width: number; height: number } }): void;
  (
    e: "note",
    payload: {
      text: string;
      rect: { x: number; y: number; width: number; height: number };
      note: string;
    },
  ): void;
  (
    e: "highlight",
    payload: { text: string; rect: { x: number; y: number; width: number; height: number } },
  ): void;
}>();

// Expose the rendered canvas so the parent can crop pixel data from it when
// the user confirms a box-select. We can't `defineExpose` the underlying
// HTMLCanvasElement directly because refs aren't exposed by default; the
// parent can grab it via template ref + getCurrentInstance or by passing an
// external ref. Simpler: emit the canvas reference once it's ready and let
// the parent stash it.
/**
 * Text around a page-local CSS-px rect: items that overlap the rect first
 * (top to bottom), then the nearest lines above/below as context. Used to give
 * the formula explainer the sentences surrounding the formula.
 */
function textNear(rect: { x: number; y: number; width: number; height: number }, maxChars = 600): string {
  const cx = rect.x + rect.width / 2;
  const cy = rect.y + rect.height / 2;
  const inside = positionedText.filter(
    (it) => it.x < rect.x + rect.width && it.x + Math.max(it.w, 1) > rect.x && it.y < rect.y + rect.height && it.y + it.h > rect.y,
  );
  const scored = positionedText
    .filter((it) => !inside.includes(it))
    .map((it) => ({ it, d: Math.hypot(it.x + it.w / 2 - cx, it.y + it.h / 2 - cy) }))
    .sort((a, b) => a.d - b.d)
    .slice(0, 40)
    .map((s) => s.it);
  const lines = new Map<number, PositionedText[]>();
  const push = (it: PositionedText) => {
    const key = Math.round(it.y / 4);
    const bucket = lines.get(key) ?? [];
    bucket.push(it);
    lines.set(key, bucket);
  };
  inside.forEach(push);
  scored.forEach(push);
  const ordered = [...lines.keys()].sort((a, b) => a - b);
  return ordered
    .map((key) =>
      (lines.get(key) ?? [])
        .slice()
        .sort((a, b) => a.x - b.x)
        .map((it) => it.str)
        .join(" "),
    )
    .join("\n")
    .replace(/\s+/g, " ")
    .slice(0, maxChars);
}

defineExpose({
  getCanvas: () => canvasRef.value,
  goPrev,
  goNext,
  getNumPages: () => numPages.value,
  textNear,
});

const canvasRef = ref<HTMLCanvasElement | null>(null);
const textLayerRef = ref<HTMLDivElement | null>(null);
const pageStyle = ref<Record<string, string>>({ width: "0px", height: "0px" });

// ── paragraph translation as HTML overlay bands ──────────────────────────────
// The canvas always shows the pristine page; each paragraph's Chinese is an
// absolutely positioned HTML band that covers the paragraph's box. Nothing on
// the page is repainted or moved, so the page height, the scroll box and the
// text layer keep their original geometry.
const translated = computed(() => props.translated === true);
let reflowLines: ReturnType<typeof groupLines> = [];
let reflowParagraphs: ReturnType<typeof groupParagraphs> = [];
/** Chinese translation per paragraph index. */
const zhByParagraph = ref<Map<number, string>>(new Map());
let translateRun = 0;
let stopTranslated: (() => void) | null = null;

/** Paragraph texts of the current page, in document order (index = paragraph).
 * Paragraphs inside a carved figure region are the figure's own labels, not
 * body text — they stay out of the reading flow and out of translation. */
function paragraphTexts(): Array<[number, string]> {
  const out: Array<[number, string]> = [];
  reflowParagraphs.forEach((p, i) => {
    if (insideFigure(p, figureRects.value)) return;
    const text = p.text.replace(/\s+/g, " ").trim();
    // Superscript marker rows carry no words — nothing to translate.
    if (isJunkLine(text)) return;
    out.push([i, text]);
  });
  return out;
}

/** Reactive snapshot of the reflow paragraphs, refreshed when a page's text
 * layer is (re)grouped; the plain `let` above feeds this on each regroup. */
const translatedParagraphs = ref<ReturnType<typeof groupParagraphs>>([]);
/** Areas of the page that belong to a figure/table, in page points: the ink
 * bounding box of each carve band (or the raw band when the canvas is not
 * readable). Paragraphs centered inside one are figure labels. */
const figureRects = ref<Array<{ left: number; right: number; top: number; bottom: number }>>([]);
/** True when a paragraph's center falls inside a carved figure/table region. */
function insideFigure(p: { left: number; right: number; top: number; bottom: number }, regions: Array<{ left: number; right: number; top: number; bottom: number }>): boolean {
  const cx = (p.left + p.right) / 2;
  const cy = (p.top + p.bottom) / 2;
  return regions.some((r) => cx >= r.left && cx <= r.right && cy >= r.top && cy <= r.bottom);
}
function syncParagraphs() {
  translatedParagraphs.value = reflowParagraphs;
}

/**
 * The mixed reading flow shown beside the page while translation is on: each
 * paragraph renders its English source followed by its Chinese translation.
 * Paragraphs too short to translate (headings, page numbers) pass through.
 */
const mixParagraphs = computed(() => {
  // Figure-internal labels and superscript marker rows ("1 , 2") are excluded
  // from the reading flow entirely.
  const src = translatedParagraphs.value
    .map((paragraph, i) => ({ paragraph, i }))
    .filter(({ paragraph }) => !insideFigure(paragraph, figureRects.value) && !isJunkLine(paragraph.text));
  // Two-column pages: the line loop walks the page top-down, so paragraphs
  // alternate between the columns. The pane reads one column fully first
  // (full-width blocks ride with the left one), each by vertical position.
  const gutter = findGutter(reflowLines)?.x ?? null;
  const order = src
    .map(({ paragraph, i }) => {
      const column = columnOf(paragraph.lines[0], gutter);
      return { i, column: column === -1 ? 0 : column, top: paragraph.top };
    })
    .sort((a, b) => a.column - b.column || a.top - b.top)
    .map((entry, position) => ({ [entry.i]: position }))
    .reduce((acc, map) => Object.assign(acc, map), {} as Record<number, number>);
  const bodyFont = bodyFontOf(translatedParagraphs.value);
  const subs = signatureBlock(translatedParagraphs.value);
  return src
    .map(({ paragraph, i }) => {
      const text = paragraph.text.replace(/\s+/g, " ").trim();
      const column0 = columnOf(paragraph.lines[0], gutter);
      return {
        i,
        text,
        zh: zhByParagraph.value.get(i) ?? "",
        heading: text.length < MIN_CHARS,
        hlevel: headingLevel(text, paragraph.font, bodyFont),
        sub: subs.has(i),
        column: column0 === -1 ? 0 : column0,
        top: paragraph.top,
      };
    })
    .sort((a, b) => (order[a.i] ?? 0) - (order[b.i] ?? 0));
});



/**
 * The reading flow: paragraphs and figures interleaved by column and vertical
 * position, so a drawing sits right above its caption, exactly like on the
 * page.
 */
const paneItems = computed(() => {
  const paras = mixParagraphs.value.map((para) => ({ kind: "p" as const, column: para.column, top: para.top, para }));
  const figs = paneFigures.value.map((fig) => ({ kind: "fig" as const, column: fig.column, top: fig.top, fig }));
  return [...paras, ...figs].sort((a, b) => a.column - b.column || a.top - b.top);
});

/** Cut the figure/table bands out of the page canvas into inline images. */
/** A figure/table region clipped out of the rendered page canvas. */
interface PaneFigure {
  key: string;
  src: string;
  top: number;
  column: number;
}
const paneFigures = ref<PaneFigure[]>([]);

async function renderPaneFigures() {
  const canvas = canvasRef.value;
  const natural = naturalSize.value;
  const rects: Array<{ left: number; right: number; top: number; bottom: number }> = [];
  const out: PaneFigure[] = [];
  if (canvas?.width && natural.width && reflowParagraphs.length) {
    const gutter = findGutter(reflowLines)?.x ?? null;
    const regions = figureRegions(reflowParagraphs, { gutterX: gutter, pageBottom: natural.height - 8 });
    const k = canvas.width / natural.width;
    for (const region of regions) {
      const clip = clipCanvasRegion(canvas, region, k);
      if (clip) {
        rects.push(clip.rect);
        const caption = reflowParagraphs[region.caption];
        const column = columnOf(caption.lines[0], gutter);
        out.push({
          key: `${region.kind}-${region.caption}`,
          src: clip.src,
          top: clip.rect.top,
          column: column === -1 ? 0 : column,
        });
      } else {
        // No pixel access (or a blank band): fall back to the raw band for
        // label exclusion, but show no image.
        rects.push({ left: region.left, right: region.right, top: region.top, bottom: region.bottom });
      }
    }
  }
  figureRects.value = rects;
  paneFigures.value = out;
  const dims = out.map((f) => `${f.src.length}B`).join(",") || "-";
  trace(`pane figures page ${props.page}: ${out.length}/${rects.length} regions [${dims}]`);
}

/** Render one page-space rect as a PNG trimmed to its ink; a blank band
 * (e.g. a table caption with nothing below) returns null and is dropped. */
function clipCanvasRegion(canvas: HTMLCanvasElement, region: FigureRegion, k: number): { src: string; rect: { left: number; right: number; top: number; bottom: number } } | null {
  const sx = Math.max(0, Math.floor(region.left * k));
  const sy = Math.max(0, Math.floor(region.top * k));
  const sw = Math.min(canvas.width - sx, Math.round((region.right - region.left) * k));
  const sh = Math.min(canvas.height - sy, Math.round((region.bottom - region.top) * k));
  if (sw < 8 || sh < 8) return null;
  const band = document.createElement("canvas");
  band.width = sw;
  band.height = sh;
  const bctx = band.getContext("2d");
  // jsdom's canvas stub lacks pixel access — no ink pruning there.
  if (!bctx || typeof bctx.getImageData !== "function") return null;
  // The page canvas keeps blank areas transparent; fill white first so the
  // crop is opaque and blank areas read as white, not invisible black.
  bctx.fillStyle = "#ffffff";
  bctx.fillRect(0, 0, sw, sh);
  bctx.drawImage(canvas, sx, sy, sw, sh, 0, 0, sw, sh);
  const image = bctx.getImageData(0, 0, sw, sh);
  const px = image.data;
  let minX = sw;
  let minY = sh;
  let maxX = -1;
  let maxY = -1;
  const rowInk: boolean[] = [];
  for (let y = 0; y < sh; y += 2) {
    let inked = false;
    for (let x = 0; x < sw; x += 2) {
      const o = (y * sw + x) * 4;
      if (isInk(px[o], px[o + 1], px[o + 2], px[o + 3])) {
        inked = true;
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
        if (y < minY) minY = y;
        if (y > maxY) maxY = y;
      }
    }
    rowInk.push(inked);
  }
  if (maxX < 0) return null;
  // The band is generous (page top down to the caption). Cut it to the drawn
  // figure: white runs wider than ~28pt above the figure belong to body text.
  if (region.kind === "figure") {
    minY = trimBandTop(rowInk, Math.round(28 * k / 2)) * 2;
  }
  minX = Math.max(0, minX - 8);
  minY = Math.max(0, Math.min(minY - 8, sh - 1));
  maxX = Math.min(sw - 1, maxX + 8);
  maxY = Math.min(sh - 1, maxY + 8);
  const crop = document.createElement("canvas");
  crop.width = maxX - minX + 1;
  crop.height = maxY - minY + 1;
  crop.getContext("2d")?.drawImage(band, minX, minY, crop.width, crop.height, 0, 0, crop.width, crop.height);
  return {
    src: crop.toDataURL("image/png"),
    rect: {
      left: region.left + minX / k,
      right: region.left + maxX / k,
      top: region.top + minY / k,
      bottom: region.top + maxY / k,
    },
  };
}

const actionsVisible = ref(false);
/** Page the current selection belongs to — the note only shows on that page. */
const textSelPage = ref<number | null>(null);
const pageText = ref("");
/** Text items with page-local positions (CSS px), kept for `textNear`. */
type PositionedText = { str: string; x: number; y: number; w: number; h: number };
let positionedText: PositionedText[] = [];
let activeRenderTask: { cancel(): void; promise: Promise<unknown> } | null = null;
const wrapScrollTop = ref(0);
const textSel = ref<{
  text: string;
  left: number;
  top: number;
  flipped: boolean;
  rect: { x: number; y: number; width: number; height: number };
  /** Selection box in page-local CSS pixels, used to anchor the margin leader. */
  box: { left: number; top: number; width: number; height: number };
} | null>(null);
const canvasWrapRef = ref<HTMLDivElement | null>(null);
const wrapSize = ref({ width: 0, height: 0 });
/** Viewport of the page at scale 1 (CSS px), remembered to recompute the fit. */
const naturalSize = ref({ width: 0, height: 0 });

const numPages = ref(0);
const loading = ref(true);
const error = ref("");

let doc: pdfjsLib.PDFDocumentProxy | null = null;
let renderToken = 0;
let refitQueued = false;
/** The scale the current canvas was rendered at, to detect a changed fit. */
let lastBaseScale = 0;

/** Width of the translation pane in px (null = the CSS default 40%). The
 * splitter persists the value so the chosen split survives restarts. */
const PANE_KEY = "matrixstudy.pdf-pane-width";
const PANE_MIN = 300;
const paneWidth = ref<number | null>(null);
const paneDragging = ref(false);

function applyPaneWidth(px: number | null) {
  paneWidth.value = px;
  try {
    if (px === null) localStorage.removeItem(PANE_KEY);
    else localStorage.setItem(PANE_KEY, String(Math.round(px)));
  } catch {
    // persistence is best-effort
  }
}

function startPaneDrag(e: PointerEvent) {
  e.preventDefault();
  const body = bodyRef.value;
  if (!body) return;
  paneDragging.value = true;
  const bodyLeft = body.getBoundingClientRect().left;
  const bodyWidth = body.clientWidth;
  const GAP = 10;
  const maxPane = Math.max(PANE_MIN + 340, Math.floor(bodyWidth * 0.72));
  const move = (ev: MouseEvent) => {
    paneWidth.value = Math.round(Math.min(Math.max(PANE_MIN, bodyWidth - (ev.clientX - bodyLeft) - GAP), maxPane));
  };
  const up = () => {
    paneDragging.value = false;
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    applyPaneWidth(paneWidth.value);
    // the wrap settled while refits were suppressed — fit once now
    measureWrap();
    queueRefit();
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  move(e);
}

function resetPaneWidth() {
  applyPaneWidth(null);
}

/** Re-fit the page when the wrap width changed by ≥ 8px; observer and drag-end
 * share this so resize bursts collapse into one trailing re-render. */
function queueRefit() {
  if (paneDragging.value || props.scale !== undefined || !naturalSize.value.width || !numPages.value || wrapSize.value.width < MIN_BOX_WIDTH) return;
  const next = fitScale(wrapSize.value, naturalSize.value, props.fit ?? "width");
  if (Math.abs(next - lastBaseScale) * naturalSize.value.width >= 8 && !refitQueued) {
    refitQueued = true;
    requestAnimationFrame(() => {
      refitQueued = false;
      void renderPage(props.page);
    });
  }
}

async function loadDoc() {
  loading.value = true;
  error.value = "";
  try {
    const task = pdfjsLib.getDocument({ url: props.src, wasmUrl: WASM_URL });
    doc = await task.promise;
    numPages.value = doc.numPages;
    // The first paint must wait for a stable layout: the mix pane, tabs and
    // fonts all settle right after mount, and rendering before that bakes in
    // a wrong wrap width (a second render then fixes it seconds later).
    await nextTick();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    await renderPage(props.page);
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
    reportError("pdf", `loadDoc failed: ${error.value}`, e instanceof Error ? e.stack : undefined);
  } finally {
    loading.value = false;
  }
}

async function translatePage() {
  if (!translated.value || !reflowParagraphs.length) return;
  const myToken = ++translateRun;
  const texts = paragraphTexts();
  trace(
    `paragraphs page ${props.page}: ${reflowParagraphs
      .map((p, i) => `${i}@${Math.round(p.top)},${Math.round(p.left)}w${Math.round(p.right - p.left)}:[${p.text.replace(/\s+/g, " ").slice(0, 160)}]`)
      .join("\n  ")}`,
  );
  const wanted: number[] = [];
  const sources: string[] = [];
  for (const [i, text] of texts) {
    if (text.length >= MIN_CHARS && !zhByParagraph.value.has(i)) {
      wanted.push(i);
      sources.push(text);
    }
  }
  if (!sources.length) return;
  trace(`translatePage p${props.page} (run ${myToken}): wanted=[${wanted}] sources=${sources.length}`);
  stopTranslated?.();
  const unlisten = await onTranslatedLine((line) => {
    if (myToken !== translateRun) return;
    const p = wanted[line.index];
    trace(`translate line ${line.index} -> p${p}: ${(line.text ?? "").slice(0, 40)}`);
    if (p === undefined || !line.text) return;
    setZh(p, line.text);
  });
  if (myToken !== translateRun) {
    unlisten();
    return;
  }
  stopTranslated = unlisten;
  try {
    const result = await translateDocument(sources);
    if (myToken !== translateRun) return;
    trace(
      `translatePage p${props.page} done (run ${myToken}): ${result.filter(Boolean).length}/${sources.length}`,
    );
    result.forEach((text, i) => {
      if (text) setZh(wanted[i], text);
    });
  } catch (e) {
    trace(`pdf translate failed: ${e instanceof Error ? e.message : String(e)}`);
  } finally {
    unlisten();
    if (stopTranslated === unlisten) stopTranslated = null;
  }
}

/** Record one paragraph's translation; the overlay band appears reactively. */
function setZh(paragraph: number, text: string) {
  if (!text) return;
  const next = new Map(zhByParagraph.value);
  next.set(paragraph, text);
  zhByParagraph.value = next;
}

// A transparent text layer sits on top of the canvas so the user can select
// sentences with the mouse; pdf.js positions absolutely-placed spans.
async function renderTextLayer(pdfPage: pdfjsLib.PDFPageProxy, scale: number) {
  const el = textLayerRef.value;
  if (!el) return;
  const viewport = pdfPage.getViewport({ scale });
  const textContent = await pdfPage.getTextContent();
  el.innerHTML = "";
  const layer = new pdfjsLib.TextLayer({
    textContentSource: textContent,
    container: el,
    viewport,
  });
  await layer.render();
  const rawItems = (textContent as {
    items?: Array<{ str?: string; hasEOL?: boolean; transform?: number[]; width?: number; height?: number }>;
  }).items ?? [];
  positionedText = rawItems
    .filter((item) => (item.str ?? "").trim() !== "" && Array.isArray(item.transform) && item.transform.length >= 6)
    .map((item): PositionedText | null => {
      const tx = item.transform ?? [1, 0, 0, 1, 0, 0];
      // pdf.js transform: [a, b, c, d, e, f]; (e, f) is the baseline origin in viewport units.
      // Rotated text (arXiv stamps, sidebar watermarks) has a non-axis-aligned
      // matrix; its items sit on fake "baselines" that would pollute the line
      // grouping, so they are skipped for grouping and overlays.
      if (Math.abs(tx[1]) > 0.01 || Math.abs(tx[2]) > 0.01) return null;
      const size = Math.max(Math.hypot(tx[0], tx[1]), Math.hypot(tx[2], tx[3]), 1);
      // pdf.js reports y in PDF user space (origin bottom-left); flip to
      // top-origin so "ascending y" is the reading order everywhere downstream
      // (grouping, paragraph text, translation order). Without this the mix
      // pane shreds paragraphs bottom-up and pairs translations with the
      // wrong fragments.
      const pageH = naturalSize.value.height || viewport.height / (viewport.scale || 1);
      return { str: item.str ?? "", x: tx[4], y: pageH - tx[5], w: item.width ?? 0, h: size };
    })
    .filter((item): item is PositionedText => item !== null);
  pageText.value = rawItems
    .map((item) => `${item.str ?? ""}${item.hasEOL ? "\n" : " "}`)
    .join("")
    .replace(/\s+/g, " ");
  trace(`text layer page ${pdfPage.pageNumber}: ${rawItems.length} spans, ${el.childElementCount} nodes`);
  reflowLines = groupLines(positionedText);
  reflowParagraphs = groupParagraphs(reflowLines);
  syncParagraphs();
  if (translated.value) {
    // Translation only needs the paragraph text — start it while the canvas
    // is still painting. Figure carving must wait for the painted canvas
    // (renderPage calls it after the render task resolves).
    void translatePage();
  }
}

function onTextMouseUp() {
  const el = textLayerRef.value;
  const sel = window.getSelection();
  if (!el || !sel || sel.isCollapsed || sel.rangeCount === 0) {
    actionsVisible.value = false;
    // Keep the anchor while a note is displayed so the mark does not blink out.
    if (!noteVisible.value) textSel.value = null;
    return;
  }
  const picked = sel.toString().replace(/\s+/g, " ").trim();
  // A single word carries too little context for translation: widen it to the
  // sentence that contains it, and use that sentence for the annotation.
  const text = expandToSentence(pageText.value, picked);
  if (text.length < 2) {
    actionsVisible.value = false;
    if (!noteVisible.value) textSel.value = null;
    return;
  }
  const range = sel.getRangeAt(0);
  if (!el.contains(range.commonAncestorContainer)) {
    actionsVisible.value = false;
    if (!noteVisible.value) textSel.value = null;
    return;
  }
  const rect = range.getBoundingClientRect();
  const layerRect = el.getBoundingClientRect();
  const BAR_HEIGHT = 30;
  const below = rect.bottom - layerRect.top + BAR_HEIGHT;
  // Near the bottom of the page the bar would be clipped: put it above instead.
  const flipped = below > layerRect.height;
  const layerW = layerRect.width || 1;
  const layerH = layerRect.height || 1;
  textSel.value = {
    text: text.slice(0, 800),
    left: Math.max(0, rect.left - layerRect.left),
    top: flipped
      ? Math.max(0, rect.top - layerRect.top - BAR_HEIGHT - 4)
      : Math.max(0, rect.bottom - layerRect.top + 4),
    flipped,
    rect: {
      x: (rect.left - layerRect.left) / layerW,
      y: (rect.top - layerRect.top) / layerH,
      width: rect.width / layerW,
      height: rect.height / layerH,
    },
    box: {
      left: rect.left - layerRect.left,
      top: rect.top - layerRect.top,
      width: rect.width,
      height: rect.height,
    },
  };
  // Guard against drag selections that cover most of the page: those usually
  // mean the user swept across the whole document and the text is unusable.
  const coverage = rect.height / layerH;
  trace(
    `pdf text selection: ${textSel.value.text.length} chars, coverage ${(coverage * 100).toFixed(0)}%, ${textSel.value.flipped ? "flipped" : "below"}`,
  );
  actionsVisible.value = true;
  textSelPage.value = props.page;
  if (coverage <= 0.5) {
    // Let the parent kick off the automatic translation next to the selection.
    emit("textSelect", { text: textSel.value.text, flipped, rect: textSel.value.rect });
  }
}

function saveHighlightFromSelection() {
  const sel = textSel.value;
  if (!sel) return;
  emit("highlight", { text: sel.text, rect: sel.rect });
  textSel.value = null;
  textSelPage.value = null;
  actionsVisible.value = false;
  window.getSelection()?.removeAllRanges();
}

function textAction(action: "explain" | "translate" | "ask") {
  const sel = textSel.value;
  if (!sel) return;
  emit("textAction", { action, text: sel.text });
  textSel.value = null;
  textSelPage.value = null;
  actionsVisible.value = false;
  window.getSelection()?.removeAllRanges();
}

const pageWidth = computed(() => parseFloat(pageStyle.value.width || "0") || 0);

const bodyRef = ref<HTMLDivElement | null>(null);
const pageRef = ref<HTMLElement | null>(null);

/** Page origin inside the pdf-body box (accounts for scrolling). */
const pageOffset = ref({ left: 0, top: 0 });
const layerSize = ref({ width: 0, height: 0 });
const contentSize = ref({ width: 0, height: 0 });
/** Width of the note layer: at least the visible pane so the card sits on its right edge. */
const layerWidth = computed(() => Math.max(contentSize.value.width, layerSize.value.width));

const DOCK_MARGIN = 12;
const CARD_WIDTH = 288;

type NoteSource = { status: "idle" | "loading" | "ready" | "error"; translation: string; explanation: string };

/** A pinned note keeps its wording and anchor even after the selection goes away. */
const pinned = ref<{ page: number; box: { left: number; top: number; width: number; height: number }; note: NoteSource } | null>(null);

const isPinned = computed(() => !!pinned.value);
const selectionOnThisPage = computed(() => textSelPage.value === props.page);
const liveNote = computed<NoteSource | null>(() =>
  props.annotation && selectionOnThisPage.value ? props.annotation : null,
);
const noteSource = computed<NoteSource>(() => {
  if (pinned.value && pinned.value.page === props.page) return pinned.value.note;
  return liveNote.value ?? { status: "idle", translation: "", explanation: "" };
});
const activeBox = computed(() => {
  if (pinned.value && pinned.value.page === props.page) return pinned.value.box;
  if (!selectionOnThisPage.value) return null;
  return textSel.value?.box ?? null;
});
const noteVisible = computed(
  () => !!noteSource.value && noteSource.value.status !== "idle" && !!activeBox.value,
);

const dockedRef = ref<HTMLDivElement | null>(null);
const cardPos = ref<{ top: number; right: number } | null>(null);
const dragging = ref<{ startX: number; startY: number; top: number; right: number } | null>(null);

/** Persistent blue mark so the picked words stay highlighted after focus moves. */
const markBox = computed(() => (noteVisible.value ? activeBox.value : null));

const dockStyle = computed(() => {
  const box = activeBox.value;
  if (!box) return {};
  const width = Math.min(CARD_WIDTH, Math.max(200, layerSize.value.width - DOCK_MARGIN * 2));
  const anchorY = pageOffset.value.top + box.top + box.height / 2;
  // The layer lives inside the scroller: keep the card header inside the part
  // that is on screen right now, so 展开后的关闭按钮 always stays reachable.
  const visibleTop = wrapScrollTop.value + DOCK_MARGIN;
  const visibleBottom = wrapScrollTop.value + (wrapSize.value.height || layerSize.value.height);
  const minTop = visibleTop;
  const maxTop = Math.max(minTop, visibleBottom - 220);
  const naturalTop = Math.min(Math.max(minTop, anchorY - 24), maxTop);
  const top = cardPos.value?.top ?? naturalTop;
  const right = cardPos.value?.right ?? DOCK_MARGIN;
  return {
    width: `${width}px`,
    top: `${top}px`,
    left: `${Math.max(0, layerWidth.value - right - width)}px`,
  };
});

function onCardPointerDown(event: PointerEvent) {
  const target = event.target as HTMLElement | null;
  // Drag only from the card chrome: form controls must keep focus and caret.
  if (target?.closest("button, textarea, input, select, a, [contenteditable='true']")) return;
  const el = dockedRef.value;
  const body = bodyRef.value;
  if (!el || !body) return;
  const cardRect = el.getBoundingClientRect();
  const bodyRect = body.getBoundingClientRect();
  dragging.value = {
    startX: event.clientX,
    startY: event.clientY,
    top: cardRect.top - bodyRect.top,
    right: bodyRect.right - cardRect.right,
  };
  cardPos.value = { top: dragging.value.top, right: dragging.value.right };
  el.setPointerCapture(event.pointerId);
  event.preventDefault();
}

function onCardPointerMove(event: PointerEvent) {
  const drag = dragging.value;
  const body = bodyRef.value;
  if (!drag || !body) return;
  const maxTop = Math.max(0, layerSize.value.height - 80);
  const maxRight = Math.max(0, layerSize.value.width - 160);
  cardPos.value = {
    top: Math.min(Math.max(0, drag.top + event.clientY - drag.startY), maxTop),
    right: Math.min(Math.max(4, drag.right - (event.clientX - drag.startX)), maxRight),
  };
}

function onCardPointerUp(event: PointerEvent) {
  if (!dragging.value) return;
  dragging.value = null;
  dockedRef.value?.releasePointerCapture?.(event.pointerId);
}

/** Point on the page where the leader starts (pdf-body coordinates). */
const anchorPoint = computed(() => {
  const box = activeBox.value;
  if (!box) return null;
  return {
    x: Math.min(pageOffset.value.left + box.left + box.width, pageOffset.value.left + pageWidth.value - 2) + 2,
    y: pageOffset.value.top + box.top + box.height / 2,
  };
});

/** Elbow polyline from the highlight to the docked card on the right edge. */
const leaderPath = computed(() => {
  const anchor = anchorPoint.value;
  if (!anchor) return "";
  const cardLeft = parseFloat(String(dockStyle.value.left)) || 0;
  const cardTop = parseFloat(String(dockStyle.value.top)) || DOCK_MARGIN;
  const endY = cardTop + 18;
  const elbowX = pageOffset.value.left + pageWidth.value + 8;
  return `M ${anchor.x.toFixed(1)} ${anchor.y.toFixed(1)} L ${elbowX.toFixed(1)} ${anchor.y.toFixed(1)} L ${elbowX.toFixed(1)} ${endY.toFixed(1)} L ${cardLeft.toFixed(1)} ${endY.toFixed(1)}`;
});

function saveNote(payload: { note: string }) {
  const sel = activeBox.value;
  const text = pinned.value && pinned.value.page === props.page ? "" : textSel.value?.text ?? "";
  if (!sel || !text) return;
  emit("note", {
    text,
    rect: textSel.value?.rect ?? { x: 0, y: 0, width: 0, height: 0 },
    note: payload.note,
  });
}

function pinNote() {
  const box = activeBox.value;
  const note = noteSource.value;
  if (!box || note.status === "idle") return;
  pinned.value = { page: props.page, box: { ...box }, note: { ...note } };
}

function unpinNote() {
  pinned.value = null;
}

function closeNote() {
  pinned.value = null;
  textSel.value = null;
  actionsVisible.value = false;
}

/** Keep the leader anchored while the user scrolls the page. */
function measurePage() {
  const wrap = canvasWrapRef.value;
  const page = pageRef.value;
  const body = bodyRef.value;
  if (!wrap || !body) return;
  layerSize.value = { width: body.clientWidth, height: body.clientHeight };
  wrapScrollTop.value = wrap.scrollTop;
  contentSize.value = { width: wrap.scrollWidth, height: wrap.scrollHeight };
  if (!page) return;
  const wrapRect = wrap.getBoundingClientRect();
  const pageRect = page.getBoundingClientRect();
  // Content coordinates: the note layer lives inside the scroll container, so
  // anchors must include the current scroll offset to track the page.
  pageOffset.value = {
    left: pageRect.left - wrapRect.left + wrap.scrollLeft,
    top: pageRect.top - wrapRect.top + wrap.scrollTop,
  };

}

async function renderPage(pageNum: number) {
  if (!doc || !canvasRef.value) return;
  if (pageNum < 1 || pageNum > numPages.value) return;

  const myToken = ++renderToken;
  loading.value = true;
  error.value = "";
  try {
    const pdfPage = await doc.getPage(pageNum);
    if (myToken !== renderToken) return;

    const dpr = window.devicePixelRatio || 1;
    const unscaled = pdfPage.getViewport({ scale: 1 });
    naturalSize.value = { width: unscaled.width, height: unscaled.height };
    // Measure the scroll box now instead of trusting the cached value: the fit
    // toggle and the ResizeObserver can race, and a stale box makes the page
    // wider than the column — cut off on both sides and unreachable by scroll.
    measureWrap();
    const baseScale = props.scale ?? fitScale(wrapSize.value, naturalSize.value, props.fit ?? "width");
    lastBaseScale = baseScale;
    const viewport = pdfPage.getViewport({ scale: baseScale * dpr });
    const canvas = canvasRef.value;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    canvas.width = Math.floor(viewport.width);
    canvas.height = Math.floor(viewport.height);
    canvas.style.width = `${Math.floor(viewport.width / dpr)}px`;
    canvas.style.height = `${Math.floor(viewport.height / dpr)}px`;
    // pdf.js positions text spans with `--total-scale-factor` (percent based
    // left/top + font-size calc); without these variables every span collapses
    // to 1px and mouse selections pick up text from the whole page.
    pageStyle.value = {
      width: `${Math.floor(viewport.width / dpr)}px`,
      height: `${Math.floor(viewport.height / dpr)}px`,
      "--scale-factor": `${baseScale}`,
      "--total-scale-factor": `${baseScale}`,
      "--scale-round-x": "1px",
      "--scale-round-y": "1px",
    };
    await renderTextLayer(pdfPage, baseScale);
    measurePage();
    if (myToken !== renderToken) return;
    pageStyle.value.height = `${Math.floor(viewport.height / dpr)}px`;
    // A re-render on the same canvas must cancel the in-flight one first, or
    // pdf.js rejects with "Cannot use the same canvas during multiple render()
    // operations" (rapid page flips, refits).
    activeRenderTask?.cancel();
    try {
      await activeRenderTask?.promise;
    } catch {
      /* cancelled — expected */
    }
    const renderTask = pdfPage.render({ canvasContext: ctx, viewport, canvas });
    activeRenderTask = renderTask;
    try {
      await renderTask.promise;
    } catch (re) {
      if (myToken !== renderToken || (re instanceof Error && re.name === "RenderingCancelledException")) return;
      throw re;
    } finally {
      if (activeRenderTask === renderTask) activeRenderTask = null;
    }

    let nonWhite = 0;
    let sampled = 0;
    try {
      const stride = 8;
      const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
      for (let i = 0; i < data.length; i += 4 * stride) {
        sampled++;
        if (data[i] < 240 || data[i + 1] < 240 || data[i + 2] < 240) nonWhite++;
      }
    } catch (pe) {
      trace(`pixel sample failed: ${pe instanceof Error ? pe.message : String(pe)}`);
    }
    trace(
      `rendered page ${pageNum}: canvas ${canvas.width}x${canvas.height} css ${canvas.style.width}x${canvas.style.height} ink=${nonWhite}/${sampled}`,
    );
    if (translated.value) {
      // The canvas is fully painted here: clipping earlier would read the
      // blank (cleared) canvas and produce an empty image.
      void renderPaneFigures();
    }
    // A page that shrank (width fit → page fit, or a wider column) must start at
    // its top; a leftover scroll offset would hide the header for good.
    const wrap = canvasWrapRef.value;
    if (wrap && wrap.scrollTop > 0) {
      wrap.scrollTop = 0;
      measurePage();
    }
  } catch (e) {
    if (myToken !== renderToken) return;
    error.value = e instanceof Error ? e.message : String(e);
    reportError("pdf", `renderPage(${pageNum}) failed: ${error.value}`, e instanceof Error ? e.stack : undefined);
  } finally {
    if (myToken === renderToken) loading.value = false;
  }
}

function go(delta: number) {
  const next = props.page + delta;
  if (next >= 1 && next <= numPages.value) {
    emit("update:page", next);
  }
}

function goPrev() { go(-1); }
function goNext() { go(1); }

// --- box-select ------------------------------------------------------------

const select = createBoxSelectState();
const selectOverlayRef = ref<HTMLDivElement | null>(null);

const selectionMode = computed(() => props.selectionMode === true);

const dragRect = computed<Rect | null>(() => {
  const v = select.state.value;
  if (v.mode === "dragging") {
    return {
      left: Math.min(v.startCssX, v.endCssX),
      top: Math.min(v.startCssY, v.endCssY),
      width: Math.abs(v.endCssX - v.startCssX),
      height: Math.abs(v.endCssY - v.startCssY),
    };
  }
  if (v.mode === "pending" || v.mode === "confirmed") return v.rect;
  return null;
});

const overlayStyle = computed(() => {
  const r = dragRect.value;
  if (!r || r.width <= 0 || r.height <= 0) return null;
  return {
    left: `${r.left}px`,
    top: `${r.top}px`,
    width: `${r.width}px`,
    height: `${r.height}px`,
  };
});

const showConfirmBar = computed(() => select.state.value.mode === "pending");

function overlayCoords(ev: PointerEvent | MouseEvent): { x: number; y: number } | null {
  const el = selectOverlayRef.value;
  if (!el) return null;
  const rect = el.getBoundingClientRect();
  return {
    x: ev.clientX - rect.left,
    y: ev.clientY - rect.top,
  };
}

function onPointerDown(ev: PointerEvent | MouseEvent) {
  if (!selectionMode.value) return;
  const p = overlayCoords(ev);
  if (!p) return;
  ev.preventDefault();
  // pointerId is on PointerEvent; on MouseEvent fall back to a stable id.
  const pid = "pointerId" in ev ? ev.pointerId : 1;
  (ev.target as Element).setPointerCapture?.(pid);
  select.beginDrag(p.x, p.y);
}

function onPointerMove(ev: PointerEvent | MouseEvent) {
  if (!selectionMode.value) return;
  if (select.state.value.mode !== "dragging") return;
  const p = overlayCoords(ev);
  if (!p) return;
  select.updateDrag(p.x, p.y);
}

function onPointerUp(ev: PointerEvent | MouseEvent) {
  if (!selectionMode.value) return;
  if (select.state.value.mode !== "dragging") return;
  const p = overlayCoords(ev);
  if (!p) return;
  select.updateDrag(p.x, p.y);
  select.endDrag();
}

function confirmSelection() {
  trace(`confirmSelection() entered, mode=${select.state.value.mode}`);
  const v = select.state.value;
  if (v.mode !== "pending") return;
  if (v.rect.width <= 0 || v.rect.height <= 0) {
    select.cancel();
    return;
  }
  emit("select", v.rect);
  select.confirm();
  // Reset to idle so the next drag works without an extra click.
  select.cancel();
  trace(`confirmSelection() done`);
}

function cancelSelection() {
  select.cancel();
  emit("selectCancel");
}

// When selectionMode is turned off, drop any in-progress drag so the next
// activation starts fresh.
watch(selectionMode, (on) => {
  if (!on) select.cancel();
});

watch(
  () => props.page,
  () => {
    actionsVisible.value = false;
    cardPos.value = null;
  },
);

// A fresh selection re-anchors the card next to it, unless the note was dragged
// and pinned on purpose.
watch(
  () => textSel.value?.text,
  () => {
    if (!pinned.value) cardPos.value = null;
  },
);

let wrapObserver: ResizeObserver | null = null;

/** Below this the column is clearly not laid out yet (startup, hidden tab). */
const MIN_BOX_WIDTH = 120;

function measureWrap() {
  const el = canvasWrapRef.value;
  if (!el) return;
  // `clientWidth/Height` exclude scrollbars; the fit must target the area the
  // page can actually occupy, otherwise the scrollbar that appears after a render
  // changes the box and triggers another render (an endless shrink/grow loop).
  const next = { width: el.clientWidth, height: el.clientHeight };
  // A box that is still tiny belongs to a layout that has not happened yet:
  // keep the last sane measurement instead of shrinking the page to nothing.
  if (next.width >= MIN_BOX_WIDTH || !wrapSize.value.width) wrapSize.value = next;
}

onMounted(() => {
  void loadDoc();
  try {
    const saved = Number(localStorage.getItem(PANE_KEY));
    if (Number.isFinite(saved) && saved >= PANE_MIN) paneWidth.value = Math.round(saved);
  } catch {
    // ignore
  }
  wrapObserver = new ResizeObserver(() => {
    measureWrap();
    measurePage();
    // Keep the page fitted while the window changes (sidebar opening, column
    // drag, window resize). Compare against the scale the canvas was actually
    // painted at so a late layout always wins over the startup guess. Only a
    // change of ≥ 8px matters: a scrollbar appearing is not a new column width.
    // Bursts (window restore, pane mount, scrollbar toggling) coalesce into one
    // trailing re-render — eager refits here are what makes opening stutter.
    queueRefit();
  });
  if (canvasWrapRef.value) wrapObserver.observe(canvasWrapRef.value);
  if (bodyRef.value) wrapObserver.observe(bodyRef.value);
  measureWrap();
  measurePage();
});
watch(() => props.src, () => {
  zhByParagraph.value = new Map();
  translateRun += 1;
  void loadDoc();
});
watch(translated, () => {
  zhByParagraph.value = new Map();
  paneFigures.value = [];
  translateRun += 1;
  stopTranslated?.();
  stopTranslated = null;
  if (translated.value && reflowParagraphs.length) {
    void renderPaneFigures();
    void translatePage();
  }
});
watch(
  () => props.page,
  () => {
    zhByParagraph.value = new Map();
    paneFigures.value = [];
    translateRun += 1;
  },
);
watch(
  () => props.fit,
  () => {
    if (numPages.value) void renderPage(props.page);
  },
);
watch(
  () => props.page,
  (p) => renderPage(p),
);

onBeforeUnmount(() => {
  wrapObserver?.disconnect();
  translateRun++;
  stopTranslated?.();
  stopTranslated = null;
  const d = doc as unknown as { destroy?: () => void } | null;
  d?.destroy?.();
});
</script>

<template>
  <div class="pdf-viewer">
    <div ref="bodyRef" class="pdf-body">
      
      <div ref="canvasWrapRef" class="canvas-wrap" @scroll="measurePage">
        <div ref="pageRef" class="page" :style="pageStyle">
          <canvas ref="canvasRef" />
          <div
            v-for="h in highlights ?? []"
            :key="h.id"
            class="hl"
            :class="`hl-${h.color}`"
            :data-highlight-id="h.id"
            :style="{
              left: `${h.rect.x * 100}%`,
              top: `${h.rect.y * 100}%`,
              width: `${h.rect.width * 100}%`,
              height: `${h.rect.height * 100}%`,
            }"
          />
          <div
            ref="textLayerRef"
            class="textLayer"
            data-test="text-layer"
            @mouseup="onTextMouseUp"
            @keyup="onTextMouseUp"
          />
          <div
            v-if="markBox"
            class="sel-mark"
            data-role="selection-mark"
            :style="{
              left: `${markBox.left}px`,
              top: `${markBox.top}px`,
              width: `${markBox.width}px`,
              height: `${markBox.height}px`,
            }"
          />
          <div
            v-if="textSel && actionsVisible"
            class="text-actions"
            data-test="text-actions"
            :style="{ left: `${textSel.left}px`, top: `${textSel.top}px` }"
          >
            <button data-action="text-explain" @mousedown.prevent @click="textAction('explain')">解释</button>
            <button data-action="text-translate" @mousedown.prevent @click="textAction('translate')">翻译</button>
            <button data-action="text-ask" @mousedown.prevent @click="textAction('ask')">追问</button>
            <button data-action="text-highlight" @mousedown.prevent @click="saveHighlightFromSelection">高亮</button>
            <button data-action="text-clear" @mousedown.prevent @click="textSel = null">✕</button>
          </div>
          <div
            v-if="selectionMode"
            ref="selectOverlayRef"
            class="select-layer"
            data-test="select-layer"
            @pointerdown="onPointerDown"
            @pointermove="onPointerMove"
            @pointerup="onPointerUp"
            @mousedown="onPointerDown"
            @mousemove="onPointerMove"
            @mouseup="onPointerUp"
          >
            <div v-if="overlayStyle" class="select-rect" data-test="select-rect" :style="overlayStyle" />
            <div
              v-if="showConfirmBar && dragRect"
              class="select-confirm-bar"
              data-test="confirm-bar"
              :style="{
                left: `${dragRect.left}px`,
                top: `${dragRect.top + dragRect.height + 4}px`,
              }"
              @pointerdown.stop
              @mousedown.stop
              @pointerup.stop
              @mouseup.stop
            >
              <button data-action="confirm-select" class="primary" @click.stop="confirmSelection">确认截图</button>
              <button data-action="cancel-select" @click.stop="cancelSelection">取消</button>
            </div>
          </div>
        </div>
      </div>
        <div
          v-if="translated"
          class="pane-split"
          title="拖动调整宽度 · 双击恢复默认"
          data-test="pane-split"
          @pointerdown="startPaneDrag"
          @dblclick="resetPaneWidth"
        />
        <div v-if="translated" class="mix-pane" data-test="mix-pane" :style="paneWidth ? { width: paneWidth + 'px' } : undefined">
          <template v-for="entry in paneItems" :key="entry.kind === 'p' ? entry.para.i : entry.fig.key">
            <div v-if="entry.kind === 'p'" class="mix-block">
              <p v-if="entry.para.hlevel === 3" class="mix-h0">{{ entry.para.text }}</p>
              <p v-else-if="entry.para.sub" class="mix-sub">{{ entry.para.text }}</p>
              <p v-else-if="entry.para.hlevel === 1" class="mix-h1">{{ entry.para.text }}</p>
              <p v-else-if="entry.para.hlevel === 2" class="mix-h2">{{ entry.para.text }}</p>
              <p v-else class="mix-src">{{ entry.para.text }}</p>
              <p v-if="!entry.para.heading" class="mix-zh" :data-para="entry.para.i">{{ entry.para.zh || "…" }}</p>
            </div>
            <figure v-else class="mix-fig">
              <img :src="entry.fig.src" alt="" data-test="pane-fig-img" />
            </figure>
          </template>
        </div>
        <div v-if="loading" class="overlay">加载中…</div>
        <div v-if="error" class="overlay error">{{ error }}</div>
      <div
        v-if="noteVisible"
        class="annotation-layer"
        data-role="annotation-layer"
        :style="{ width: `${layerWidth}px`, height: `${contentSize.height}px` }"
      >
        <svg
          class="leader-overlay"
          :width="layerWidth"
          :height="contentSize.height"
          data-role="annotation-leader"
        >
          <defs>
            <marker id="leader-arrow" markerWidth="8" markerHeight="8" refX="7" refY="3" orient="auto">
              <path d="M0,0 L7,3 L0,6 Z" fill="var(--accent)" />
            </marker>
          </defs>
          <path
            v-if="leaderPath"
            :d="leaderPath"
            fill="none"
            stroke="var(--accent)"
            stroke-width="1.4"
            marker-end="url(#leader-arrow)"
          />
          <circle v-if="anchorPoint" :cx="anchorPoint.x" :cy="anchorPoint.y" r="3" fill="var(--accent)" />
        </svg>
        <div
          ref="dockedRef"
          class="docked-note"
          :class="{ dragging: !!dragging }"
          :style="dockStyle"
          data-role="docked-note"
          @pointerdown="onCardPointerDown"
          @pointermove="onCardPointerMove"
          @pointerup="onCardPointerUp"
          @pointercancel="onCardPointerUp"
        >
          <MarginNote
            :status="noteSource.status"
            :translation="noteSource.translation"
            :explanation="noteSource.explanation"
            :pinned="isPinned"
            :note="props.note ?? ''"
            :text="props.annotationText ?? ''"
            @save="saveNote"
            @pin="pinNote"
            @unpin="unpinNote"
            @close="closeNote"
          />
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.pdf-viewer {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: #525659;
}
.toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  background: #3d4147;
  color: #eee;
}
.toolbar button {
  background: #4f555c;
  color: #eee;
  border: none;
  border-radius: 4px;
  padding: 4px 10px;
  cursor: pointer;
}
.toolbar button:disabled {
  opacity: 0.4;
  cursor: default;
}
.toolbar-spacer {
  flex: 1;
}
.selection-hint {
  font-size: 12px;
  color: #ffd76a;
}
.page-indicator {
  font-variant-numeric: tabular-nums;
  font-size: 13px;
}
/* Block layout on purpose: a flex container that centres an item taller than
   itself overflows on BOTH sides, and the overflow-start side can never be
   scrolled to — the top of the page would stay hidden. `margin: auto` only
   centres horizontally, so vertical overflow goes to the bottom and scrolls. */
.canvas-wrap {
  position: relative;
  flex: 1;
  min-height: 0;
  /* allow the wrap to shrink when the mix pane opens: a flex item defaults to
     min-width:auto and would otherwise push the pane out of the viewport */
  min-width: 0;
  overflow: auto;
  display: block;
  padding: 12px;
  box-sizing: border-box;
}
canvas {
  box-shadow: 0 2px 12px rgba(0, 0, 0, 0.4);
  background: white;
}
.page {
  position: relative;
  margin: 0 auto;
}
.hl {
  position: absolute;
  mix-blend-mode: multiply;
  border-radius: 2px;
  pointer-events: none;
  z-index: 1;
}
.hl-yellow {
  background: rgba(255, 214, 102, 0.45);
}
.hl-green {
  background: rgba(140, 220, 150, 0.42);
}
.hl-blue {
  background: rgba(130, 180, 255, 0.4);
}
.hl-pink {
  background: rgba(255, 160, 200, 0.4);
}
/* The text layer is `inset: 0` of the page box (official viewer CSS), so it is
   as tall as the page. Its geometry never changes. */
.textLayer {
  z-index: 2;
}
/* Mixed reading pane: the page's paragraphs as HTML, each English source
   followed by its Chinese translation. The canvas keeps the page's figures and
   formulas; the pane carries the bilingual text flow. */
.mix-pane {
  width: 40%;
  flex: none;
  min-width: 300px;
  max-width: 74%;
  overflow-y: auto;
  border-left: 1px solid var(--line);
  background: var(--bg);
  padding: 14px 18px 24px;
  font-family: "PingFang SC", "Hiragino Sans GB", "Songti SC", "Noto Serif CJK SC", serif;
}
.mix-pane p {
  margin: 0;
}
.pane-split {
  flex: none;
  width: 9px;
  margin-left: -2px;
  cursor: col-resize;
  background: transparent;
  touch-action: none;
}
.pane-split:hover {
  background: var(--bg-hover);
}
.mix-src {
  color: var(--fg);
  font-family: ui-serif, Georgia, "Times New Roman", serif;
  font-size: 13.5px;
  line-height: 1.7;
  margin: 0 0 3px !important;
  text-align: justify;
}
.mix-zh {
  color: var(--fg);
  font-size: 13.5px;
  line-height: 1.7;
  margin: 0 0 14px !important;
  text-align: justify;
}
.mix-fig {
  margin: 2px 0 14px !important;
}
.mix-fig img {
  display: block;
  width: 100%;
  height: auto;
  border-radius: 4px;
  background: #fff;
}
/* Headings mirror the SpecReader typography (13.5px body, weight 600,
 * h1 17px / h2 14px, roomy top margins). */
.mix-h0 {
  font-size: 21px;
  font-weight: 700;
  margin: 0.2em 0 0.9em;
}
.mix-sub {
  font-size: 16px;
  font-weight: 400;
  margin: 0.5em 0 1.1em;
}
.mix-h1,
.mix-h2 {
  color: var(--fg);
  font-weight: 600;
  line-height: 1.3;
}
.mix-h1 {
  font-size: 17px;
  margin: 1.6em 0 0.5em !important;
}
.mix-h2 {
  font-size: 14px;
  margin: 1.4em 0 0.4em !important;
}
.textLayer ::selection {
  background: rgba(106, 166, 255, 0.45);
}
.pdf-body {
  position: relative;
  flex: 1;
  min-height: 0;
  display: flex;
}
.annotation-layer {
  position: absolute;
  left: 0;
  top: 0;
  pointer-events: none;
  z-index: 6;
}
.leader-overlay {
  position: absolute;
  left: 0;
  top: 0;
  overflow: visible;
}
.docked-note {
  position: absolute;
  right: 12px;
  pointer-events: auto;
  cursor: grab;
  touch-action: none;
}
.docked-note.dragging {
  cursor: grabbing;
}
.sel-mark {
  position: absolute;
  z-index: 3;
  background: rgba(106, 166, 255, 0.32);
  border-radius: 2px;
  pointer-events: none;
  mix-blend-mode: multiply;
}

.text-actions {
  position: absolute;
  z-index: 8;
  display: flex;
  gap: 2px;
  background: #2a2a30;
  border: 1px solid #3a3a42;
  border-radius: 6px;
  padding: 2px;
  box-shadow: 0 4px 14px rgba(0, 0, 0, 0.45);
}
.text-actions button {
  background: transparent;
  color: #e6e6e6;
  border: none;
  border-radius: 4px;
  padding: 3px 8px;
  font-size: 12px;
  cursor: pointer;
}
.text-actions button:hover {
  background: #3b3b44;
}
.select-layer {
  position: absolute;
  inset: 0;
  cursor: crosshair;
  z-index: 5;
}
.select-rect {
  position: absolute;
  border: 2px solid #ffd76a;
  background: rgba(255, 215, 106, 0.18);
  pointer-events: none;
}
.select-confirm-bar {
  position: absolute;
  display: flex;
  gap: 6px;
  z-index: 6;
}
.select-confirm-bar button {
  background: #4f555c;
  color: #eee;
  border: 1px solid #6a6f78;
  border-radius: 4px;
  padding: 3px 10px;
  cursor: pointer;
  font-size: 12px;
}
.select-confirm-bar button.primary {
  background: #6aa6ff;
  color: #0d1b2a;
  border-color: #6aa6ff;
}
.overlay {
  position: absolute;
  top: 12px;
  left: 50%;
  transform: translateX(-50%);
  background: rgba(0, 0, 0, 0.6);
  color: #fff;
  padding: 6px 12px;
  border-radius: 4px;
  font-size: 13px;
  z-index: 10;
}
.overlay.error {
  background: rgba(170, 0, 0, 0.85);
}
</style>