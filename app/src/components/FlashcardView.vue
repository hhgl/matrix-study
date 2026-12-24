<script setup lang="ts">
import { computed, ref } from "vue";
import { parseFlashcards } from "../lib/studio";
import { renderMarkdown } from "../lib/renderMarkdown";

const props = defineProps<{ markdown: string }>();

const cards = computed(() => parseFlashcards(props.markdown));
const fallback = computed(() => renderMarkdown(props.markdown));
const flipped = ref<Record<number, boolean>>({});

function isFlipped(index: number): boolean {
  return Boolean(flipped.value[index]);
}

function toggle(index: number): void {
  flipped.value = { ...flipped.value, [index]: !flipped.value[index] };
}

const allFlipped = computed(() => cards.value.length > 0 && cards.value.every((_, i) => flipped.value[i]));

function toggleAll(): void {
  const next: Record<number, boolean> = {};
  if (!allFlipped.value) cards.value.forEach((_, i) => (next[i] = true));
  flipped.value = next;
}

function cardText(index: number): string {
  const card = cards.value[index];
  if (!card) return "";
  return inline(isFlipped(index) ? card.back || "（无背面）" : card.front);
}

function inline(text: string): string {
  return renderMarkdown(text)
    .replace(/^<p>/, "")
    .replace(/<\/p>\s*$/, "")
    .replace(/<\/p>\s*<p>/g, "<br>");
}
</script>

<template>
  <div class="flashcards" data-role="flashcards">
    <div v-if="!cards.length" class="fc-fallback" v-html="fallback" />
    <template v-else>
      <div class="fc-toolbar">
        <span class="fc-count">{{ cards.length }} 张闪卡 · 点击卡片翻面</span>
        <button type="button" data-action="flip-all" @click="toggleAll">
          {{ allFlipped ? "全部收起" : "全部展开" }}
        </button>
      </div>
      <div class="fc-grid">
        <button
          v-for="(card, index) in cards"
          :key="index"
          type="button"
          class="flashcard"
          :class="{ flipped: isFlipped(index) }"
          data-role="flashcard"
          :aria-expanded="isFlipped(index)"
          :aria-label="`闪卡 ${index + 1}：${card.front}`"
          @click="toggle(index)"
        >
          <span class="fc-badge">{{ isFlipped(index) ? "背面" : "正面" }}</span>
          <span class="fc-text" v-html="cardText(index)" />
          <span class="fc-hint">{{ isFlipped(index) ? "点击看正面" : "点击看答案" }}</span>
        </button>
      </div>
    </template>
  </div>
</template>

<style scoped>
.flashcards { display: grid; gap: 14px; }
.fc-toolbar { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
.fc-count { font-size: 12px; color: var(--fg-dim, var(--muted)); }
.fc-toolbar button { padding: 5px 10px; border-radius: 8px; font-size: 12px; }
.fc-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 10px; }
.flashcard {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  min-height: 118px;
  padding: 12px 14px;
  border: 1px solid #c7d4e8;
  border-radius: 12px;
  text-align: left;
  background: var(--panel, #fff);
  cursor: pointer;
}
.flashcard.flipped { border-color: #1f6feb; background: #eef4ff; }
.fc-badge {
  font-size: 11px;
  font-weight: 600;
  color: #1f6feb;
  letter-spacing: 0.04em;
}
.fc-text { font-size: 13px; line-height: 1.65; overflow-wrap: anywhere; }
.fc-text :deep(p) { margin: 0; }
.fc-hint { margin-top: auto; font-size: 11px; color: var(--fg-dim, var(--muted)); }
</style>
