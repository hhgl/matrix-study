<script setup lang="ts">
// The box that appears under a picked passage: one field that either asks the
// chat about the passage (向 AI 提问) or keeps a note on it (笔记), plus the
// highlight colour both are filed under. Pure presentation — the page decides
// what a question or a note becomes. 翻译 / 解释 are not here: they live in the
// margin strip beside the page.
import { computed, onMounted, ref } from "vue";
import {
  DEFAULT_HIGHLIGHT_COLOR,
  HIGHLIGHT_COLORS,
  HIGHLIGHT_SWATCH,
  type HighlightColor,
} from "../lib/highlightColors";

withDefaults(
  defineProps<{
    /** Offer 精读 (papers only). */
    paper?: boolean;
  }>(),
  { paper: false },
);

const emit = defineEmits<{
  (e: "ask", payload: { question: string; color: HighlightColor }): void;
  (e: "note", payload: { note: string; color: HighlightColor }): void;
  (e: "reading"): void;
  (e: "clear"): void;
}>();

const mode = ref<"ask" | "note">("ask");
const value = ref("");
const color = ref<HighlightColor>(DEFAULT_HIGHLIGHT_COLOR);
const inputRef = ref<HTMLInputElement | null>(null);

const placeholder = computed(() => (mode.value === "ask" ? "向 AI 提问…" : "记一条笔记…"));
const sendLabel = computed(() => (mode.value === "ask" ? "发送提问" : "保存笔记"));
/** A question needs words; a note may be empty, which is just a highlight. */
const canSend = computed(() => mode.value === "note" || value.value.trim().length > 0);

function submit() {
  if (!canSend.value) return;
  const text = value.value.trim();
  if (mode.value === "ask") emit("ask", { question: text, color: color.value });
  else emit("note", { note: text, color: color.value });
  value.value = "";
}

// The reader has just let go of the mouse over the text: put the caret in the
// box so typing starts the question at once. The page selection itself was
// already captured by the viewer, so the browser collapsing it is harmless.
onMounted(() => inputRef.value?.focus({ preventScroll: true }));
</script>

<template>
  <div class="selection-popover" data-test="text-actions" role="dialog" aria-label="划词操作">
    <div class="row">
      <input
        ref="inputRef"
        v-model="value"
        type="text"
        class="field"
        data-role="popover-input"
        :placeholder="placeholder"
        @keydown.enter.exact.prevent="submit"
        @keydown.esc="emit('clear')"
      />
      <button
        type="button"
        class="send"
        data-action="popover-send"
        :disabled="!canSend"
        :aria-label="sendLabel"
        :title="sendLabel"
        @mousedown.prevent
        @click="submit"
      >
        <svg viewBox="0 0 16 16" width="15" height="15" aria-hidden="true">
          <path d="M2.5 8h10M8.5 3.5 13 8l-4.5 4.5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
      </button>
    </div>
    <div class="row tools">
      <div class="mode" role="tablist" aria-label="用途">
        <button
          type="button"
          role="tab"
          data-action="mode-ask"
          :class="{ active: mode === 'ask' }"
          :aria-selected="mode === 'ask'"
          @mousedown.prevent
          @click="mode = 'ask'"
        >
          向 AI 提问
        </button>
        <button
          type="button"
          role="tab"
          data-action="mode-note"
          :class="{ active: mode === 'note' }"
          :aria-selected="mode === 'note'"
          @mousedown.prevent
          @click="mode = 'note'"
        >
          笔记
        </button>
      </div>
      <div class="colors" role="radiogroup" aria-label="高亮颜色">
        <button
          v-for="c in HIGHLIGHT_COLORS"
          :key="c"
          type="button"
          role="radio"
          class="dot"
          :class="{ picked: color === c }"
          :style="{ background: HIGHLIGHT_SWATCH[c] }"
          :aria-checked="color === c"
          :aria-label="c"
          :title="c"
          :data-color="c"
          data-role="color-dot"
          @mousedown.prevent
          @click="color = c"
        />
      </div>
      <span class="spacer" />
      <button
        v-if="paper"
        type="button"
        class="tool"
        data-action="text-reading"
        title="拆解这句的写法（存入知识库）"
        @mousedown.prevent
        @click="emit('reading')"
      >
        精读
      </button>
      <button type="button" class="tool" data-action="text-clear" aria-label="取消" title="取消" @mousedown.prevent @click="emit('clear')">
        ✕
      </button>
    </div>
  </div>
</template>

<style scoped>
.selection-popover {
  position: absolute;
  z-index: 8;
  width: 440px;
  max-width: 100%;
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  background: var(--bg-elev);
  border: 1px solid var(--line);
  border-radius: 10px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
  color: var(--fg);
}
.row {
  display: flex;
  align-items: center;
  gap: 8px;
}
.field {
  flex: 1;
  min-width: 0;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--bg);
  color: var(--fg);
  font: inherit;
  font-size: 13px;
}
.field:focus {
  outline: none;
  border-color: var(--accent);
}
.send {
  flex: 0 0 auto;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 30px;
  height: 30px;
  border: none;
  border-radius: 50%;
  background: var(--accent);
  color: var(--on-accent);
  cursor: pointer;
}
.send:disabled {
  opacity: 0.4;
  cursor: default;
}
.tools {
  gap: 12px;
}
.mode {
  display: flex;
  padding: 2px;
  border-radius: 999px;
  background: var(--bg-hover);
}
.mode button {
  border: none;
  border-radius: 999px;
  padding: 3px 9px;
  background: transparent;
  color: var(--fg-dim);
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
}
.mode button.active {
  background: var(--accent);
  color: var(--on-accent);
}
.colors {
  display: flex;
  gap: 6px;
}
.dot {
  width: 16px;
  height: 16px;
  padding: 0;
  border: 2px solid transparent;
  border-radius: 50%;
  cursor: pointer;
}
.dot.picked {
  border-color: var(--fg);
  box-shadow: 0 0 0 2px var(--bg-elev) inset;
}
.spacer {
  flex: 1;
}
.tool {
  border: none;
  border-radius: 6px;
  padding: 3px 8px;
  background: transparent;
  color: var(--fg);
  font-size: 12px;
  cursor: pointer;
}
.tool:hover {
  background: var(--bg-hover);
}
</style>
