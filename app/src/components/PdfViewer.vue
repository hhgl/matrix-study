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

import { ref, watch, onMounted, onBeforeUnmount, computed, nextTick, inject } from "vue";
import type { Ref } from "vue";
import * as pdfjsLib from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { reportError, trace } from "../lib/frontendLog";
import { PANE_DRAGGING_KEY } from "../composables/useSplitLayout";
import { createBoxSelectState } from "./PdfViewer.select";
import type { Rect } from "../lib/pdfCoords";
import type { Section } from "../lib/segmentQuery";
import type { Highlight } from "../api";
import MarginNote from "./MarginNote.vue";

/** Translation + explanation of the selected sentence, from the parent. */
export interface AnnotationState {
  status: "idle" | "loading" | "ready" | "error";
  translation: string;
  explanation: string;
}
import { expandToSentence, sentenceContext } from "../lib/sentence";
import SelectionPopover from "./SelectionPopover.vue";
import {
  lastHighlightColor,
  rememberHighlightColor,
  type HighlightColor,
} from "../lib/highlightColors";
import { fitScale } from "../lib/pdfFit";
import { scaleBox, type Box } from "../lib/pdfBox";
import { translateDocument } from "../api";
import { looksChinese } from "../lib/textDetect";
import { bodyFontOf, columnOf, figureRegions, findGutter, findPaperHeading, groupLines, groupParagraphs, headingLevel, isInk, isJunkLine, MIN_CHARS, ruledTableRows, signatureBlock, trimBandTop, type FigureRegion, type ReflowParagraph } from "../lib/pdfReflow";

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
  /** What the reader asked about the passage (empty when nothing was asked). */
  question?: string;
  /** The AI's answer to that question, filed on the highlight. */
  answer?: string;
  /** The answer is still streaming. */
  answering?: boolean;
  /** The colour the passage is filed under (null until it is filed). */
  highlightColor?: HighlightColor | null;
  /** Show a bilingual reading pane beside the original PDF page. */
  translated?: boolean;
  /** The document is an English paper: offers 精读 in the selection toolbar. */
  paper?: boolean;
  sectionTarget?: Section | null;
}>();
const emit = defineEmits<{
  (e: "update:page", page: number): void;
  (e: "section-page", page: number): void;
  (e: "select", rect: Rect): void;
  (e: "selectCancel"): void;
  /** A question typed into the popover: answered in the chat, filed on the passage. */
  (
    e: "ask",
    payload: {
      text: string;
      rect: { x: number; y: number; width: number; height: number };
      question: string;
      color: HighlightColor;
    },
  ): void;
  /** 精读: answered in its own tab; the text is all the parent needs. */
  (e: "reading", payload: { text: string }): void;
  /** A click on a filed highlight: the parent loads its card's state. */
  (e: "highlightOpen", highlight: Highlight): void;
  /** A new colour picked on the card; the parent recolours the highlight. */
  (e: "color", color: HighlightColor): void;
  (e: "textSelect", payload: { text: string; flipped: boolean; rect: { x: number; y: number; width: number; height: number } }): void;
  (
    e: "note",
    payload: {
      text: string;
      rect: { x: number; y: number; width: number; height: number };
      note: string;
      /** Picked in the popover; the margin card's own box leaves it to the parent. */
      color?: HighlightColor;
    },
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
  /** The paragraph a sentence sits in (one sentence before and after), for 精读. */
  contextAround: (sentence: string) => sentenceContext(pageText.value, sentence),
  /** The heading a reader passed last before the sentence on its page; "" when there is none. */
  sectionOf,
});

const canvasRef = ref<HTMLCanvasElement | null>(null);
const textLayerRef = ref<HTMLDivElement | null>(null);
const pageStyle = ref<Record<string, string>>({ width: "0px", height: "0px" });

const translated = computed(() => props.translated === true);
const paper = computed(() => props.paper === true);
let reflowLines: ReturnType<typeof groupLines> = [];
const reflowParagraphs = ref<ReturnType<typeof groupParagraphs>>([]);
const zhByParagraph = ref(new Map<number, string>());
const translationStatus = ref<"idle" | "loading" | "done">("idle");
let translateRun = 0;

