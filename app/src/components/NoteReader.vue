<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import type { StudioArtifactKind } from "../api";
import { hideImageMarkers, renderMarkdown, renderMathText } from "../lib/renderMarkdown";
import { extractHtmlDocument, isCompleteHtmlDocument, KIND_ICONS, KIND_LABELS, looksLikeHtmlDocument } from "../lib/studio";
import FlashcardView from "./FlashcardView.vue";
import MindMapView from "./MindMapView.vue";
import PdfPages from "./PdfPages.vue";
import QuizView from "./QuizView.vue";

interface ReaderMedia {
  type: "pdf" | "image" | "audio" | "video";
  src: string;
}

/// NotebookLM-style reading view for saved notes and Studio artifacts: markdown
/// goes through the shared chat kernel, while mind maps / flashcards / quizzes
/// and generated HTML slide decks get dedicated viewers. Pure presentation —
/// the parent owns the data.
const props = withDefaults(
  defineProps<{
    title: string;
    meta?: string;
    markdown: string;
    /** "markdown" for saved notes and reports; artifact kinds switch viewers. */
    kind?: StudioArtifactKind | "markdown";
    /** Whether the "打开专题" jump is meaningful (artifacts may have no notebook). */
    showTopic?: boolean;
    /** Whether the viewer should offer deleting the artifact. */
    deletable?: boolean;
    /** Render inside a pane (the Studio column) instead of as a modal overlay. */
    inline?: boolean;
    /** Expanded to cover the whole window (CSS fullscreen from the parent). */
    fullscreen?: boolean;
    /** Whether "AI 修订" (rewrite one section) is offered (markdown artifacts). */
    revisable?: boolean;
    /** Downloaded NotebookLM artifact rendered as media instead of markdown. */
    media?: ReaderMedia | null;
    /** Override the header label (e.g. "交互式报告", "闪卡"). */
    label?: string;
  }>(),
  { kind: "markdown", showTopic: true, deletable: false, inline: false, fullscreen: false, revisable: false, media: null },
);
const emit = defineEmits<{
  close: [];
  "open-topic": [];
  delete: [];
  "toggle-fullscreen": [];
  revise: [payload: { instruction: string; section: string }];
}>();

const html = computed(() => renderMarkdown(hideImageMarkers(props.markdown)));
const mediaMode = computed(() => Boolean(props.media));
const pdfMode = computed(() => props.media?.type === "pdf");
const htmlMode = computed(() => !mediaMode.value && (props.kind === "html" || looksLikeHtmlDocument(props.markdown)));
const htmlDocument = computed(() => extractHtmlDocument(props.markdown));
const isWide = computed(() => htmlMode.value || pdfMode.value || props.kind === "mindmap");
const htmlIncomplete = computed(() => htmlMode.value && !isCompleteHtmlDocument(props.markdown));
const kindIcon = computed(() => {
  if (props.media) {
    if (props.media.type === "pdf") return "📊";
    if (props.media.type === "image") return "🖼️";
    if (props.media.type === "audio") return "🎧";
    return "🎬";
  }
  if (props.kind === "markdown") return "📝";
  return KIND_ICONS[props.kind] ?? "📝";
});
const kindLabel = computed(() => {
  if (props.label) return props.label;
  if (props.kind === "markdown") return "笔记";
  return KIND_LABELS[props.kind] ?? props.kind;
});

interface TocItem {
  text: string;
  index: number;
}

/// Outline from level-2/3 ATX headings, skipping fenced code blocks —
/// cheap parse over the raw markdown, anchors resolved by heading index.
const outline = computed<TocItem[]>(() => {
  const items: TocItem[] = [];
  let fenced = false;
  if (props.kind !== "markdown" && props.kind !== "report") return items;
  for (const line of props.markdown.split(/\r?\n/)) {
    if (/^\s*(?:```|~~~)/.test(line)) {
      fenced = !fenced;
      continue;
    }
    if (fenced) continue;
    const match = /^(#{2,3})\s+(.+?)\s*#*\s*$/.exec(line);
    if (match) {
      items.push({ text: match[2].replace(/[*`]/g, "").trim(), index: items.length });
    }
  }
  return items;
});

const bodyEl = ref<HTMLElement>();

function scrollTo(item: TocItem): void {
  const headings = bodyEl.value?.querySelectorAll("h2, h3");
  headings?.[item.index]?.scrollIntoView?.({ behavior: "smooth", block: "start" });
}

function onKey(event: KeyboardEvent): void {
  if (event.key === "Escape") emit("close");
}

function onBackdrop(): void {
  if (!props.inline) emit("close");
}

onMounted(() => window.addEventListener("keydown", onKey));
onBeforeUnmount(() => window.removeEventListener("keydown", onKey));
/// AI 修订：指令 + 可选小节标题；空指令不发事件。
const reviseOpen = ref(false);
const reviseInstruction = ref("");
const reviseSection = ref("");

function toggleRevise(): void {
  reviseOpen.value = !reviseOpen.value;
  if (reviseOpen.value) {
    reviseInstruction.value = "";
    reviseSection.value = "";
  }
}

