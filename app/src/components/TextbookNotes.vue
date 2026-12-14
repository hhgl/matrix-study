<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { Crepe } from "@milkdown/crepe";
import { editorViewCtx, parserCtx } from "@milkdown/kit/core";
import "@milkdown/crepe/theme/common/style.css";
import "@milkdown/crepe/theme/frame.css";
import "katex/dist/katex.min.css";

const props = defineProps<{ courseId: string; canCapture: boolean; canCaptureVideo: boolean; videoError?: string }>();
const emit = defineEmits<{ capture: []; "capture-video": []; "cite-page": []; "cite-video": []; "open-reference": [reference: string] }>();
const editorRoot = ref<HTMLElement>();
const notesPanel = ref<HTMLElement>();
const saveStatus = ref("");
let editor: Crepe | undefined;
let disposed = false;
let savedMarkdown = "";
const ready = ref(false);
const error = ref("");
const handwriting = ref(false);
const canvas = ref<HTMLCanvasElement>();
let stroke: { id: number; x: number; y: number } | undefined;

function draw(event: PointerEvent, start = false) {
  const surface = canvas.value;
  if (!surface || (start ? event.button !== 0 : stroke?.id !== event.pointerId)) return;
  const context = surface.getContext("2d");
  if (!context) return;
  const bounds = surface.getBoundingClientRect();
  const x = (event.clientX - bounds.left) * surface.width / bounds.width;
  const y = (event.clientY - bounds.top) * surface.height / bounds.height;
  if (start) surface.setPointerCapture(event.pointerId);
  context.strokeStyle = "#20242a";
  context.lineWidth = 3;
  context.lineCap = "round";
  context.beginPath();
  context.moveTo(start ? x - 0.1 : stroke!.x, start ? y : stroke!.y);
  context.lineTo(x, y);
  context.stroke();
  stroke = { id: event.pointerId, x, y };
}

function insertHandwriting() {
  if (!canvas.value) return;
  appendMarkdown(`![手写草图](${canvas.value.toDataURL("image/png")})`);
  handwriting.value = false;
}
const db = new Promise<IDBDatabase>((resolve, reject) => {
  const request = indexedDB.open("matrixstudy-textbook-notes", 1);
  request.onupgradeneeded = () => request.result.createObjectStore("notes");
  request.onsuccess = () => resolve(request.result);
  request.onerror = () => reject(request.error);
});

onMounted(async () => {
  window.addEventListener("keydown", onSaveShortcut);
  try {
    const database = await db;
    const markdown = await new Promise<string>((resolve, reject) => {
      const request = database.transaction("notes").objectStore("notes").get(props.courseId);
      request.onsuccess = () => resolve(request.result ?? "");
      request.onerror = () => reject(request.error);
    });
    if (disposed || !editorRoot.value) return;
    const instance = new Crepe({
      root: editorRoot.value,
      defaultValue: markdown,
      features: { [Crepe.Feature.Latex]: true },
      featureConfigs: {
        [Crepe.Feature.Latex]: { katexOptions: { trust: false } },
        [Crepe.Feature.ImageBlock]: {
          onUpload: file => new Promise((resolve, reject) => {
            const reader = new FileReader();
            reader.onload = () => resolve(String(reader.result));
            reader.onerror = () => reject(reader.error);
            reader.readAsDataURL(file);
          }),
        },
      },
    });
    await instance.create();
    if (disposed) {
      await instance.destroy();
      return;
    }
    editor = instance;
    editorRoot.value.querySelector(".ProseMirror")?.setAttribute("aria-label", "教材笔记 Markdown 编辑器");
    savedMarkdown = instance.getMarkdown();
    instance.on(listener => listener.markdownUpdated(() => flush()));
    ready.value = true;
  } catch {
    error.value = "无法打开本地笔记编辑器。";
  }
});

onBeforeUnmount(() => {
  disposed = true;
  window.removeEventListener("keydown", onSaveShortcut);
  flush();
  void editor?.destroy();
  editor = undefined;
});

function flush() {
  if (!editor) return;
  const markdown = editor.getMarkdown();
  if (markdown === savedMarkdown) return;
  saveStatus.value = "";
  savedMarkdown = markdown;
  void save(markdown);
}

function onSaveShortcut(event: KeyboardEvent) {
  if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey
    || event.key.toLowerCase() !== "s" || !ready.value || !notesPanel.value?.getClientRects().length) return;
  event.preventDefault();
  if (!event.repeat) void saveNow();
}

async function saveNow() {
  if (!editor) return;
  const markdown = editor.getMarkdown();
  savedMarkdown = markdown;
  saveStatus.value = "正在保存…";
  const success = await save(markdown);
  if (editor?.getMarkdown() === markdown) saveStatus.value = success ? "笔记已保存" : "";
}

async function save(value: string) {
  try {
    const database = await db;
    await new Promise<void>((resolve, reject) => {
      const transaction = database.transaction("notes", "readwrite");
      transaction.oncomplete = () => resolve();
      transaction.onabort = () => reject(transaction.error);
      transaction.objectStore("notes").put(value, props.courseId);
    });
    error.value = "";
    return true;
  } catch {
    error.value = "笔记保存失败，请重新保存。";
    return false;
  }
}

