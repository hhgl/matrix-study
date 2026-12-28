<script setup lang="ts">
// Vertical multi-page PDF viewer for downloaded NotebookLM artifacts (slide
// decks / comics). Unlike PdfViewer (the course reader with text layers,
// annotations and linkage), this only rasterises every page to a canvas,
// with a simple zoom control.

import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import * as pdfjsLib from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";

pdfjsLib.GlobalWorkerOptions.workerSrc = workerUrl;

const WASM_URL = `${import.meta.env.BASE_URL}pdfjs-wasm/`;

const props = defineProps<{ src: string }>();

const host = ref<HTMLElement>();
const loading = ref(true);
const error = ref("");
const pageCount = ref(0);
const zoom = ref(1);
let task: ReturnType<typeof pdfjsLib.getDocument> | null = null;
let token = 0;

async function render(): Promise<void> {
  const current = ++token;
  loading.value = true;
  error.value = "";
  const oldTask = task;
  task = null;
  if (oldTask) await oldTask.destroy().catch(() => {});
  const el = host.value;
  if (!el) {
    loading.value = false;
    return;
  }
  el.replaceChildren();
  pageCount.value = 0;
  try {
    const currentTask = pdfjsLib.getDocument({ url: props.src, wasmUrl: WASM_URL });
    task = currentTask;
    const loaded = await currentTask.promise;
    if (current !== token) {
      await currentTask.destroy().catch(() => {});
      return;
    }
    pageCount.value = loaded.numPages;
    const dpr = window.devicePixelRatio || 1;
    const available = Math.max(320, (el.clientWidth || 900) - 28);
    for (let index = 1; index <= loaded.numPages; index++) {
      if (current !== token) return;
      const page = await loaded.getPage(index);
      const base = page.getViewport({ scale: 1 });
      const cssScale = (available / base.width) * zoom.value;
      const viewport = page.getViewport({ scale: cssScale * dpr });
      const canvas = document.createElement("canvas");
      canvas.className = "pdf-pages__canvas";
      canvas.dataset.role = "pdf-page";
      canvas.width = Math.floor(viewport.width);
      canvas.height = Math.floor(viewport.height);
      canvas.style.width = `${Math.floor(viewport.width / dpr)}px`;
      canvas.style.height = `${Math.floor(viewport.height / dpr)}px`;
      const ctx = canvas.getContext("2d");
      if (!ctx) throw new Error("无法创建 PDF 画布");
      el.appendChild(canvas);
      await page.render({ canvasContext: ctx, viewport, canvas }).promise;
      page.cleanup();
    }
  } catch (cause) {
    if (current === token) error.value = `无法显示 PDF：${String(cause)}`;
  } finally {
    if (current === token) loading.value = false;
  }
}

function stepZoom(delta: number): void {
  zoom.value = Math.min(3, Math.max(0.5, Math.round((zoom.value + delta) * 10) / 10));
  void render();
}

onMounted(() => void render());
watch(() => props.src, () => void render());
onBeforeUnmount(() => {
  token++;
  const oldTask = task;
  task = null;
  void oldTask?.destroy().catch(() => {});
});
</script>

<template>
  <div class="pdf-pages" data-role="pdf-pages">
    <div class="pdf-pages__bar">
      <span class="pdf-pages__count">{{ pageCount ? `${pageCount} 页` : loading ? "正在读取 PDF…" : "" }}</span>
      <span class="pdf-pages__zoom">
        <button type="button" data-role="pdf-zoom-out" aria-label="缩小" :disabled="loading || zoom <= 0.5"
          @click="stepZoom(-0.1)">−</button>
        <span class="pdf-pages__percent">{{ Math.round(zoom * 100) }}%</span>
        <button type="button" data-role="pdf-zoom-in" aria-label="放大" :disabled="loading || zoom >= 3"
          @click="stepZoom(0.1)">+</button>
      </span>
    </div>
    <p v-if="error" class="pdf-pages__error" role="alert" data-role="pdf-error">{{ error }}</p>
    <div ref="host" class="pdf-pages__host" :class="{ 'is-loading': loading }" />
  </div>
</template>

<style scoped>
.pdf-pages {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  min-height: 0;
  height: 100%;
}
.pdf-pages__bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 16px;
  border-bottom: 1px solid var(--line);
  font-size: 12px;
  color: var(--fg-dim, var(--muted));
  flex: none;
}
.pdf-pages__zoom { display: inline-flex; align-items: center; gap: 6px; }
.pdf-pages__zoom button {
  width: 24px;
  height: 24px;
  line-height: 1;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--panel);
  color: var(--fg);
  cursor: pointer;
}
.pdf-pages__zoom button:disabled { opacity: 0.45; cursor: default; }
.pdf-pages__percent { min-width: 38px; text-align: center; }
.pdf-pages__error { margin: 12px 16px 0; color: #b42318; font-size: 13px; }
.pdf-pages__host {
  flex: 1;
  min-height: 0;
  overflow: auto;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
  padding: 14px;
  background: var(--bg-elev, #f3f2ee);
}
.pdf-pages__host.is-loading { opacity: 0.6; }
.pdf-pages__host :deep(canvas) {
  display: block;
  max-width: 100%;
  height: auto !important;
  background: #fff;
  box-shadow: 0 2px 10px rgb(0 0 0 / 12%);
  border-radius: 2px;
}
</style>
