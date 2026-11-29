<script setup lang="ts">
// The narrow icon rail on the far left (alphaXiv style). Three entries, each
// opening its own column: 论文 shows the papers column, 协议 the 3GPP specs
// column, 课程 the courses column — the kinds never share a list. Whether a click opens or folds
// the column is App's call (it owns the state); this component only reports
// which item was pressed. The full-page arXiv 探索 (reached from the papers
// column) also lights up 论文, since that is where it belongs.
import { computed } from "vue";
import type { LibraryFocus } from "./LibraryPanel.vue";

const props = defineProps<{
  /** Whether the full-page 探索 (arXiv or 3GPP) fills the workspace. */
  papersPage: boolean;
  /** Which catalogue the 探索 page shows, so the right rail item lights up. */
  discoverSource?: "arxiv" | "spec" | "bilibili";
  /** Whether a column is currently shown next to the rail. */
  libraryOpen: boolean;
  /** Which column that is. */
  libraryFocus: LibraryFocus;
}>();
const emit = defineEmits<{
  (event: "library", focus: LibraryFocus): void;
}>();

const ITEMS = [
  { id: "paper", glyph: "📄", label: "论文", hint: "我导入的论文" },
  { id: "spec", glyph: "📐", label: "协议", hint: "我导入的 3GPP 协议" },
  { id: "course", glyph: "📖", label: "课程", hint: "我的课程" },
] as const satisfies readonly { id: LibraryFocus; glyph: string; label: string; hint: string }[];
type ItemId = LibraryFocus;

/** One rail item counts as active at a time, so the user always knows where they are. */
const active = computed<ItemId | null>(() => {
  if (props.papersPage) return props.discoverSource === "spec" ? "spec" : "paper";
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