/** Ink bounds of figures and tables in page points. */
type InkBounds = Pick<FigureRegion, "left" | "right" | "top" | "bottom">;
type MediaBounds = InkBounds & Pick<FigureRegion, "kind" | "caption">;
const figureRects = ref<MediaBounds[]>([]);
/** True when a paragraph's center falls inside a carved figure/table region. */
function insideFigure(p: ReflowParagraph, i: number, regions: MediaBounds[]): boolean {
  const cx = (p.left + p.right) / 2;
  const cy = (p.top + p.bottom) / 2;
  return regions.some((r) => r.caption !== i && cx >= r.left && cx <= r.right && (
    r.kind === "table" ? p.lines.every((line) => line.top >= r.top && line.top <= r.bottom) : cy >= r.top && cy <= r.bottom
  ));
}
const mixParagraphs = computed(() => {
  const paragraphs = reflowParagraphs.value;
  const gutter = findGutter(reflowLines)?.x ?? null;
  const bodyFont = bodyFontOf(paragraphs);
  const subs = signatureBlock(paragraphs);
  return paragraphs
    .map((paragraph, i) => ({ paragraph, i }))
    .filter(({ paragraph, i }) => !insideFigure(paragraph, i, figureRects.value) && !isJunkLine(paragraph.text))
    .map(({ paragraph, i }) => {
      const text = paragraph.text.replace(/\s+/g, " ").trim();
      return {
        i,
        text,
        translatable: text.length >= MIN_CHARS && !looksChinese(text),
        hlevel: headingLevel(text, paragraph.font, bodyFont),
        sub: subs.has(i),
        column: Math.max(0, columnOf(paragraph.lines[0], gutter)),
        top: paragraph.top,
      };
    });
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
const pendingParagraphs = computed(() => paneItems.value.flatMap((entry) =>
  entry.kind === "p" && entry.para.translatable && !zhByParagraph.value.has(entry.para.i) ? [entry.para] : [],
));

/** The heading printed above the sentence in reading order, so a saved reading can say which section it came from. */
function sectionOf(sentence: string): string {
  const key = sentence.replace(/\s+/g, " ").trim().slice(0, 40).toLowerCase();
  if (!key) return "";
  const items = paneItems.value;
  const at = items.findIndex((entry) => entry.kind === "p" && entry.para.text.toLowerCase().includes(key));
  for (let i = at - 1; i >= 0; i--) {
    const entry = items[i];
    if (entry.kind === "p" && entry.para.hlevel > 0) return entry.para.text;
  }
  return "";
}

/** A figure/table region clipped out of the rendered page canvas. */
interface PaneFigure {
  key: string;
  kind: FigureRegion["kind"];
  src: string;
  top: number;
  column: number;
}
const paneFigures = ref<PaneFigure[]>([]);

function renderPaneFigures() {
  const canvas = canvasRef.value;
  const natural = naturalSize.value;
  const paragraphs = reflowParagraphs.value;
  const rects: MediaBounds[] = [];
  const out: PaneFigure[] = [];
  if (canvas?.width && natural.width && paragraphs.length) {
    const gutter = findGutter(reflowLines)?.x ?? null;
    const regions = figureRegions(paragraphs, { gutterX: gutter, pageBottom: natural.height - 8 })
      .sort((a, b) => Number(b.kind === "table") - Number(a.kind === "table"));
    const k = canvas.width / natural.width;
    for (const region of regions) {
      // A generous figure band must stop before a table already extracted
      // from the same column, even when they are close together.
      const top = region.kind === "figure" ? rects.reduce((y, table) =>
        table.kind === "table" && table.bottom < region.bottom
          && table.left < region.right && table.right > region.left ? Math.max(y, table.bottom) : y,
      region.top) : region.top;
      let clip = null;
      try {
        clip = clipCanvasRegion(canvas, { ...region, top }, k);
      } catch (e) {
        trace(`figure crop failed: ${String(e)}`);
      }
      if (clip) {
        rects.push({ ...clip.rect, kind: region.kind, caption: region.caption });
        const caption = paragraphs[region.caption];
        const column = columnOf(caption.lines[0], gutter);
        out.push({
          key: `${region.kind}-${region.caption}`,
          kind: region.kind,
          src: clip.src,
          top: clip.rect.top,
          column: column === -1 ? 0 : column,
        });
      }
    }
  }
  figureRects.value = rects;
  paneFigures.value = out;
}

/** Render one page-space rect as a PNG trimmed to its ink; a blank band
 * (e.g. a table caption with nothing below) returns null and is dropped. */
function clipCanvasRegion(canvas: HTMLCanvasElement, region: FigureRegion, k: number): { src: string; rect: InkBounds } | null {
  const horizontalPadding = region.kind === "table" ? 2 : 0;
  const sx = Math.max(0, Math.floor((region.left - horizontalPadding) * k));
  const sy = Math.max(0, Math.floor(region.top * k));
  const sw = Math.min(canvas.width - sx, Math.ceil((region.right + horizontalPadding) * k) - sx);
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
  const tableRows = region.kind === "table" ? ruledTableRows(image, k) : null;
  if (region.kind === "table" && !tableRows) return null;
  const px = image.data;
  let minX = sw;
  let minY = sh;
  let maxX = -1;
  let maxY = -1;
  const rowInk: boolean[] = [];
  const step = tableRows ? 1 : 2;
  for (let y = tableRows?.top ?? 0; y <= (tableRows?.bottom ?? sh - 1); y += step) {
    let inked = false;
    for (let x = 0; x < sw; x += step) {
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
  if (tableRows) {
    minY = tableRows.top;
    maxY = tableRows.bottom;
  }
  const verticalPadding = tableRows ? 3 : 8;
  minX = Math.max(0, minX - 8);
  minY = Math.max(0, minY - verticalPadding);
  maxX = Math.min(sw - 1, maxX + 8);
  maxY = Math.min(sh - 1, maxY + verticalPadding);
  const crop = document.createElement("canvas");
  crop.width = maxX - minX + 1;
  crop.height = maxY - minY + 1;
  crop.getContext("2d")?.drawImage(band, minX, minY, crop.width, crop.height, 0, 0, crop.width, crop.height);
  return {
    src: crop.toDataURL("image/png"),
    rect: {
      left: (sx + minX) / k,
      right: (sx + maxX) / k,
      top: (sy + minY) / k,
      bottom: (sy + maxY) / k,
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
let activeRenderTask: pdfjsLib.RenderTask | null = null;
let activeTextLayer: pdfjsLib.TextLayer | null = null;
const textSel = ref<{
  text: string;
  left: number;
  top: number;
  flipped: boolean;
  rect: { x: number; y: number; width: number; height: number };
  /** Selection box in page-local CSS pixels, used to anchor the margin leader. */
  box: Box;
  /** The page scale the box was measured at, so it survives a re-fit. */
  scale: number;
} | null>(null);
/** The filed highlight whose card is open: it keeps its own colour, no mark. */
const openedHighlight = ref<Highlight | null>(null);
/** The colour the next passage is filed under; the reader keeps their nib. */
const pickColor = ref<HighlightColor>(lastHighlightColor());
watch(pickColor, (color) => rememberHighlightColor(color));
const canvasWrapRef = ref<HTMLDivElement | null>(null);
const mixPaneRef = ref<HTMLDivElement | null>(null);
const wrapSize = ref({ width: 0, height: 0 });
/** Viewport of the page at scale 1 (CSS px), remembered to recompute the fit. */
const naturalSize = ref({ width: 0, height: 0 });

const numPages = ref(0);
const loading = ref(true);
const error = ref("");
const pageReady = ref(false);

let doc: pdfjsLib.PDFDocumentProxy | null = null;
let loadingTask: ReturnType<typeof pdfjsLib.getDocument> | null = null;
let renderToken = 0;
let refitQueued = false;
let canvasPainted = false;
/** The scale the current canvas was rendered at, to detect a changed fit. */
let lastBaseScale = 0;
/** The same scale, reactive: anchors measured earlier are carried to it. */
const pageScale = ref(0);
let resolvedSection: Section | null = null;

const selectedHeading = computed(() =>
  pageReady.value && props.sectionTarget ? findPaperHeading(reflowParagraphs.value, props.sectionTarget) : null,
);
const headingMark = computed(() => {
  const line = selectedHeading.value?.line;
  const { width, height } = naturalSize.value;
  if (!line || !width || !height) return;
  return {
    left: `${line.left / width * 100}%`,
    top: `${Math.max(0, line.top - line.font) / height * 100}%`,
    width: `${(line.right - line.left) / width * 100}%`,
    height: `${(line.font + 2) / height * 100}%`,
  };
});

/** Width of the translation pane in px (null = the CSS default 40%). The
 * splitter persists the value so the chosen split survives restarts. */
const PANE_KEY = "matrixstudy.pdf-pane-width";
const PANE_MIN = 300;
const SOURCE_MIN = 64;
const paneWidth = ref<number | null>(null);
const paneDragging = ref(false);
/** Shared flag raised by Divider while any pane divider is under drag. When
 *  injected (App provides it) the re-fit holds off for the whole drag so the
 *  canvas + text layer are not rebuilt on every pointer move — that rebuild
 *  is what flashes as if the page text got selected. Standalone renders
 *  (tests) fall back to a local false. */
const paneDragActive = inject<Ref<boolean>>(PANE_DRAGGING_KEY, ref(false));
const sourceCollapsed = ref(false);
const sourceHidden = computed(() => translated.value && sourceCollapsed.value);
let cancelPaneDrag: (() => void) | null = null;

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
  const body = bodyRef.value;
  if (!body || e.button !== 0 || paneDragging.value) return;
  e.preventDefault();
  paneDragging.value = true;
  window.getSelection()?.removeAllRanges();
  // Same selection suppression the outer dividers use: sweeping the pointer
  // across the source text layer must not flash a text selection. Class + 
  // !important is the only form WebKit honours (plain inline user-select on
  // <body> keeps selecting across panes — verified in the WebKit harness).
  document.documentElement.classList.add("pane-dragging");
  document.body.style.cursor = "col-resize";
  const initialWidth = paneWidth.value;
  const initiallyCollapsed = sourceCollapsed.value;
  const bodyLeft = body.getBoundingClientRect().left;
  const bodyWidth = body.clientWidth;
  const GAP = 10;
  const minPane = Math.min(PANE_MIN, bodyWidth * 0.65);
  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== e.pointerId) return;
    // Kill any selection WebKit forms mid-drag (see the outer divider).
    window.getSelection()?.removeAllRanges();
    const sourceWidth = ev.clientX - bodyLeft;
    sourceCollapsed.value = sourceWidth <= SOURCE_MIN;
    if (!sourceCollapsed.value) {
      paneWidth.value = Math.round(Math.max(minPane, bodyWidth - sourceWidth - GAP));
    }
  };
  const finish = async () => {
    paneDragging.value = false;
    document.documentElement.classList.remove("pane-dragging");
    document.body.style.cursor = "";
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", onCancel);
    cancelPaneDrag = null;
    await nextTick();
    if (!bodyRef.value) return;
    measureWrap();
    queueRefit();
  };
  const up = (ev: PointerEvent) => {
    if (ev.pointerId !== e.pointerId) return;
    if (sourceCollapsed.value) paneWidth.value = initialWidth;
    else applyPaneWidth(paneWidth.value);
    void finish();
  };
  const cancel = () => {
    sourceCollapsed.value = initiallyCollapsed;
    paneWidth.value = initialWidth;
    void finish();
  };
  const onCancel = (ev: PointerEvent) => {
    if (ev.pointerId === e.pointerId) cancel();
  };
  cancelPaneDrag = cancel;
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", onCancel);
}

function resetPaneWidth() {
  sourceCollapsed.value = false;
  applyPaneWidth(null);
}

/** Re-fit the page when the wrap width changed by ≥ 8px; observer and drag-end
 * share this so resize bursts collapse into one trailing re-render. */
function queueRefit() {
  if (paneDragging.value || paneDragActive.value || sourceHidden.value || props.scale !== undefined || !naturalSize.value.width || !numPages.value || wrapSize.value.width < MIN_BOX_WIDTH) return;
  const next = fitScale(wrapSize.value, naturalSize.value, props.fit ?? "width");
  if (Math.abs(next - lastBaseScale) * naturalSize.value.width >= 8 && !refitQueued) {
    refitQueued = true;
    const token = renderToken;
    requestAnimationFrame(() => {
      refitQueued = false;
      if (token === renderToken && pageReady.value && !sourceHidden.value) void renderPage(props.page);
    });
  }
}

function releaseDocument() {
  const task = loadingTask;
  loadingTask = null;
  doc = null;
  void task?.destroy?.().catch((e) => trace(`PDF cleanup failed: ${String(e)}`));
}

async function loadDoc() {
  loading.value = true;
  error.value = "";
  const initialRender = renderToken;
  let task: typeof loadingTask = null;
  try {
    task = loadingTask = pdfjsLib.getDocument({ url: props.src, wasmUrl: WASM_URL });
    const loaded = await task.promise;
    if (task !== loadingTask) return;
    doc = loaded;
    numPages.value = loaded.numPages;
    // The first paint must wait for a stable layout: the mix pane, tabs and
    // fonts all settle right after mount, and rendering before that bakes in
    // a wrong wrap width (a second render then fixes it seconds later).
    await nextTick();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    if (task === loadingTask && initialRender === renderToken) await renderPage(props.page);
  } catch (e) {
    if (task !== loadingTask) return;
    error.value = e instanceof Error ? e.message : String(e);
    reportError("pdf", `loadDoc failed: ${error.value}`, e instanceof Error ? e.stack : undefined);
    loading.value = false;
  }
}

async function translatePage() {
  if (!translated.value || !pageReady.value || translationStatus.value === "loading") return;
  const pending = pendingParagraphs.value;
  if (!pending.length) return;
  const myToken = ++translateRun;
  translationStatus.value = "loading";
  const showLine = (index: number, text: string) => {
    const paragraph = pending[index];
    if (myToken === translateRun && paragraph && text.trim()) {
      zhByParagraph.value.set(paragraph.i, text);
    }
  };
  try {
    const result = await translateDocument(pending.map((paragraph) => paragraph.text), ({ index, text }) => showLine(index, text));
    result.forEach((text, i) => {
      if (text) showLine(i, text);
    });
  } catch (e) {
    trace(`pdf translate failed: ${e instanceof Error ? e.message : String(e)}`);
  } finally {
    if (myToken === translateRun) translationStatus.value = "done";
  }
}

// A transparent text layer sits on top of the canvas so the user can select
// sentences with the mouse; pdf.js positions absolutely-placed spans.
async function renderTextLayer(pdfPage: pdfjsLib.PDFPageProxy, scale: number, token: number) {
  const el = textLayerRef.value;
  if (!el) return;
  const viewport = pdfPage.getViewport({ scale });
  const textContent = await pdfPage.getTextContent();
  if (token !== renderToken) return;
  el.innerHTML = "";
  const layer = new pdfjsLib.TextLayer({
    textContentSource: textContent,
    container: el,
    viewport,
  });
  activeTextLayer = layer;
  try {
    await layer.render();
  } finally {
    if (activeTextLayer === layer) activeTextLayer = null;
  }
  if (token !== renderToken || pageReady.value) return;
  const rawItems = textContent.items as PageTextItem[];
  positionedText = positionPageText(rawItems, naturalSize.value.height);
  pageText.value = rawItems
    .map((item) => `${item.str ?? ""}${item.hasEOL ? "\n" : " "}`)
    .join("")
    .replace(/\s+/g, " ");
  trace(`text layer page ${pdfPage.pageNumber}: ${rawItems.length} spans, ${el.childElementCount} nodes`);
  reflowLines = groupLines(positionedText);
  reflowParagraphs.value = groupParagraphs(reflowLines);
}

type PageTextItem = { str?: string; hasEOL?: boolean; transform?: number[]; width?: number };

function positionPageText(items: PageTextItem[], pageHeight: number) {
  return items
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
      return { str: item.str ?? "", x: tx[4], y: pageHeight - tx[5], w: item.width ?? 0, h: size };
    })
    .filter((item): item is PositionedText => item !== null);
}

watch(
  () => [props.sectionTarget, props.page, pageReady.value] as const,
  async ([target, pageNumber, ready], _, onCleanup) => {
    if (!target || !ready || !doc) return;
    const found = selectedHeading.value;
    if (found) {
      const wrap = canvasWrapRef.value;
      if (wrap && !sourceHidden.value) {
        const y = Math.max(0, found.line.top - found.line.font);
        wrap.scrollTop = Math.max(0, (pageRef.value?.offsetTop ?? 0) + y * lastBaseScale - 12);
        measurePage();
      }
      const mix = mixPaneRef.value;
      const block = mix?.querySelector(`[data-heading-paragraph="${found.index}"]`);
      if (mix && block) mix.scrollTop += block.getBoundingClientRect().top - mix.getBoundingClientRect().top - 24;
      return;
    }

    // Older imported papers can have a section indexed on the adjacent page.
    // Check nearby text without painting extra pages or translating their text.
    if (target.pdfPage !== pageNumber || resolvedSection === target || target.title.endsWith("…")) return;
    const pdf = doc;
    let cancelled = false;
    onCleanup(() => { cancelled = true; });
    const nearby = [pageNumber + 1, pageNumber - 1].filter((n) => n >= 1 && n <= pdf.numPages);
    const matches = await Promise.allSettled(nearby.map(async (n) => {
      const pdfPage = await pdf.getPage(n);
      const { items } = await pdfPage.getTextContent();
      const { height } = pdfPage.getViewport({ scale: 1 });
      const paragraphs = groupParagraphs(groupLines(positionPageText(items as PageTextItem[], height)));
      return findPaperHeading(paragraphs, target) ? n : null;
    }));
    if (cancelled || doc !== pdf || props.sectionTarget !== target) return;
    const match = matches.find((result) => result.status === "fulfilled" && result.value !== null);
    if (match?.status === "fulfilled" && match.value !== null) {
      resolvedSection = target;
      emit("section-page", match.value);
    }
  },
  { flush: "post" },
);

/** The filed highlight under a click, if any (the topmost drawn one wins). */
function highlightAt(event: MouseEvent): Highlight | null {
  const el = textLayerRef.value;
  const list = props.highlights ?? [];
  if (!el || !list.length) return null;
  const layerRect = el.getBoundingClientRect();
  const w = layerRect.width || 1;
  const h = layerRect.height || 1;
  const x = (event.clientX - layerRect.left) / w;
  const y = (event.clientY - layerRect.top) / h;
  for (let i = list.length - 1; i >= 0; i--) {
    const r = list[i].rect;
    if (x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height) return list[i];
  }
  return null;
}

/** A click on a filed highlight opens its card beside the page. */
function openHighlight(highlight: Highlight) {
  const el = textLayerRef.value;
  if (!el) return;
  const layerRect = el.getBoundingClientRect();
  const w = layerRect.width || 1;
  const h = layerRect.height || 1;
  openedHighlight.value = highlight;
  textSel.value = {
    text: highlight.text,
    left: 0,
    top: 0,
    flipped: false,
    rect: highlight.rect,
    box: {
      left: highlight.rect.x * w,
      top: highlight.rect.y * h,
      width: highlight.rect.width * w,
      height: highlight.rect.height * h,
    },
    scale: pageScale.value,
  };
  textSelPage.value = props.page;
  actionsVisible.value = false;
  noteOpen.value = true;
  emit("highlightOpen", highlight);
}

function onTextMouseUp(event?: Event) {
  const el = textLayerRef.value;
  const sel = window.getSelection();
  if (!el || !sel || sel.isCollapsed || sel.rangeCount === 0) {
    actionsVisible.value = false;
    // A click on a filed highlight opens its card (question, answer, note,
    // colour) instead of just folding everything away.
    if (event instanceof MouseEvent) {
      const hit = highlightAt(event);
      if (hit) {
        openHighlight(hit);
        return;
      }
    }
    openedHighlight.value = null;
    // A pinned note keeps its own anchor; a live one has nothing left to hold
    // once the browser selection is gone.
    if (!pinned.value) {
      textSel.value = null;
    }
    // Wherever the click lands, the card folds back into the strip: the
    // reader has moved on from reading it.
    noteOpen.value = false;
    return;
  }
  openedHighlight.value = null;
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
  const below = rect.bottom - layerRect.top + POPOVER_HEIGHT;
  // Near the bottom of the page the bar would be clipped: put it above instead.
  const flipped = below > layerRect.height;
  const layerW = layerRect.width || 1;
  const layerH = layerRect.height || 1;
  textSel.value = {
    text: text.slice(0, 800),
    // Kept inside the page: the popover is wider than a button row and would
    // otherwise hang off the right edge of a narrow page.
    left: Math.max(0, Math.min(rect.left - layerRect.left, layerW - POPOVER_WIDTH)),
    top: flipped
      ? Math.max(0, rect.top - layerRect.top - POPOVER_HEIGHT - 4)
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
    scale: lastBaseScale,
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

/** ✕ on the selection bar: drop the pick, and the note that hung on it. */
function clearTextSelection() {
  pinned.value = null;
  openedHighlight.value = null;
  textSel.value = null;
  noteOpen.value = false;
  actionsVisible.value = false;
}

// The popover under a picked passage. Translation and explanation are comments
// in the margin strip (Word-style), never buttons here; what it offers is a
// question for the chat, a note, and the colour both are filed under.
const POPOVER_WIDTH = 440;
const POPOVER_HEIGHT = 80;

function onPopoverAsk(payload: { question: string; color: HighlightColor }) {
  const sel = textSel.value;
  if (!sel) return;
  emit("ask", { text: sel.text, rect: sel.rect, ...payload });
  dismissSelection();
}

function onPopoverNote(payload: { note: string; color: HighlightColor }) {
  const sel = textSel.value;
  if (!sel) return;
  emit("note", { text: sel.text, rect: sel.rect, ...payload });
  dismissSelection();
}

// 精读 is answered in its own tab, which hides the page: the anchor is kept so
// the strip still marks the sentence when the reader comes back.
function openReading() {
  const sel = textSel.value;
  if (!sel) return;
  emit("reading", { text: sel.text });
  actionsVisible.value = false;
  window.getSelection()?.removeAllRanges();
}

/** The passage is filed: its popover and mark go with the browser selection. */
function dismissSelection() {
  openedHighlight.value = null;
  textSel.value = null;
  textSelPage.value = null;
  actionsVisible.value = false;
  window.getSelection()?.removeAllRanges();
}

const pageWidth = computed(() => parseFloat(pageStyle.value.width || "0") || 0);

const bodyRef = ref<HTMLDivElement | null>(null);
const pageRef = ref<HTMLElement | null>(null);
const railRef = ref<HTMLElement | null>(null);

/**
 * The comment rail is a column beside the scroller (Word's 标记区), so its
 * anchors live in pdf-body pixels as seen right now — the scroll offset is
 * already applied by getBoundingClientRect and nothing has to track it.
 */
const bodySize = ref({ width: 0, height: 0 });
const pageScreen = ref({ left: 0, top: 0 });
/** Left edge of the rail inside pdf-body; where the leader ends. */
const railLeft = ref(0);
/** Outer width of the scroller, to park the folded rail beside the source page. */
const wrapOuterWidth = ref(0);

const DOCK_MARGIN = 12;
/** Collapsed rail: a strip with a pin mark and a dot. Open: the card column. */
const STRIP_HEIGHT = 72;

type NoteSource = { status: "idle" | "loading" | "ready" | "error"; translation: string; explanation: string };

/** A pinned note keeps its wording and anchor even after the selection goes away. */
const pinned = ref<{
  page: number;
  box: Box;
  /** The page scale `box` was measured at. */
  scale: number;
  note: NoteSource;
  text?: string;
} | null>(null);

const isPinned = computed(() => !!pinned.value);
const selectionOnThisPage = computed(() => textSelPage.value === props.page);
const liveNote = computed<NoteSource | null>(() =>
  props.annotation && selectionOnThisPage.value ? props.annotation : null,
);
const noteSource = computed<NoteSource>(() => {
  if (pinned.value && pinned.value.page === props.page) return pinned.value.note;
  return liveNote.value ?? { status: "idle", translation: "", explanation: "" };
});
/** The anchor in the page pixels of now: a re-fit (rail opening, window resize)
 * must not leave the strip pointing beside its sentence. */
const activeBox = computed<Box | null>(() => {
  if (pinned.value && pinned.value.page === props.page) return scaleBox(pinned.value.box, pinned.value.scale, pageScale.value);
  if (!selectionOnThisPage.value || !textSel.value) return null;
  return scaleBox(textSel.value.box, textSel.value.scale, pageScale.value);
});
const noteVisible = computed(() => !!activeBox.value && noteSource.value.status !== "idle");

const dockedRef = ref<HTMLDivElement | null>(null);
/**
 * The note lives in the rail as a narrow strip until the reader opens it.
 * Closed, the rail is a slim column; open, it is card-wide and the page
 * re-fits into the narrower scroller, so the text is never covered.
 */
const noteOpen = ref(false);

function toggleNote() {
  noteOpen.value = !noteOpen.value;
  // Opening the comment is a change of focus, as in Word: the selection bar
  // (追问 / 精读 / 高亮) steps aside while the card is being read.
  if (noteOpen.value) actionsVisible.value = false;
}

/**
 * Collapsed, the rail is an overlay on the scroller's right edge: picking a
 * sentence must not change the page's width and re-render it. Open, it is a
 * real column (the CSS does that) and the page re-fits beside it.
 */
const railStyle = computed(() => {
  if (noteOpen.value) return {};
  // With the translation pane open the rail belongs beside the source page,
  // not at the far right of the translation.
  const inset = props.translated ? bodySize.value.width - wrapOuterWidth.value : 0;
  return { right: `${Math.max(0, inset)}px` };
});

/** The picked passage painted while it is being decided: the colour on the
 *  popover is what the page shows, not the browser's blue selection. */
const pendingBox = computed<Box | null>(() => {
  if (openedHighlight.value || pinned.value) return null;
  if (!selectionOnThisPage.value || !textSel.value) return null;
  return activeBox.value;
});

/** Persistent blue mark for a pinned note or a filed highlight; a live pick is
 *  painted by `pendingBox` in the colour it is about to be filed under. */
const markBox = computed(() => {
  if (!noteVisible.value || pendingBox.value || openedHighlight.value) return null;
  return activeBox.value;
});

/** Height of the open card, measured so it can be clamped inside the rail. */
const noteHeight = ref(0);
let noteObserver: ResizeObserver | null = null;
watch(dockedRef, (el) => {
  noteObserver?.disconnect();
  noteObserver = null;
  if (!el) return;
  noteObserver = new ResizeObserver(() => {
    // Same drag ping-pong as the wrap observer: the rail resizes every frame
    // while a divider is dragged; the drag-end refit re-measures once.
    if (paneDragging.value || paneDragActive.value) return;
    noteHeight.value = el.offsetHeight;
  });
  noteObserver.observe(el);
  noteHeight.value = el.offsetHeight;
});
onBeforeUnmount(() => noteObserver?.disconnect());

/**
 * Vertical position inside pdf-body, shared by the strip and the card. The
 * strip is centred on the sentence; the card hangs from just above it, the
 * way a Word balloon does, and is kept inside the visible rail height.
 */
function anchorTop(height: number, centre: boolean, floor = DOCK_MARGIN) {
  const box = activeBox.value;
  if (!box) return floor;
  const anchorY = pageScreen.value.top + box.top + box.height / 2;
  const minTop = floor;
  const maxTop = Math.max(minTop, bodySize.value.height - height - DOCK_MARGIN);
  const wanted = centre ? anchorY - height / 2 : anchorY - 20;
  return Math.min(Math.max(minTop, wanted), maxTop);
}

const stripStyle = computed(() => ({ top: `${anchorTop(STRIP_HEIGHT, true)}px` }));

/** Header height of the open rail; the card never slides under it. */
const RAIL_HEAD = 30;
const stackStyle = computed(() => {
  const height = noteHeight.value || 160;
  const top = anchorTop(height, false, RAIL_HEAD + 6);
  return { top: `${top}px`, maxHeight: `calc(100% - ${top + DOCK_MARGIN}px)` };
});

/** Point on the page where the leader starts (pdf-body coordinates). */
const anchorPoint = computed(() => {
  const box = activeBox.value;
  if (!box || !noteOpen.value) return null;
  return {
    x: pageScreen.value.left + Math.min(box.left + box.width, pageWidth.value - 2),
    y: pageScreen.value.top + box.top + box.height / 2,
  };
});

/** Elbow polyline from the highlight to the card docked in the rail. */
const leaderPath = computed(() => {
  const anchor = anchorPoint.value;
  if (!anchor) return "";
  // A sentence scrolled out of view has nothing to point at.
  if (anchor.y < 0 || anchor.y > bodySize.value.height) return "";
  const endX = (railLeft.value || bodySize.value.width) + 6;
  const elbowX = Math.max(anchor.x, endX - 14);
  const endY = anchorTop(noteHeight.value || 160, false, RAIL_HEAD + 6) + 20;
  return `M ${anchor.x.toFixed(1)} ${anchor.y.toFixed(1)} L ${elbowX.toFixed(1)} ${anchor.y.toFixed(1)} L ${elbowX.toFixed(1)} ${endY.toFixed(1)} L ${endX.toFixed(1)} ${endY.toFixed(1)}`;
});
const leaderBox = computed(() => ({ width: Math.max(bodySize.value.width, 0), height: Math.max(bodySize.value.height, 0) }));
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
  pinned.value = {
    page: props.page,
    box: { ...box },
    scale: pageScale.value,
    note: { ...note },
    text: textSel.value?.text ?? props.annotationText ?? "",
  };
}

function unpinNote() {
  pinned.value = null;
  // Without the pin there is nothing to keep open once the selection is gone.
  if (!textSel.value) noteOpen.value = false;
}

function closeNote() {
  pinned.value = null;
  openedHighlight.value = null;
  textSel.value = null;
  noteOpen.value = false;
  actionsVisible.value = false;
}

/** Keep the leader anchored while the user scrolls or the columns resize. */
function measurePage() {
  const wrap = canvasWrapRef.value;
  const page = pageRef.value;
  const body = bodyRef.value;
  if (!wrap || !body) return;
  bodySize.value = { width: body.clientWidth, height: body.clientHeight };
  const bodyRect = body.getBoundingClientRect();
  railLeft.value = railRef.value ? railRef.value.getBoundingClientRect().left - bodyRect.left : bodyRect.width;
  wrapOuterWidth.value = wrap.offsetWidth;
  if (!page) return;
  const pageRect = page.getBoundingClientRect();
  // pdf-body coordinates: the rail sits beside the scroller, so the scroll
  // offset is already in the page's screen position and needs no bookkeeping.
  pageScreen.value = { left: pageRect.left - bodyRect.left, top: pageRect.top - bodyRect.top };
}

async function renderPage(pageNum: number) {
  if (!doc || !canvasRef.value) return;
  if (pageNum < 1 || pageNum > numPages.value) return;

  const myToken = ++renderToken;
  loading.value = !pageReady.value;
  error.value = "";
  const previousRender = activeRenderTask;
  previousRender?.cancel();
  activeTextLayer?.cancel();
  try {
    const pdfPage = await doc.getPage(pageNum);
    // PDF.js retains ownership of its canvas until the cancelled task settles.
    await previousRender?.promise.catch(() => undefined);
    if (myToken !== renderToken) return;

    const wrap = canvasWrapRef.value;
    const scrollInPage = pageReady.value && lastBaseScale ? (wrap?.scrollTop ?? 0) / lastBaseScale : 0;
    const dpr = window.devicePixelRatio || 1;
    const unscaled = pdfPage.getViewport({ scale: 1 });
    naturalSize.value = { width: unscaled.width, height: unscaled.height };
    // Measure the scroll box now instead of trusting the cached value: the fit
    // toggle and the ResizeObserver can race, and a stale box makes the page
    // wider than the column — cut off on both sides and unreachable by scroll.
    measureWrap();
    const baseScale = props.scale ?? fitScale(wrapSize.value, naturalSize.value, props.fit ?? "width");
    lastBaseScale = baseScale;
    pageScale.value = baseScale;
    const viewport = pdfPage.getViewport({ scale: baseScale * dpr });
    const canvas = canvasRef.value;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    canvasPainted = false;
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
    await nextTick();
    if (myToken !== renderToken) return;
    if (wrap) wrap.scrollTop = scrollInPage * baseScale;
    await renderTextLayer(pdfPage, baseScale, myToken);
    if (myToken !== renderToken) return;
    measurePage();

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

    if (myToken !== renderToken) return;
    canvasPainted = true;
    pageReady.value = true;
    if (translated.value) {
      // The finished canvas distinguishes figure labels from body text.
      renderPaneFigures();
      if (translationStatus.value === "idle") void translatePage();
    }
    queueRefit();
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
  if (on) sourceCollapsed.value = false;
  else select.cancel();
});

watch(sourceHidden, (hidden) => {
  if (hidden) select.cancel();
  measureWrap();
  queueRefit();
}, { flush: "post" });

watch(
  () => props.page,
  () => {
    actionsVisible.value = false;
    noteOpen.value = false;
  },
);

// A fresh selection is a new sentence: its note starts closed, as a strip.
watch(
  () => textSel.value?.text,
  () => {
    // An opened filed highlight keeps its card open; a fresh pick starts as a strip.
    if (!pinned.value && !openedHighlight.value) noteOpen.value = false;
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
    // During a divider drag every pointermove resizes this box; re-measuring
    // here writes layout refs → inline styles → another layout → another
    // notification: a per-frame ping-pong that shakes the page (measured:
    // thousands of "ResizeObserver loop" errors in one drag). The drag-end
    // watch below does one trailing measurement + refit instead.
    if (paneDragging.value || paneDragActive.value) return;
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

// When a divider drag ends the wrap width has usually changed a lot, but no
// ResizeObserver event fires on pointerup (the size settled mid-drag while
// re-fits were held off). One trailing refit here repaints the page at the
// new column width exactly once.
watch(paneDragActive, (now, was) => {
  if (was && !now) {
    measureWrap();
    measurePage();
    queueRefit();
  }
});
watch(
  () => [props.src, props.page] as const,
  ([src, page], [previousSrc]) => {
    pageReady.value = false;
    canvasPainted = false;
    positionedText = [];
    pageText.value = "";
    reflowLines = [];
    reflowParagraphs.value = [];
    figureRects.value = [];
    paneFigures.value = [];
    zhByParagraph.value.clear();
    translationStatus.value = "idle";
    translateRun += 1;
    if (mixPaneRef.value) mixPaneRef.value.scrollTop = 0;
    if (canvasWrapRef.value) canvasWrapRef.value.scrollTop = 0;

    if (src === previousSrc) {
      void renderPage(page);
      return;
    }

    renderToken += 1;
    activeRenderTask?.cancel();
    activeTextLayer?.cancel();
    pinned.value = null;
    textSel.value = null;
    textSelPage.value = null;
    noteOpen.value = false;
    actionsVisible.value = false;
    numPages.value = 0;
    releaseDocument();
    void loadDoc();
  },
);
watch(translated, (on) => {
  if (!on) cancelPaneDrag?.();
  if (on && canvasPainted) {
    renderPaneFigures();
    if (translationStatus.value === "idle") void translatePage();
  }
});
watch(
  () => [props.fit, props.scale],
  () => {
    if (numPages.value) void renderPage(props.page);
  },
);
onBeforeUnmount(() => {
  wrapObserver?.disconnect();
  cancelPaneDrag?.();
  translateRun++;
  renderToken++;
  activeRenderTask?.cancel();
  activeTextLayer?.cancel();
  releaseDocument();
});
</script>

<template>
  <div class="pdf-viewer">
    <div ref="bodyRef" class="pdf-body" :class="{ 'with-translation': translated, 'source-hidden': sourceHidden }">
      
      <div v-show="!sourceHidden" ref="canvasWrapRef" class="canvas-wrap" @scroll="measurePage">
        <div ref="pageRef" class="page" :class="{ picking: !!pendingBox }" :style="pageStyle">
          <canvas ref="canvasRef" />
          <div v-if="headingMark" class="paper-heading-mark" :style="headingMark" aria-hidden="true" />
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
            v-if="pendingBox"
            class="hl pending"
            :class="`hl-${pickColor}`"
            data-role="pending-highlight"
            :style="{
              left: `${pendingBox.left}px`,
              top: `${pendingBox.top}px`,
              width: `${pendingBox.width}px`,
              height: `${pendingBox.height}px`,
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
          <SelectionPopover
            v-if="textSel && actionsVisible"
            v-model:color="pickColor"
            :paper="paper"
            :style="{ left: `${textSel.left}px`, top: `${textSel.top}px` }"
            @ask="onPopoverAsk"
            @note="onPopoverNote"
            @reading="openReading"
            @clear="clearTextSelection"
          />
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
          :title="sourceHidden ? '向右拖动显示原文' : '拖至左边缘收起原文 · 双击恢复默认宽度'"
          data-test="pane-split"
          @pointerdown="startPaneDrag"
          @dblclick="resetPaneWidth"
        />
        <div
          v-if="translated"
          ref="mixPaneRef"
          class="mix-pane"
          data-test="mix-pane"
          :style="paneWidth ? { width: paneWidth + 'px' } : undefined"
        >
          <button v-if="sourceHidden" type="button" class="source-restore" @click="sourceCollapsed = false">
            显示原文
          </button>
          <div v-if="pageReady && !paneItems.length" class="mix-status" role="status">
            这一页没有可提取的文字。
          </div>
          <div v-else-if="pendingParagraphs.length && translationStatus !== 'idle'" class="mix-status">
            <span role="status">
              {{ translationStatus === "loading" ? "正在逐段翻译…" : `有 ${pendingParagraphs.length} 段尚未译出。` }}
            </span>
            <button
              v-if="translationStatus === 'done'"
              type="button"
              data-action="retry-pdf-translation"
              @click="translatePage"
            >重试</button>
          </div>
          <template v-for="entry in paneItems" :key="entry.kind === 'p' ? entry.para.i : entry.fig.key">
            <div
              v-if="entry.kind === 'p'"
              class="mix-block"
              :class="{ 'selected-heading': selectedHeading?.index === entry.para.i }"
              :data-heading-paragraph="entry.para.i"
            >
              <p v-if="entry.para.hlevel === 3" class="mix-h0">{{ entry.para.text }}</p>
              <p v-else-if="entry.para.sub" class="mix-sub">{{ entry.para.text }}</p>
              <p v-else-if="entry.para.hlevel === 1" class="mix-h1">{{ entry.para.text }}</p>
              <p v-else-if="entry.para.hlevel === 2" class="mix-h2">{{ entry.para.text }}</p>
              <p v-else class="mix-src">{{ entry.para.text }}</p>
              <p v-if="zhByParagraph.has(entry.para.i)" class="mix-zh" lang="zh-CN" :data-para="entry.para.i">
                {{ zhByParagraph.get(entry.para.i) }}
              </p>
            </div>
            <figure v-else class="mix-fig">
              <img :src="entry.fig.src" :alt="entry.fig.kind === 'table' ? '原文表格' : ''" data-test="pane-fig-img" />
            </figure>
          </template>
        </div>
        <div v-if="loading" class="overlay">加载中…</div>
        <div v-if="error" class="overlay error">{{ error }}</div>

      <!-- Word 式批注区：页面右侧独立的一栏。折叠时是一条细边条，展开时页面
           变窄重新适配，卡片永远不压住正文。 -->
      <aside
        v-if="noteVisible && !sourceHidden"
        ref="railRef"
        class="note-rail"
        :class="{ open: noteOpen }"
        :style="railStyle"
        data-role="note-rail"
      >
        <div v-if="noteOpen" class="note-rail-head">
          <span>批注</span>
          <button
            type="button"
            class="fold"
            data-action="collapse-note"
            title="折叠到侧边"
            @mousedown.prevent
            @click="toggleNote"
          >收起 ›</button>
        </div>
        <button
          v-if="!noteOpen"
          type="button"
          class="note-strip"
          :style="stripStyle"
          data-role="note-strip"
          :aria-expanded="false"
          :title="noteSource.status === 'loading' ? '正在翻译…' : '点击展开批注'"
          @click="toggleNote"
        >
          <!-- 钉 / 译 / · : pin mark, what this is, and a live dot while loading -->
          <span class="strip-pin" v-if="isPinned">钉</span>
          <span class="strip-label">译</span>
          <span class="strip-status" :class="{ busy: noteSource.status === 'loading' }"></span>
        </button>
        <div
          v-else
          ref="dockedRef"
          class="docked-note"
          :style="stackStyle"
          data-role="docked-note"
        >
          <MarginNote
            :status="noteSource.status"
            :translation="noteSource.translation"
            :explanation="noteSource.explanation"
            :pinned="isPinned"
            :note="props.note ?? ''"
            :text="props.annotationText ?? ''"
            :question="openedHighlight ? props.question ?? '' : ''"
            :answer="openedHighlight ? props.answer ?? '' : ''"
            :answering="openedHighlight ? !!props.answering : false"
            :color="openedHighlight ? props.highlightColor ?? null : null"
            @color="emit('color', $event)"
            @save="saveNote"
            @pin="pinNote"
            @unpin="unpinNote"
            @close="closeNote"
          />
        </div>
      </aside>
      <div
        v-if="noteVisible && !sourceHidden && noteOpen"
        class="annotation-layer"
        data-role="annotation-layer"
      >
        <svg
          class="leader-overlay"
          :width="leaderBox.width"
          :height="leaderBox.height"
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
          <circle v-if="anchorPoint && leaderPath" :cx="anchorPoint.x" :cy="anchorPoint.y" r="3" fill="var(--accent)" />
        </svg>
      </div>
    </div>
  </div>
</template>

<style scoped>
.pdf-viewer {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--bg-elev);
}
.toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  background: var(--panel);
  color: var(--fg);
}
.toolbar button {
  background: var(--bg-elev);
  color: var(--fg);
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
  color: var(--warning);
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
  /* Always reserve the vertical scrollbar. With `overflow: auto` a classic
     scrollbar appearing/disappearing changes clientWidth by its width, the
     fit recomputes for the new width, the page height crosses the viewport
     edge again and the scrollbar toggles forever (a visible shaking strip
     next to the page). A permanently present scrollbar keeps the fit width
     stable; overlay scrollbars cost no width so they are unaffected. */
  overflow-x: auto;
  overflow-y: scroll;
  display: block;
  padding: 12px;
  box-sizing: border-box;
}
.with-translation .canvas-wrap {
  min-width: 64px;
}
canvas {
  box-shadow: 0 2px 12px rgba(0, 0, 0, 0.4);
  background: white;
}
.page {
  position: relative;
  margin: 0 auto;
}
.paper-heading-mark {
  position: absolute;
  z-index: 1;
  pointer-events: none;
  border-radius: 3px;
  background: rgba(106, 166, 255, 0.32);
  mix-blend-mode: multiply;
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
.hl-red {
  background: rgba(242, 109, 109, 0.4);
}
.hl-orange {
  background: rgba(247, 178, 103, 0.45);
}
.hl-purple {
  background: rgba(168, 112, 224, 0.4);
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
  flex: 0 1 auto;
  min-width: min(300px, 65%);
  overflow-y: auto;
  border-left: 1px solid var(--line);
  background: var(--panel);
  color: var(--fg);
  padding: 14px 18px 24px;
  font-family: "PingFang SC", "Hiragino Sans GB", "Songti SC", "Noto Serif CJK SC", serif;
}
.source-hidden .mix-pane {
  flex: 1;
}
.mix-pane p {
  margin: 0;
}
.mix-block.selected-heading {
  border-inline-start: 2px solid #6aa6ff;
  margin-inline-start: -8px;
  padding-inline-start: 6px;
}
.mix-status {
  display: flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 6px 10px;
  margin-bottom: 14px;
  color: var(--fg-dim);
  font: 12px/1.5 system-ui, sans-serif;
}
.mix-status button,
.source-restore {
  padding: 2px 8px;
  border: 1px solid var(--line);
  border-radius: 4px;
  background: var(--bg-elev);
  color: var(--fg);
  cursor: pointer;
}
.mix-status button:hover,
.source-restore:hover {
  background: var(--bg-hover);
}
.source-restore {
  display: block;
  position: sticky;
  top: 0;
  z-index: 1;
  margin: 0 0 12px;
  padding: 4px 10px;
  font-size: 12px;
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
  color: var(--fg-dim);
  font-family: ui-serif, Georgia, "Times New Roman", serif;
  font-size: 13.5px;
  line-height: 1.7;
  margin: 0 0 14px !important;
  text-align: justify;
}
.mix-src:has(+ .mix-zh) {
  margin-bottom: 3px !important;
}
.mix-zh {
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
/* A picked passage is painted by .hl.pending in the colour on the popover:
   the browser's blue selection would sit on top of it. */
.page.picking .textLayer ::selection {
  background: transparent;
}
.pdf-body {
  position: relative;
  flex: 1;
  min-height: 0;
  display: flex;
}
/* Word's 标记区: a real column beside the scroller. Collapsed it is a slim
   strip; open it is card-wide and the scroller gives up the width, so the page
   re-fits and the card never lies over the text. */
.note-rail {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  width: 32px;
  overflow: hidden;
  pointer-events: none;
}
.note-rail.open {
  position: relative;
  flex: 0 0 auto;
  width: clamp(220px, 30%, 300px);
  border-left: 1px solid var(--line);
  background: var(--bg-elev);
  pointer-events: auto;
}
.note-rail-head {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  height: 30px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 6px 0 10px;
  border-bottom: 1px solid var(--line);
  font-size: 11px;
  letter-spacing: 0.04em;
  color: var(--fg-dim);
}
.note-rail-head .fold {
  background: transparent;
  border: 1px solid transparent;
  border-radius: 4px;
  padding: 1px 6px;
  font-size: 11px;
  color: var(--fg-dim);
  cursor: pointer;
}
.note-rail-head .fold:hover {
  border-color: var(--line);
  color: var(--fg);
}
.annotation-layer {
  position: absolute;
  inset: 0;
  pointer-events: none;
  z-index: 6;
}
.leader-overlay {
  position: absolute;
  left: 0;
  top: 0;
  overflow: visible;
  pointer-events: none;
}
.docked-note {
  position: absolute;
  left: 8px;
  right: 8px;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  pointer-events: auto;
}
.docked-note :deep(.margin-note) {
  flex: 1 1 auto;
  min-height: 0;
  max-height: none;
  box-shadow: none;
}
.note-strip {
  position: absolute;
  left: 3px;
  width: 26px;
  background: var(--bg-elev);
  padding: 8px 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  background: var(--bg-elev);
  border: 1px solid var(--accent);
  border-radius: 6px;
  color: var(--accent);
  cursor: pointer;
  font-size: 13px;
  line-height: 1;
  pointer-events: auto;
}
.note-strip:hover {
  background: var(--accent-soft);
}
.note-strip .strip-pin {
  font-size: 11px;
  opacity: 0.8;
}
.note-strip .strip-status {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--accent);
  opacity: 0.45;
}
.note-strip .strip-status.busy {
  opacity: 1;
  animation: strip-pulse 1.1s ease-in-out infinite;
}
@keyframes strip-pulse {
  0%,
  100% {
    opacity: 0.35;
  }
  50% {
    opacity: 1;
  }
}
.sel-mark {
  position: absolute;
  z-index: 3;
  background: rgba(106, 166, 255, 0.32);
  border-radius: 2px;
  pointer-events: none;
  mix-blend-mode: multiply;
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
  background: var(--bg-elev);
  color: var(--fg);
  border: 1px solid #6a6f78;
  border-radius: 4px;
  padding: 3px 10px;
  cursor: pointer;
  font-size: 12px;
}
.select-confirm-bar button.primary {
  background: var(--accent);
  color: var(--on-accent);
  border-color: var(--accent);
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
