<script setup lang="ts">
// Notes tab: every highlight of the current paper, grouped by page. Each entry
// can carry a note; the whole list exports as Markdown to the clipboard.
import { computed, reactive, ref } from "vue";
import { highlightsToMarkdown, Highlight } from "../api";
import { useHighlightsStore } from "../stores/highlights";
import { useCoursesStore } from "../stores/courses";
import { isHighlightColor, type HighlightColor } from "../lib/highlightColors";
import HighlightColorPicker from "./HighlightColorPicker.vue";
import { renderMathText } from "../lib/renderMarkdown";

/** `section` is the clause/section the highlight sits in, so a spec (which has no pages) can still jump. */
const emit = defineEmits<{ (e: "jump", page: number, section?: string): void }>();

const store = useHighlightsStore();
const courses = useCoursesStore();
const copied = ref(false);
const editing = ref<Record<string, string>>({});
/** Which saved close readings are expanded; folded by default to keep the list short. */
const readingOpen = reactive<Record<string, boolean>>({});

function toggleReading(id: string) {
  readingOpen[id] = !readingOpen[id];
}

const groups = computed(() => [...store.byPage.entries()]);
const total = computed(() => store.items.length);

/** A colour the page can draw; anything else leaves every dot unpicked. */
function colorOf(h: Highlight): HighlightColor | null {
  return isHighlightColor(h.color) ? h.color : null;
}

function recolor(h: Highlight, color: HighlightColor) {
  void store.setColor(h.id, color);
}

function noteValue(highlight: Highlight): string {
  return editing.value[highlight.id] ?? highlight.note;
}

function onNoteInput(highlight: Highlight, value: string) {
  editing.value = { ...editing.value, [highlight.id]: value };
}

async function commitNote(highlight: Highlight, event: Event) {
  const value = (event.target as HTMLTextAreaElement).value;
  await store.setNote(highlight.id, value);
  const next = { ...editing.value };
  delete next[highlight.id];
  editing.value = next;
}

function remove(id: string) {
  void store.remove(id);
}

