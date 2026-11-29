<script setup lang="ts">
// Notes tab: every highlight of the current paper, grouped by page. Each entry
// can carry a note; the whole list exports as Markdown to the clipboard.
import { computed, ref } from "vue";
import { highlightsToMarkdown, Highlight } from "../api";
import { useHighlightsStore } from "../stores/highlights";
import { useCoursesStore } from "../stores/courses";

/** `section` is the clause/section the highlight sits in, so a spec (which has no pages) can still jump. */
const emit = defineEmits<{ (e: "jump", page: number, section?: string): void }>();

const store = useHighlightsStore();
const courses = useCoursesStore();
const copied = ref(false);
const editing = ref<Record<string, string>>({});

const groups = computed(() => [...store.byPage.entries()]);
const total = computed(() => store.items.length);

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
      在 PDF 里选中一句话，点浮条上的「高亮」，这里就会出现。
    </p>

    <section v-for="[page, items] in groups" :key="page" class="notes-group">
      <h3 class="page-head">
        <button type="button" data-action="jump-page" @click="emit('jump', page)">第 {{ page }} 页</button>
        <span>{{ items.length }} 条</span>
      </h3>
      <article v-for="h in items" :key="h.id" class="note-item" :data-note-id="h.id">
        <blockquote :class="`quote-${h.color}`">{{ h.text }}</blockquote>
        <p v-if="h.section" class="where">§{{ h.section }} · p.{{ h.pdfPage }}</p>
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
.where {
  margin: 0 0 6px;
  font-size: 11px;
  color: var(--fg-dim);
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
