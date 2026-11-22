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

import { ref, watch, onMounted, onBeforeUnmount, computed } from "vue";
import * as pdfjsLib from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { reportError, trace } from "../lib/frontendLog";
import { createBoxSelectState } from "./PdfViewer.select";
import type { Rect } from "../lib/pdfCoords";
import type { Highlight } from "../api";
import MarginNote from "./MarginNote.vue";

pdfjsLib.GlobalWorkerOptions.workerSrc = workerUrl;

const WASM_URL = `${import.meta.env.BASE_URL}pdfjs-wasm/`;

const props = defineProps<{
  src: string;
  page: number;
  scale?: number;
  selectionMode?: boolean;
  highlights?: Highlight[];
  /** Margin annotation (translation + explanation) for the current selection. */
  annotation?: { status: "idle" | "loading" | "ready" | "error"; translation: string; explanation: string };
}>();
const emit = defineEmits<{
  (e: "update:page", page: number): void;
  (e: "select", rect: Rect): void;
  (e: "selectCancel"): void;
  (e: "textAction", payload: { action: "explain" | "translate" | "ask"; text: string }): void;
  (e: "textSelect", payload: { text: string; flipped: boolean }): void;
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
defineExpose({
  getCanvas: () => canvasRef.value,
  goPrev,
  goNext,
  getNumPages: () => numPages.value,
});

const canvasRef = ref<HTMLCanvasElement | null>(null);
const textLayerRef = ref<HTMLDivElement | null>(null);
const pageStyle = ref<Record<string, string>>({ width: "0px", height: "0px" });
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
const numPages = ref(0);
const loading = ref(true);
const error = ref("");

let doc: pdfjsLib.PDFDocumentProxy | null = null;
let renderToken = 0;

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
  const items = (textContent as { items?: unknown[] }).items?.length ?? 0;
  trace(`text layer page ${pdfPage.pageNumber}: ${items} spans, ${el.childElementCount} nodes`);
}