function appendMarkdown(markdown: string) {
  editor?.editor.action(ctx => {
    const view = ctx.get(editorViewCtx);
    const content = ctx.get(parserCtx)(markdown);
    if (!content) return;
    view.dispatch(view.state.tr.insert(view.state.doc.content.size, content.content));
  });
  flush();
}

function appendScreenshot(base64: string, page: number, reference: string) {
  appendMarkdown(`![教材第 ${page} 页截图](data:image/png;base64,${base64})\n\n${reference}`);
}

function openReference(event: MouseEvent) {
  const target = event.target;
  if (!(target instanceof Element)) return;
  const href = target.closest("a")?.getAttribute("href");
  if (!href?.startsWith("#matrixstudy-")) return;
  event.preventDefault();
  event.stopPropagation();
  emit("open-reference", href);
}

defineExpose({ ready, appendScreenshot, appendMarkdown });
</script>

<template>
  <section ref="notesPanel" class="textbook-notes" aria-label="手写笔记">
    <div class="note-tools">
      <button type="button" :disabled="!ready" title="保存笔记（⌘S / Ctrl+S）"
        aria-keyshortcuts="Meta+S Control+S" @click="saveNow">保存笔记</button>
      <span role="status">{{ saveStatus }}</span>
      <button type="button" :disabled="!canCapture || !ready" @click="$emit('capture')">框选教材截图</button>
      <button type="button" :disabled="!ready" :aria-expanded="handwriting" @click="handwriting = !handwriting">手写绘图</button>
      <button type="button" :disabled="!canCaptureVideo || !ready" @click="$emit('capture-video')">插入视频截图</button>
      <button type="button" :disabled="!canCapture || !ready" @click="$emit('cite-page')">引用教材页</button>
      <button type="button" :disabled="!canCaptureVideo || !ready" @click="$emit('cite-video')">引用视频时刻</button>
      <details class="math-help">
        <summary>公式语法</summary>
        <p>行内公式用 <code>$...$</code>。独立公式将 <code>$$</code> 放在公式前后各一行。</p>
      </details>
    </div>
    <p v-if="error || videoError" role="alert">{{ error || videoError }}</p>
    <div class="note-document">
      <div v-if="handwriting" class="ink-pad">
        <canvas ref="canvas" width="1000" height="400" aria-label="手写画板"
          @pointerdown="draw($event, true)" @pointermove="draw($event)" @lostpointercapture="stroke = undefined" />
        <button type="button" @click="insertHandwriting">插入手写草图</button>
        <button type="button" @click="handwriting = false">取消</button>
      </div>
      <div ref="editorRoot" @click.capture="openReference" />
    </div>
  </section>
</template>

<style scoped>
.textbook-notes { flex: 1; min-height: 0; overflow: auto; background: var(--panel); }
.note-tools { padding: 8px 12px; display: flex; flex-wrap: wrap; align-items: center; gap: 10px; border-bottom: 1px solid var(--border); }
.note-tools span { color: var(--muted); }
.note-document { max-width: 880px; margin: auto; padding: 20px; line-height: 1.6; overflow-wrap: anywhere; }
.ink-pad { margin-bottom: 16px; }
.ink-pad canvas { display: block; width: 100%; background: white; outline: 1px solid var(--border); touch-action: none; }
.note-document :deep(.milkdown) {
  --crepe-color-background: var(--panel);
  --crepe-color-surface: var(--bg-elev);
  --crepe-color-on-background: var(--text);
  --crepe-color-on-surface: var(--text);
  --crepe-color-primary: var(--accent);
  --crepe-color-outline: var(--border);
}
.note-document :deep(.ProseMirror) { min-height: 220px; padding: 16px 24px; }
.note-document :deep(img) { background: white; max-width: 100%; height: auto; }

.note-document :deep(.ProseMirror) { counter-reset: note-h2 note-h3 note-h4 note-h5 note-h6; }
.note-document :deep(.ProseMirror > h2) { counter-increment: note-h2; counter-reset: note-h3 note-h4 note-h5 note-h6; }
.note-document :deep(.ProseMirror > h3) { counter-increment: note-h3; counter-reset: note-h4 note-h5 note-h6; }
.note-document :deep(.ProseMirror > h4) { counter-increment: note-h4; counter-reset: note-h5 note-h6; }
.note-document :deep(.ProseMirror > h5) { counter-increment: note-h5; counter-reset: note-h6; }
.note-document :deep(.ProseMirror > h6) { counter-increment: note-h6; }
.note-document :deep(.ProseMirror > h2::before) { content: counter(note-h2) " "; }
.note-document :deep(.ProseMirror > h3::before) { content: counter(note-h2) "." counter(note-h3) " "; }
.note-document :deep(.ProseMirror > h4::before) { content: counter(note-h2) "." counter(note-h3) "." counter(note-h4) " "; }
.note-document :deep(.ProseMirror > h5::before) { content: counter(note-h2) "." counter(note-h3) "." counter(note-h4) "." counter(note-h5) " "; }
.note-document :deep(.ProseMirror > h6::before) { content: counter(note-h2) "." counter(note-h3) "." counter(note-h4) "." counter(note-h5) "." counter(note-h6) " "; }
.math-help summary { cursor: pointer; }
.math-help p { margin: 4px 0; }
.note-document :deep(.katex-display) { overflow-x: auto; }
</style>