async function exportMarkdown() {
  const title = courses.active?.title ?? "课程";
  const markdown = highlightsToMarkdown(title, store.items);
  try {
    await navigator.clipboard.writeText(markdown);
    copied.value = true;
    window.setTimeout(() => (copied.value = false), 1500);
  } catch {
    // Clipboard can be unavailable in some webviews; fall back to a download.
    const blob = new Blob([markdown], { type: "text/markdown" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${title}-notes.md`;
    a.click();
    URL.revokeObjectURL(url);
  }
}
</script>

<template>
  <div class="notes-panel" data-notes-panel>
    <div class="notes-head">
      <h2>高亮与笔记 <span class="count">{{ total }}</span></h2>
      <button type="button" class="secondary" :disabled="!total" data-action="export-notes" @click="exportMarkdown">
        {{ copied ? "已复制" : "复制 Markdown" }}
      </button>
    </div>

    <p v-if="store.error" class="notes-error" data-role="notes-error">{{ store.error }}</p>
    <p v-if="!total" class="notes-empty" data-role="notes-empty">
      在 PDF 里选中一句话，记一条笔记或向 AI 提问，这里就会出现。
    </p>

    <section v-for="[page, items] in groups" :key="page" class="notes-group">
      <h3 class="page-head">
        <button type="button" data-action="jump-page" @click="emit('jump', page)">第 {{ page }} 页</button>
        <span>{{ items.length }} 条</span>
      </h3>
      <article v-for="h in items" :key="h.id" class="note-item" :data-note-id="h.id">
        <blockquote :class="`quote-${h.color}`">{{ h.text }}</blockquote>
        <div class="item-top">
          <p v-if="h.section" class="where">§{{ h.section }} · p.{{ h.pdfPage }}</p>
          <span class="spacer" />
          <HighlightColorPicker
            :color="colorOf(h)"
            label="高亮颜色"
            size="sm"
            @pick="recolor(h, $event)"
          />
        </div>
        <div v-if="h.question" class="qa" data-role="note-qa">
          <p class="qa-q">
            <span class="qa-label">提问</span>
            <span data-role="note-question" v-html="renderMathText(h.question)" />
          </p>
          <p v-if="h.answer" class="qa-a" data-role="note-answer" v-html="renderMathText(h.answer)" />
          <p v-else class="qa-missing" data-role="note-answer-missing">回答还没有记在这条高亮上</p>
        </div>
        <div v-if="h.closeReading" class="reading" data-role="highlight-reading">
          <button type="button" class="reading-head" data-action="toggle-reading" @click="toggleReading(h.id)">
            <span class="chev" :class="{ open: !!readingOpen[h.id] }">▸</span>精读
          </button>
          <div v-if="readingOpen[h.id]" class="reading-body" data-role="reading-body">
            <ol class="steps">
              <li v-for="(step, i) in h.closeReading.structure" :key="i" v-html="renderMathText(step)" />
            </ol>
            <p v-for="word in h.closeReading.words" :key="word.w" class="word">
              <strong>{{ word.w }}</strong><span v-if="word.pos">{{ word.pos }}</span> — <span v-html="renderMathText(word.meaning)" />
            </p>
            <p v-if="h.closeReading.translation" class="translation">译文：<span v-html="renderMathText(h.closeReading.translation)" /></p>
            <template v-if="h.closeReading.writing">
              <p v-if="h.closeReading.writing.technique" class="writing">手法：<span v-html="renderMathText(h.closeReading.writing.technique)" /></p>
              <p v-if="h.closeReading.writing.pattern" class="writing">句型：<code>{{ h.closeReading.writing.pattern }}</code></p>
              <p v-if="h.closeReading.writing.rewrite" class="writing rewrite" v-html="renderMathText(h.closeReading.writing.rewrite)" />
              <p v-if="h.closeReading.writing.tip" class="writing">何时用：<span v-html="renderMathText(h.closeReading.writing.tip)" /></p>
            </template>
          </div>
        </div>
        <textarea
          data-role="note-input"
          rows="2"
          placeholder="写点笔记…"
          :value="noteValue(h)"
          @input="onNoteInput(h, ($event.target as HTMLTextAreaElement).value)"
          @blur="commitNote(h, $event)"
        />
        <div class="item-actions">
          <button type="button" data-action="jump-highlight" @click="emit('jump', h.pdfPage, h.section || undefined)">跳到该页</button>
          <button type="button" data-action="delete-highlight" @click="remove(h.id)">删除</button>
        </div>
      </article>
    </section>
  </div>
</template>

<style scoped>
.notes-panel {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 14px 18px 24px;
  color: var(--fg);
  font-size: 13px;
}
.notes-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
}
.notes-head h2 {
  margin: 0;
  font-size: 14px;
}
.count {
  color: var(--fg-dim);
  font-size: 12px;
  margin-left: 4px;
}
.notes-group {
  margin-bottom: 16px;
}
.page-head {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0 0 6px;
  font-size: 12px;
  color: var(--fg-dim);
}
.page-head button {
  background: transparent;
  border: none;
  color: var(--accent);
  cursor: pointer;
  padding: 0;
  font-size: 12px;
}
.note-item {
  border: 1px solid var(--line);
  border-radius: 6px;
  padding: 8px 10px;
  margin-bottom: 8px;
  background: var(--bg-elev);
}
blockquote {
  margin: 0 0 4px;
  padding: 2px 8px;
  border-left: 3px solid var(--line);
  color: var(--fg);
}
.quote-yellow {
  border-left-color: #ffd666;
}
.quote-green {
  border-left-color: #8cdc96;
}
.quote-blue {
  border-left-color: #82b4ff;
}
.quote-pink {
  border-left-color: #ffa0c8;
}
.quote-red {
  border-left-color: #f26d6d;
}
.quote-orange {
  border-left-color: #f7b267;
}
.quote-purple {
  border-left-color: #a870e0;
}
.item-top {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0 0 6px;
}
.item-top .spacer {
  flex: 1;
}
.where {
  margin: 0;
  font-size: 11px;
  color: var(--fg-dim);
}
.qa {
  margin: 0 0 6px;
  padding: 4px 8px;
  border-left: 2px solid var(--accent);
  background: var(--bg);
  border-radius: 0 4px 4px 0;
  font-size: 12px;
}
.qa p {
  margin: 0;
  white-space: pre-wrap;
}
.qa-q {
  display: flex;
  gap: 6px;
  font-weight: 600;
}
.qa-label {
  flex: 0 0 auto;
  color: var(--accent);
  font-weight: 400;
}
.qa-a {
  margin-top: 2px !important;
  color: var(--fg);
}
.qa-missing {
  margin-top: 2px !important;
  color: var(--fg-dim);
}
.reading {
  margin: 0 0 6px;
  border-left: 2px solid var(--accent);
  padding-left: 8px;
  font-size: 12px;
}
.reading-head {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  background: transparent;
  border: none;
  padding: 0;
  color: var(--accent);
  font: inherit;
  cursor: pointer;
  user-select: none;
}
.reading .chev {
  display: inline-block;
  font-size: 10px;
  transition: transform 0.12s ease;
}
.reading .chev.open {
  transform: rotate(90deg);
}
.reading-body {
  margin-top: 4px;
}
.reading ol.steps {
  margin: 0 0 4px;
  padding-left: 18px;
}
.reading .word {
  margin: 0 0 2px;
}
.reading .translation {
  margin: 0 0 4px;
}
.reading .writing {
  margin: 0 0 2px;
  color: var(--fg-dim);
}
.reading .rewrite {
  color: var(--fg);
}
.reading code {
  color: var(--accent);
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
textarea {
  width: 100%;
  box-sizing: border-box;
  resize: vertical;
  background: var(--bg);
  color: var(--fg);
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 4px 6px;
  font: inherit;
}
.item-actions {
  display: flex;
  gap: 8px;
  margin-top: 4px;
}
.item-actions button {
  background: transparent;
  border: none;
  color: var(--fg-dim);
  cursor: pointer;
  font-size: 12px;
  padding: 0;
}
.item-actions button:hover {
  color: var(--fg);
}
.notes-empty,
.notes-error {
  color: var(--fg-dim);
}
.notes-error {
  color: var(--danger);
}
</style>
