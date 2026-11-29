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
import { groupLines, groupParagraphs, layoutPage, wrapByCharacters, type ReflowLayout } from "../lib/pdfReflow";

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

// ── paragraph translation on the canvas ──────────────────────────────────────
// The page is re-laid out: every original line keeps its pixels and its x, and
// a band with the Chinese is inserted after the last line of each paragraph.
// `pageStyle` follows the layout, so the scroll box and the text layer stay in
// sync with what is drawn.
const translated = computed(() => props.translated === true);
const ZH_FONT_RATIO = 0.92;
let reflow: ReflowLayout | null = null;
let reflowLines: ReturnType<typeof groupLines> = [];
let reflowParagraphs: ReturnType<typeof groupParagraphs> = [];
/** Chinese lines per paragraph index, as shown on the page. */
const zhByParagraph = ref<Map<number, string[]>>(new Map());
const zhFontPx = ref(12);
let translateRun = 0;
let stopTranslated: (() => void) | null = null;
const reflowReady = ref(false);

/** Paragraph texts of the current page, in document order (index = paragraph). */
function paragraphTexts(): string[] {
  return reflowParagraphs.map((p) => p.text.replace(/\s+/g, " ").trim());
}

/** Measure Chinese text with the canvas font so the bands are the right size. */
function wrapZh(text: string, width: number, fontPx: number): string[] {
  const canvas = canvasRef.value;
  const ctx = canvas?.getContext("2d");
  if (!ctx) return wrapByCharacters(text, width, fontPx);
  ctx.save();
  ctx.font = `${fontPx}px "PingFang SC", "Hiragino Sans GB", "Songti SC", "Noto Serif CJK SC", serif`;
  const out: string[] = [];
  let rest = text.replace(/\s+/g, " ").trim();
  while (ctx.measureText(rest).width > width && rest.length > 1) {
    // Prefer a break after punctuation near the limit, else a hard break.
    let cut = 0;
    for (let i = 0; i < rest.length; i++) {
      if (ctx.measureText(rest.slice(0, i + 1)).width > width) break;
      cut = i + 1;
    }
    let soft = -1;
    for (const mark of "。，、；：！？") {
      const at = rest.lastIndexOf(mark, cut - 1);
      if (at > soft && at >= cut * 0.5) soft = at + 1;
    }
    if (soft > 0) cut = soft;
    out.push(rest.slice(0, cut).trim());
    rest = rest.slice(cut).trim();
  }
  if (rest) out.push(rest);
  ctx.restore();
  return out.length ? out : [text.trim()];
}

function buildLayout(): ReflowLayout {
  const translations = new Map<number, string>();
  for (const [p, lines] of zhByParagraph.value) if (lines.length) translations.set(p, lines.join(""));
  const fontPx = Math.max(10, Math.round((reflowLines[0]?.bottom ?? 0) - (reflowLines[0]?.top ?? 0)) * ZH_FONT_RATIO) || 12;
  zhFontPx.value = fontPx;
  return layoutPage(reflowLines, reflowParagraphs, { fontPx, wrap: wrapZh, translations });
}
const actionsVisible = ref(false);
/** Page the current selection belongs to — the note only shows on that page. */
const textSelPage = ref<number | null>(null);
const pageText = ref("");
/** Text items with page-local positions (CSS px), kept for `textNear`. */
type PositionedText = { str: string; x: number; y: number; w: number; h: number };
let positionedText: PositionedText[] = [];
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
/** The scale the current canvas was rendered at, to detect a changed fit. */
let lastBaseScale = 0;

async function loadDoc() {
  loading.value = true;
  error.value = "";
  try {
    const task = pdfjsLib.getDocument({ url: props.src, wasmUrl: WASM_URL });
    doc = await task.promise;
    numPages.value = doc.numPages;
    await renderPage(props.page);
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
    reportError("pdf", `loadDoc failed: ${error.value}`, e instanceof Error ? e.stack : undefined);
  } finally {
    loading.value = false;
  }
}

// ── the reflow painter ───────────────────────────────────────────────────────
// One off-screen canvas holds the pristine page (device pixels). The visible
// canvas is the rebuilt page: each original line is copied from the pristine
// page at its new y, and the Chinese band is drawn right after it. The text
// layer spans are moved by the same offsets so selection still works.
let pristine: HTMLCanvasElement | null = null;