function onTextMouseUp() {
  const el = textLayerRef.value;
  const sel = window.getSelection();
  if (!el || !sel || sel.isCollapsed || sel.rangeCount === 0) {
    textSel.value = null;
    return;
  }
  const text = sel.toString().replace(/\s+/g, " ").trim();
  if (text.length < 2) {
    textSel.value = null;
    return;
  }
  const range = sel.getRangeAt(0);
  if (!el.contains(range.commonAncestorContainer)) {
    textSel.value = null;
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
  if (coverage <= 0.5) {
    // Let the parent kick off the automatic translation next to the selection.
    emit("textSelect", { text: textSel.value.text, flipped });
  }
}

function saveHighlightFromSelection() {
  const sel = textSel.value;
  if (!sel) return;
  emit("highlight", { text: sel.text, rect: sel.rect });
  textSel.value = null;
  window.getSelection()?.removeAllRanges();
}

function textAction(action: "explain" | "translate" | "ask") {
  const sel = textSel.value;
  if (!sel) return;
  emit("textAction", { action, text: sel.text });
  textSel.value = null;
  window.getSelection()?.removeAllRanges();
}

const pageWidth = computed(() => parseFloat(pageStyle.value.width || "0") || 0);
const pageHeight = computed(() => parseFloat(pageStyle.value.height || "0") || 0);
const MARGIN_CARD_WIDTH = 280;
const MARGIN_GAP = 14;

/** Space between the page right edge and the pane edge. */
const marginSpace = computed(() => wrapSize.value.width - pageWidth.value - 24);

/** True when the pane is wide enough to put the note in the blank margin. */
const marginMode = computed(
  () =>
    marginSpace.value >= 180 &&
    !!textSel.value &&
    !!props.annotation &&
    props.annotation.status !== "idle",
);

/** Card box in page-local coordinates (to the right of the page). */
const marginCardStyle = computed(() => {
  const sel = textSel.value;
  if (!sel) return {};
  const width = Math.min(MARGIN_CARD_WIDTH, Math.max(180, marginSpace.value - MARGIN_GAP));
  const top = Math.min(Math.max(0, sel.box.top - 20), Math.max(0, pageHeight.value - 160));
  return {
    left: `${pageWidth.value + MARGIN_GAP}px`,
    top: `${top}px`,
    width: `${width}px`,
  };
});

/** Elbow leader line from the selection to the margin card (page-local). */
const leaderPath = computed(() => {
  const sel = textSel.value;
  if (!sel || !marginMode.value) return "";
  const startX = Math.min(sel.box.left + sel.box.width, pageWidth.value - 2) + 2;
  const startY = sel.box.top + sel.box.height / 2;
  const cardLeft = pageWidth.value + MARGIN_GAP;
  const cardTop = parseFloat(String(marginCardStyle.value.top)) || 0;
  const endX = cardLeft;
  const endY = cardTop + 14;
  const elbowX = pageWidth.value + 6;
  return `M ${startX} ${startY} L ${elbowX} ${startY} L ${elbowX} ${endY} L ${endX} ${endY}`;
});

/** Fallback position (narrow pane): float the note beside the selection. */
const floatingCardStyle = computed(() => {
  const sel = textSel.value;
  if (!sel) return {};
  const top = sel.flipped ? Math.max(0, sel.top - 170) : sel.top + 34;
  return { left: `${sel.left}px`, top: `${top}px` };
});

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
    const baseScale = props.scale ?? 1.2;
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
    if (myToken !== renderToken) return;

    const renderTask = pdfPage.render({ canvasContext: ctx, viewport, canvas });
    await renderTask.promise;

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

let wrapObserver: ResizeObserver | null = null;

function measureWrap() {
  const el = canvasWrapRef.value;
  if (!el) return;
  wrapSize.value = { width: el.clientWidth, height: el.clientHeight };
}

onMounted(() => {
  void loadDoc();
  wrapObserver = new ResizeObserver(measureWrap);
  if (canvasWrapRef.value) wrapObserver.observe(canvasWrapRef.value);
  measureWrap();
});
watch(() => props.src, loadDoc);
watch(
  () => props.page,
  (p) => renderPage(p),
);

onBeforeUnmount(() => {
  wrapObserver?.disconnect();
  const d = doc as unknown as { destroy?: () => void } | null;
  d?.destroy?.();
});
</script>

<template>
  <div class="pdf-viewer">
    <div ref="canvasWrapRef" class="canvas-wrap">
      <div class="page" :style="pageStyle">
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
          class="text-layer"
          data-test="text-layer"
          @mouseup="onTextMouseUp"
          @keyup="onTextMouseUp"
        />
        <div
          v-if="textSel"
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
          v-if="textSel && annotation && annotation.status !== 'idle' && !marginMode"
          class="translation-anchor"
          :style="floatingCardStyle"
        >
          <MarginNote
            :status="annotation.status"
            :translation="annotation.translation"
            :explanation="annotation.explanation"
            @close="textSel = null"
          />
        </div>
        <svg
          v-if="marginMode && textSel"
          class="leader-layer"
          :width="pageWidth"
          :height="pageHeight"
          data-role="annotation-leader"
        >
          <defs>
            <marker id="leader-arrow" markerWidth="8" markerHeight="8" refX="7" refY="3" orient="auto">
              <path d="M0,0 L7,3 L0,6 Z" fill="var(--accent)" />
            </marker>
          </defs>
          <path
            :d="leaderPath"
            fill="none"
            stroke="var(--accent)"
            stroke-width="1.4"
            marker-end="url(#leader-arrow)"
          />
          <circle
            :cx="Math.min(textSel.box.left + textSel.box.width, pageWidth - 2) + 2"
            :cy="textSel.box.top + textSel.box.height / 2"
            r="3"
            fill="var(--accent)"
          />
        </svg>
        <div v-if="marginMode" class="margin-anchor" :style="marginCardStyle">
          <MarginNote
            :status="annotation!.status"
            :translation="annotation!.translation"
            :explanation="annotation!.explanation"
            @close="textSel = null"
          />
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
        <div
          v-if="overlayStyle"
          class="select-rect"
          data-test="select-rect"
          :style="overlayStyle"
        />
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
          <button
            data-action="confirm-select"
            class="primary"
            @click.stop="confirmSelection"
          >确认截图</button>
          <button
            data-action="cancel-select"
            @click.stop="cancelSelection"
          >取消</button>
        </div>
        </div>
      </div>
      <div v-if="loading" class="overlay">加载中…</div>
      <div v-if="error" class="overlay error">{{ error }}</div>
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
.canvas-wrap {
  position: relative;
  flex: 1;
  overflow: auto;
  display: flex;
  justify-content: center;
  padding: 12px;
}
canvas {
  box-shadow: 0 2px 12px rgba(0, 0, 0, 0.4);
  background: white;
}
.page {
  position: relative;
  align-self: center;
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
.text-layer {
  position: absolute;
  inset: 0;
  overflow: hidden;
  line-height: 1;
  z-index: 2;
  opacity: 1;
}
.text-layer :deep(span),
.text-layer :deep(br) {
  color: transparent;
  position: absolute;
  white-space: pre;
  transform-origin: 0 0;
  cursor: text;
  font-size: calc(var(--total-scale-factor) * var(--font-height, 1px));
}
.text-layer :deep(.endOfContent) {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  width: 1px;
  user-select: none;
}
.text-layer ::selection {
  background: rgba(106, 166, 255, 0.45);
}
.leader-layer {
  position: absolute;
  left: 0;
  top: 0;
  overflow: visible;
  pointer-events: none;
  z-index: 5;
}
.margin-anchor {
  position: absolute;
  z-index: 6;
}
.translation-anchor {
  position: absolute;
  z-index: 4;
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