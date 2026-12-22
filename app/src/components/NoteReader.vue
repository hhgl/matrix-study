<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { hideImageMarkers, renderMarkdown } from "../lib/renderMarkdown";

/// NotebookLM-style reading view for saved notes: the same markdown kernel
/// as the chat (renderMarkdown), presented as a calm document with an
/// auto-generated outline. Pure presentation — the parent owns the data.
const props = defineProps<{ title: string; meta?: string; markdown: string }>();
const emit = defineEmits<{ close: []; "open-topic": [] }>();

const html = computed(() => renderMarkdown(hideImageMarkers(props.markdown)));

interface TocItem {
  text: string;
  index: number;
}

/// Outline from level-2/3 ATX headings, skipping fenced code blocks —
/// cheap parse over the raw markdown, anchors resolved by heading index.
const outline = computed<TocItem[]>(() => {
  const items: TocItem[] = [];
  let fenced = false;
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

onMounted(() => window.addEventListener("keydown", onKey));
onBeforeUnmount(() => window.removeEventListener("keydown", onKey));
</script>

<template>
  <div class="reader-overlay" data-role="note-reader" @click.self="emit('close')">
    <section class="reader-panel" role="dialog" aria-modal="true" :aria-label="title">
      <header class="reader-head">
        <div class="reader-head-text">
          <h2>{{ title }}</h2>
          <p v-if="meta" class="reader-meta">{{ meta }}</p>
        </div>
        <div class="reader-head-actions">
          <button type="button" data-action="open-topic" @click="emit('open-topic')">打开专题</button>
          <button type="button" data-action="close-reader" @click="emit('close')">关闭</button>
        </div>
      </header>
      <div class="reader-content">
        <div ref="bodyEl" class="reader-body">
          <!-- eslint-disable-next-line vue/no-v-html — trusted local markdown -->
          <div v-html="html" />
        </div>
        <aside v-if="outline.length >= 3" class="reader-toc" data-role="reader-toc" aria-label="目录">
          <p class="toc-title">目录</p>
          <button v-for="item in outline" :key="item.index" type="button" @click="scrollTo(item)">
            {{ item.text }}
          </button>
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
.reader-head {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 18px 22px 14px;
  border-bottom: 1px solid var(--line);
  background: var(--panel);
}
.reader-head-text { min-width: 0; flex: 1; }
.reader-head h2 {
  margin: 0;
  font-size: 17px;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.reader-meta { margin: 4px 0 0; font-size: 12px; color: var(--fg-dim, var(--muted)); }
.reader-head-actions { display: flex; gap: 8px; flex-shrink: 0; }
.reader-content { display: flex; min-height: 0; flex: 1; }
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
