<script setup lang="ts">
// The narrow icon rail on the far left (alphaXiv style). It has exactly the
// jobs that need no context: open 探索, open the library, reach the reader.
// Whether a click opens or folds the library is App's call (it owns the state).
import { computed } from "vue";

const props = defineProps<{
  /** Which surface fills the workspace. */
  view: "reader" | "discover";
  /** Whether the library column is currently shown next to the rail. */
  libraryOpen: boolean;
  /** What the library column is focused on. */
  libraryFocus: "all" | "paper";
}>();
const emit = defineEmits<{
  (event: "discover"): void;
  (event: "library", focus: "all" | "paper"): void;
  (event: "reader"): void;
}>();

const ITEMS = [
  { id: "discover", glyph: "⌕", label: "探索", hint: "探索 arXiv：最新论文、搜索、作者订阅" },
  { id: "library", glyph: "📖", label: "课程", hint: "我的课程" },
  { id: "papers", glyph: "📄", label: "论文", hint: "我导入的论文" },
] as const;
type ItemId = (typeof ITEMS)[number]["id"];

/** One rail item counts as active at a time, so the user always knows where they are. */
const active = computed<ItemId | null>(() => {
  if (props.view === "discover") return "discover";
  if (props.libraryOpen) return props.libraryFocus === "paper" ? "papers" : "library";
  return null;
});

function click(id: ItemId) {
  if (id === "discover") {
    emit("discover");
    return;
  }
  const focus = id === "papers" ? "paper" : "all";
  emit("library", focus);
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
.logo {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 34px;
  height: 34px;
  margin-bottom: 10px;
  border-radius: 10px;
  background: var(--accent);
  color: #fff;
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
.label {
  font-size: 11px;
  line-height: 1;
}
</style>