function submitRevise(): void {
  const instruction = reviseInstruction.value.trim();
  if (!instruction) return;
  emit("revise", { instruction, section: reviseSection.value.trim() });
  reviseOpen.value = false;
}

</script>

<template>
  <div :class="inline ? ['reader-inline', { 'reader-fullscreen': fullscreen }] : 'reader-overlay'" data-role="note-reader" @click.self="onBackdrop">
    <section class="reader-panel" :class="{ 'reader-panel--wide': isWide, 'reader-panel--inline': inline }"
      :role="inline ? 'region' : 'dialog'" :aria-modal="inline ? undefined : 'true'" :aria-label="title">
      <header class="reader-head">
        <div class="reader-head-text">
          <h2><span class="reader-kind-icon" data-role="reader-kind-icon" :title="kindLabel"
            aria-hidden="true">{{ kindIcon }}</span><span v-html="renderMathText(title)" /></h2>
          <p v-if="meta" class="reader-meta">{{ meta }}</p>
        </div>
        <div class="reader-head-actions">
          <button v-if="showTopic" type="button" data-action="open-topic" @click="emit('open-topic')">打开专题</button>
          <button v-if="revisable && !reviseOpen" type="button" data-action="revise-artifact"
            @click="toggleRevise">AI 修订</button>
          <button v-if="deletable" type="button" data-action="delete-artifact" @click="emit('delete')">删除</button>
          <button v-if="inline" type="button" data-action="toggle-fullscreen"
            @click="emit('toggle-fullscreen')">{{ fullscreen ? "退出全屏" : "全屏" }}</button>
          <button type="button" data-action="close-reader" @click="emit('close')">关闭</button>
        </div>
      </header>
      <form v-if="reviseOpen" class="revise-form" data-role="revise-form" @submit.prevent="submitRevise">
        <input v-model="reviseInstruction" data-role="revise-instruction" type="text"
          placeholder="修订指令，如：把结论改成两步闭环" aria-label="修订指令" />
        <input v-model="reviseSection" data-role="revise-section" type="text"
          placeholder="小节标题（留空＝自动选最长小节）" aria-label="小节标题" />
        <button type="submit" data-action="revise-submit" @click.prevent="submitRevise">生成修订版</button>
        <button type="button" data-action="revise-cancel" @click="toggleRevise">取消</button>
      </form>
      <div class="reader-content">
        <div ref="bodyEl" class="reader-body" :class="{ 'reader-body--html': htmlMode, 'reader-body--pdf': pdfMode }">
          <PdfPages v-if="media?.type === 'pdf'" :src="media.src" />
          <img v-else-if="media?.type === 'image'" class="reader-media-image" data-role="reader-image" :src="media.src" :alt="title" />
          <audio v-else-if="media?.type === 'audio'" class="reader-media-audio" data-role="reader-audio" controls :src="media.src" :aria-label="title" />
          <video v-else-if="media?.type === 'video'" class="reader-media-video" data-role="reader-video" controls :src="media.src" :aria-label="title" />
          <iframe
            v-else-if="htmlMode && !htmlIncomplete"
            class="artifact-frame"
            data-role="artifact-frame"
            :srcdoc="htmlDocument"
            sandbox="allow-scripts"
            title="HTML 演示文稿"
          />
          <p v-else-if="htmlMode" class="artifact-warning" data-role="html-warning">
            这份 HTML 产出物不完整（生成时可能被截断），请删除后重新生成。
          </p>
          <MindMapView v-else-if="kind === 'mindmap'" :markdown="markdown" />
          <FlashcardView v-else-if="kind === 'flashcards'" :markdown="markdown" />
          <QuizView v-else-if="kind === 'quiz'" :markdown="markdown" />
          <!-- eslint-disable-next-line vue/no-v-html — trusted local markdown -->
          <div v-else v-html="html" />
        </div>
        <aside v-if="outline.length >= 3" class="reader-toc" data-role="reader-toc" aria-label="目录">
          <p class="toc-title">目录</p>
          <button v-for="item in outline" :key="item.index" type="button" @click="scrollTo(item)"
            v-html="renderMathText(item.text)" />
        </aside>
      </div>
    </section>
  </div>
</template>

