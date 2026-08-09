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

pdfjsLib.GlobalWorkerOptions.workerSrc = workerUrl;

const WASM_URL = `${import.meta.env.BASE_URL}pdfjs-wasm/`;

const props = defineProps<{
  src: string;
  page: number;
  scale?: number;
  selectionMode?: boolean;
}>();
const emit = defineEmits<{
  (e: "update:page", page: number): void;
  (e: "select", rect: Rect): void;
  (e: "selectCancel"): void;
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

onMounted(loadDoc);
watch(() => props.src, loadDoc);
watch(
  () => props.page,
  (p) => renderPage(p),
);

onBeforeUnmount(() => {
  const d = doc as unknown as { destroy?: () => void } | null;
  d?.destroy?.();
});
</script>

<template>
  <div class="pdf-viewer">
    <div class="canvas-wrap">
      <canvas ref="canvasRef" />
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
.select-layer {
  position: absolute;
  inset: 12px;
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