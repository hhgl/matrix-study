<script setup lang="ts">
// App owns the open state of the library columns and the topic library.
import { computed } from "vue";
import type { LibraryFocus } from "./LibraryPanel.vue";

const props = defineProps<{
  /** Whether the full-page 探索 (arXiv or 3GPP) fills the workspace. */
  papersPage: boolean;
  /** Which catalogue the 探索 page shows, so the right rail item lights up. */
  discoverSource?: "arxiv" | "bilibili";
  /** Whether a column is currently shown next to the rail. */
  libraryOpen: boolean;
  /** Which column that is. */
  libraryFocus: LibraryFocus;
  topicLibraryOpen?: boolean;
  /** 研究助手没有独立入口，只从专题文献库跳转；保留用于点亮所属导航。 */
  researchOpen?: boolean;
  diaryOpen?: boolean;
  newsOpen?: boolean;
  ideasOpen?: boolean;
}>();
const emit = defineEmits<{
  (event: "library", focus: LibraryFocus): void;
  (event: "open-topic-library"): void;
  (event: "open-diary"): void;
  (event: "open-news"): void;
  (event: "open-ideas"): void;
  (event: "open-settings"): void;
}>();

const ITEMS = [
  { id: "paper", glyph: "📄", label: "论文", hint: "我导入的论文" },
  { id: "spec", glyph: "📐", label: "协议", hint: "我导入的 3GPP 协议" },
  { id: "course", glyph: "📖", label: "课程", hint: "我的课程" },
] as const satisfies readonly { id: LibraryFocus; glyph: string; label: string; hint: string }[];
type ItemId = LibraryFocus;

/** One rail item counts as active at a time, so the user always knows where they are. */
const active = computed<ItemId | null>(() => {
  if (props.topicLibraryOpen || props.researchOpen || props.diaryOpen || props.newsOpen || props.ideasOpen) return null;
  if (props.papersPage) return "paper";
  if (props.libraryOpen) return props.libraryFocus;
  return null;
});

function click(id: ItemId) {
  emit("library", id);
}
</script>

<template>
  <nav class="rail" aria-label="主导航" data-role="side-rail">
    <span class="logo" title="课程学习">M</span>
    <button
      v-for="item in ITEMS"
      :key="item.id"
      type="button"
      class="item"
      :class="{ on: active === item.id }"
      :title="item.hint"
      :aria-label="item.hint"
      :aria-pressed="active === item.id"
      :data-rail="item.id"
      @click="click(item.id)"
    >
      <span class="glyph" aria-hidden="true">{{ item.glyph }}</span>
      <span class="label">{{ item.label }}</span>
    </button>
    <button
      type="button"
      class="item topic-library"
      :class="{ on: topicLibraryOpen || researchOpen }"
      title="专题文献库"
      :aria-current="topicLibraryOpen || researchOpen ? 'page' : undefined"
      data-rail="topic-library"
      @click="emit('open-topic-library')"
    >
      <span class="glyph" aria-hidden="true">🗂</span>
      <span class="label">专题文献库</span>
    </button>
    <button type="button" class="item" :class="{ on: diaryOpen }"
      title="日记" :aria-current="diaryOpen ? 'page' : undefined"
      data-rail="diary" @click="emit('open-diary')">
      <span class="glyph" aria-hidden="true">📓</span>
      <span class="label">日记</span>
    </button>
    <button type="button" class="item" :class="{ on: newsOpen }"
      title="AI 资讯" :aria-current="newsOpen ? 'page' : undefined"
      data-rail="news" @click="emit('open-news')">
      <span class="glyph" aria-hidden="true">📡</span>
      <span class="label">资讯</span>
    </button>
    <button type="button" class="item" :class="{ on: ideasOpen }"
      title="灵感库：原子化 Idea 卡片" :aria-current="ideasOpen ? 'page' : undefined"
      data-rail="ideas" @click="emit('open-ideas')">
      <span class="glyph" aria-hidden="true">💡</span>
      <span class="label">灵感</span>
    </button>
    <button type="button" class="item rail-settings" title="设置" aria-haspopup="dialog"
      @click="emit('open-settings')">
      <span class="glyph" aria-hidden="true">⚙</span>
      <span class="label">设置</span>
    </button>
  </nav>
</template>

<style scoped>
.rail {
  flex: 0 0 60px;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  width: 60px;
  padding: 10px 0 12px;
  border-right: 1px solid var(--line);
  background: var(--panel);
}
.rail-settings { margin-top: auto; }
.logo {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 34px;
  height: 34px;
  margin-bottom: 10px;
  border-radius: 10px;
  background: var(--accent);
  color: var(--on-accent);
  font-weight: 700;
  font-size: 16px;
}
.item {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 3px;
  width: 52px;
  padding: 8px 0 6px;
  border: 0;
  border-radius: 10px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.item:hover {
  background: var(--bg-hover);
  color: var(--fg);
}
.item.on {
  background: var(--accent-soft);
  color: var(--fg);
}
.glyph {
  font-size: 18px;
  line-height: 1;
}
.topic-library .label { font-size: 10px; white-space: nowrap; }
.label {
  font-size: 11px;
  line-height: 1;
}
</style>