async function renderReflowed(pdfPage: pdfjsLib.PDFPageProxy, viewport: pdfjsLib.PageViewport, dpr: number, baseScale: number) {
  const canvas = canvasRef.value;
  if (!canvas) return;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  // 1. the pristine page, once per page
  if (!pristine || pristine.width !== Math.floor(viewport.width) || pristine.height !== Math.floor(viewport.height)) {
    pristine = document.createElement("canvas");
    pristine.width = Math.floor(viewport.width);
    pristine.height = Math.floor(viewport.height);
    const pctx = pristine.getContext("2d");
    if (!pctx) return;
    await pdfPage.render({ canvasContext: pctx, viewport, canvas: pristine }).promise;
  }
  // 2. the layout: needs the text items (from the text layer pass that ran before)
  if (!reflowLines.length || !reflowParagraphs.length) {
    reflow = null;
    reflowReady.value = false;
    canvas.width = pristine.width;
    canvas.height = pristine.height;
    ctx.drawImage(pristine, 0, 0);
    pageStyle.value.height = `${Math.floor(viewport.height / dpr)}px`;
    return;
  }
  reflow = buildLayout();
  const scale = baseScale * dpr;
  const cssHeight = Math.ceil(reflow.height);
  canvas.width = Math.floor(viewport.width);
  canvas.height = Math.floor(cssHeight * dpr);
  canvas.style.width = `${Math.floor(viewport.width / dpr)}px`;
  canvas.style.height = `${cssHeight}px`;
  pageStyle.value.height = `${cssHeight}px`;
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  // 3. copy each original line strip to its new place
  const strips = stripRanges(reflowLines);
  for (const strip of strips) {
    const targetTop = reflow.placements.find((pl) => pl.line === strip.first)?.top ?? strip.top;
    const sy = Math.round(strip.top * scale);
    const sh = Math.max(1, Math.round(strip.bottom * scale) - sy);
    ctx.drawImage(pristine, 0, sy, pristine.width, sh, 0, Math.round(targetTop * scale), canvas.width, sh);
  }
  // 4. the Chinese
  ctx.fillStyle = "#1f3a5f";
  ctx.font = `${zhFontPx.value * scale}px "PingFang SC", "Hiragino Sans GB", "Songti SC", "Noto Serif CJK SC", serif`;
  ctx.textBaseline = "top";
  for (const band of reflow.bands) {
    const x = band.left * scale;
    band.lines.forEach((text, i) => {
      ctx.fillText(text, x, (band.top + i * zhFontPx.value * 1.45) * scale);
    });
  }
  // 5. move the text layer spans onto the moved lines
  shiftTextLayer();
  reflowReady.value = true;
  trace(
    `reflowed page ${pdfPage.pageNumber}: ${reflowLines.length} lines, ${reflow.bands.length} bands, +${reflow.grown}px`,
  );
}

/** Vertical ranges of lines that are consecutive on the page and share a fate (copied in one piece). */
function stripRanges(lines: typeof reflowLines): Array<{ top: number; bottom: number; first: number }> {
  const out: Array<{ top: number; bottom: number; first: number }> = [];
  lines.forEach((line, i) => {
    const last = out[out.length - 1];
    if (last && line.top - last.bottom <= 2 && (reflow?.placements.find((pl) => pl.line === i)?.top ?? 0) - (reflow?.placements.find((pl) => pl.line === last.first)?.top ?? 0) === line.top - last.top) {
      last.bottom = line.bottom;
    } else {
      out.push({ top: line.top, bottom: line.bottom, first: i });
    }
  });
  return out;
}

/** Translate every text-layer span by the offset its line moved (pdf.js sets left/top in %). */
function shiftTextLayer() {
  const layer = textLayerRef.value;
  if (!layer || !reflow) return;
  const spans = Array.from(layer.querySelectorAll<HTMLElement>("span"));
  if (!spans.length) return;
  // pdf.js leaves the spans in text-content order; we map them to lines by their
  // own top position (percent of the *original* page height).
  const layerHeight = layer.clientHeight || parseFloat(pageStyle.value.height) || 1;
  const moves = reflow.placements
    .map((pl) => ({ from: reflowLines[pl.line].top, to: pl.top }))
    .sort((a, b) => a.from - b.from);
  for (const span of spans) {
    const top = (parseFloat(span.style.top) / 100) * layerHeight;
    let best = moves[0];
    for (const m of moves) if (Math.abs(m.from - top) < Math.abs(best.from - top)) best = m;
    const shift = best.to - best.from;
    if (shift !== 0) span.style.top = `${((top + shift) / layerHeight) * 100}%`;
  }
}

