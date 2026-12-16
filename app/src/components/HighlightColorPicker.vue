<script setup lang="ts">
// The seven highlight colours as dots, shared by the selection popover (the
// colour a passage is about to be filed under), the margin card and the notes
// list (the colour it was filed under). Pure presentation: the parent owns the
// colour and decides what a pick does.
import { DEFAULT_HIGHLIGHT_COLOR, HIGHLIGHT_COLORS, HIGHLIGHT_SWATCH, type HighlightColor } from "../lib/highlightColors";

withDefaults(
  defineProps<{
    /** The colour in use; `null` while nothing is picked. */
    color?: HighlightColor | null;
    /** Accessible name of the group. */
    label?: string;
    /** `sm` fits a table row or a card header. */
    size?: "sm" | "md";
  }>(),
  { color: DEFAULT_HIGHLIGHT_COLOR, label: "高亮颜色", size: "md" },
);

const emit = defineEmits<{ (e: "pick", color: HighlightColor): void }>();
</script>

<template>
  <div class="highlight-colors" role="radiogroup" :aria-label="label" data-role="highlight-colors">
    <button
      v-for="c in HIGHLIGHT_COLORS"
      :key="c"
      type="button"
      role="radio"
      class="dot"
      :class="[size, { picked: color === c }]"
      :style="{ background: HIGHLIGHT_SWATCH[c] }"
      :aria-checked="color === c ? 'true' : 'false'"
      :aria-label="c"
      :title="c"
      :data-color="c"
      data-role="color-dot"
      @mousedown.prevent
      @click="emit('pick', c)"
    />
  </div>
</template>

<style scoped>
.highlight-colors {
  display: inline-flex;
  align-items: center;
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
.dot.sm {
  width: 13px;
  height: 13px;
}
.dot.picked {
  border-color: var(--fg);
  box-shadow: 0 0 0 2px var(--bg-elev) inset;
}
</style>