<style scoped>
.reader-overlay {
  position: fixed;
  inset: 0;
  z-index: 300;
  background: rgba(15, 23, 42, 0.45);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 28px;
}
.revise-form {
  display: flex;
  gap: 8px;
  padding: 8px 16px;
  border-bottom: 1px solid var(--border, #e2e2e2);
}
.revise-form input {
  flex: 1;
  min-width: 0;
}
.reader-inline.reader-fullscreen {
  position: fixed;
  inset: 0;
  z-index: 320;
  background: var(--panel);
}
.reader-inline {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  min-height: 0;
  background: var(--panel);
}
.reader-panel {
  display: flex;
  flex-direction: column;
  width: min(940px, 96vw);
  max-height: min(88vh, 980px);
  background: var(--panel);
  color: var(--fg);
  border: 1px solid var(--line);
  border-radius: 14px;
  box-shadow: 0 24px 64px rgb(0 0 0 / 28%);
  overflow: hidden;
}
.reader-panel--wide { width: min(1180px, 97vw); }
/* Inline mode (Studio 列内阅读): fill the pane, no card chrome, and it must
   beat .reader-panel--wide since the iframe viewers are wide too. */
.reader-panel.reader-panel--inline {
  width: 100%;
  max-height: none;
  height: 100%;
  flex: 1;
  min-height: 0;
  border: 0;
  border-radius: 0;
  box-shadow: none;
  background: transparent;
}
.reader-head {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 18px 22px 14px;
  border-bottom: 1px solid var(--line);
  background: var(--panel);
}
.reader-head-text { min-width: 0; flex: 1; }
.reader-kind-icon { flex: none; font-size: 18px; line-height: 1.4; }
.reader-head h2 {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin: 0;
  font-size: 17px;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.reader-meta { margin: 4px 0 0; font-size: 12px; color: var(--fg-dim, var(--muted)); }
.reader-head-actions { display: flex; gap: 8px; flex-shrink: 0; }
.reader-content { display: flex; min-height: 0; flex: 1; }
.reader-body--html { padding: 0; overflow: hidden; display: flex; }
.reader-body--pdf { padding: 0; overflow: hidden; display: flex; }
.reader-media-image { display: block; max-width: 100%; margin: 8px auto; border-radius: 8px; }
.reader-media-audio { display: block; width: 100%; margin: 12px 0; }
.reader-media-video { display: block; max-width: 100%; max-height: 70vh; margin: 8px auto; border-radius: 8px; background: #000; }
.artifact-warning { margin: 0; padding: 24px; color: var(--fg-dim); }
.artifact-frame {
  flex: 1;
  width: 100%;
  min-height: 70vh;
  border: 0;
  background: #fff;
}
.reader-body {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  padding: 26px 34px 40px;
  font-size: 14.5px;
  line-height: 1.8;
  word-break: break-word;
}
.reader-body :deep(h1) { font-size: 21px; margin: 18px 0 12px; line-height: 1.4; }
.reader-body :deep(h2) { font-size: 18px; margin: 22px 0 10px; line-height: 1.4; }
.reader-body :deep(h3) { font-size: 15.5px; margin: 18px 0 8px; }
.reader-body :deep(h1:first-child),
.reader-body :deep(h2:first-child),
.reader-body :deep(h3:first-child) { margin-top: 0; }
.reader-body :deep(p) { margin: 0 0 12px; }
.reader-body :deep(ul),
.reader-body :deep(ol) { margin: 0 0 12px; padding-left: 22px; }
.reader-body :deep(li) { margin: 4px 0; }
.reader-body :deep(strong) { font-weight: 600; }
.reader-body :deep(a) { color: var(--accent); }
.reader-body :deep(blockquote) {
  margin: 0 0 12px;
  padding: 6px 14px;
  border-left: 3px solid var(--accent);
  color: var(--fg-dim, var(--muted));
  background: var(--bg-elev, rgba(0, 0, 0, 0.03));
  border-radius: 0 8px 8px 0;
}
.reader-body :deep(code) {
  padding: 1px 5px;
  border-radius: 5px;
  background: var(--bg-elev, rgba(0, 0, 0, 0.06));
  font-size: 0.9em;
}
.reader-body :deep(pre) {
  margin: 0 0 12px;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: 9px;
  overflow-x: auto;
  background: var(--bg-elev, rgba(0, 0, 0, 0.04));
}
.reader-body :deep(pre code) { padding: 0; background: none; }
.reader-body :deep(table) {
  margin: 0 0 14px;
  border-collapse: collapse;
  width: 100%;
  font-size: 13.5px;
}
.reader-body :deep(th),
.reader-body :deep(td) {
  border: 1px solid var(--line);
  padding: 6px 10px;
  text-align: left;
  vertical-align: top;
}
.reader-body :deep(th) { background: var(--bg-elev, rgba(0, 0, 0, 0.05)); font-weight: 600; }
.reader-body :deep(img) { display: block; max-width: 100%; margin: 10px auto; border-radius: 8px; }
.reader-body :deep(hr) { border: 0; border-top: 1px solid var(--line); margin: 18px 0; }
.reader-body :deep(.katex-display) { overflow-x: auto; padding: 4px 0; }

.reader-toc {
  width: 200px;
  flex-shrink: 0;
  overflow-y: auto;
  padding: 18px 14px;
  border-left: 1px solid var(--line);
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.toc-title { margin: 0 0 6px; font-size: 11px; font-weight: 600; color: var(--fg-dim, var(--muted)); }
.reader-toc button {
  border: 0;
  background: none;
  padding: 5px 8px;
  border-radius: 7px;
  text-align: left;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--fg-dim, var(--muted));
  cursor: pointer;
  overflow: hidden;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
}
.reader-toc button:hover { background: var(--bg-hover); color: var(--fg); }

@media (max-width: 900px) {
  .reader-toc { display: none; }
  .reader-body { padding: 20px 18px 32px; }
}
</style>