/** Ask for the paragraphs of this page that are not translated yet. */
async function translatePage() {
  if (!translated.value || !reflowParagraphs.length) return;
  const myToken = ++translateRun;
  const texts = paragraphTexts();
  const wanted: number[] = [];
  const sources: string[] = [];
  texts.forEach((text, i) => {
    if (text.length >= 25 && !(zhByParagraph.value.get(i)?.length)) {
      wanted.push(i);
      sources.push(text);
    }
  });
  if (!sources.length) return;
  stopTranslated?.();
  const unlisten = await onTranslatedLine((line) => {
    if (myToken !== translateRun) return;
    const p = wanted[line.index];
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

/** Record one paragraph's translation and repaint (batched per animation frame). */
let repaintScheduled = false;
function setZh(paragraph: number, text: string) {
  const width = Math.max(reflowParagraphs[paragraph]?.right - reflowParagraphs[paragraph]?.left, 1);
  const fontPx = zhFontPx.value || 12;
  const lines = wrapZh(text, width, fontPx);
  const next = new Map(zhByParagraph.value);
  next.set(paragraph, lines);
  zhByParagraph.value = next;
  if (repaintScheduled) return;
  repaintScheduled = true;
  requestAnimationFrame(() => {
    repaintScheduled = false;
    void repaintReflowed();
  });
}

/** Repaint the current page from the pristine copy with the current layout (no pdf.js work). */
async function repaintReflowed() {
  if (!translated.value || !pristine) return;
  const canvas = canvasRef.value;
  if (!canvas) return;
  const dpr = window.devicePixelRatio || 1;
  const scale = pristine.width / parseFloat(pageStyle.value.width || String(pristine.width));
  await renderReflowed(currentPdfPage!, currentViewport!, dpr, scale / dpr);
}

let currentPdfPage: pdfjsLib.PDFPageProxy | null = null;
let currentViewport: pdfjsLib.PageViewport | null = null;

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
    .map((item) => {
      const tx = item.transform ?? [1, 0, 0, 1, 0, 0];
      // pdf.js transform: [a, b, c, d, e, f]; (e, f) is the baseline origin in viewport units.
      const size = Math.max(Math.hypot(tx[0], tx[1]), Math.hypot(tx[2], tx[3]), 1);
      return { str: item.str ?? "", x: tx[4], y: tx[5] - size, w: item.width ?? 0, h: size };
    });
  pageText.value = rawItems
    .map((item) => `${item.str ?? ""}${item.hasEOL ? "\n" : " "}`)
    .join("")
    .replace(/\s+/g, " ");
  trace(`text layer page ${pdfPage.pageNumber}: ${rawItems.length} spans, ${el.childElementCount} nodes`);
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
    currentPdfPage = pdfPage;
    currentViewport = viewport;
    if (translated.value) {
      // the items are in page-local CSS px at baseScale; group them now
      reflowLines = groupLines(positionedText);
      reflowParagraphs = groupParagraphs(reflowLines);
    }

    if (translated.value) {
      await renderReflowed(pdfPage, viewport, dpr, baseScale);
      if (myToken !== renderToken) return;
    } else {
      reflow = null;
      reflowReady.value = false;
      pageStyle.value.height = `${Math.floor(viewport.height / dpr)}px`;
      const renderTask = pdfPage.render({ canvasContext: ctx, viewport, canvas });
      await renderTask.promise;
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
    void translatePage();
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
  wrapObserver = new ResizeObserver(() => {
    measureWrap();
    measurePage();
    // Keep the page fitted while the window changes (sidebar opening, column
    // drag, window resize). Compare against the scale the canvas was actually
    // painted at so a late layout always wins over the startup guess. Only a
    // change of ≥ 8px matters: a scrollbar appearing is not a new column width.
    if (props.scale === undefined && naturalSize.value.width && numPages.value && wrapSize.value.width >= MIN_BOX_WIDTH) {
      const next = fitScale(wrapSize.value, naturalSize.value, props.fit ?? "width");
      if (Math.abs(next - lastBaseScale) * naturalSize.value.width >= 8) void renderPage(props.page);
    }
  });
  if (canvasWrapRef.value) wrapObserver.observe(canvasWrapRef.value);
  if (bodyRef.value) wrapObserver.observe(bodyRef.value);
  measureWrap();
  measurePage();
});
watch(() => props.src, () => {
  zhByParagraph.value = new Map();
  pristine = null;
  void loadDoc();
});
watch(translated, async () => {
  zhByParagraph.value = new Map();
  pristine = null;
  await nextTick();
  await renderPage(props.page);
});
watch(
  () => props.page,
  () => {
    zhByParagraph.value = new Map();
    pristine = null;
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
.textLayer {
  z-index: 2;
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