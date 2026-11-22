<script setup lang="ts">
// Small floating card that shows the machine translation of the current PDF
// selection, anchored next to it. Kept as its own component so the states are
// easy to test without simulating a real DOM selection.
import { ref } from "vue";

const props = defineProps<{
  status: "idle" | "loading" | "ready" | "error";
  text: string;
}>();

const copied = ref(false);

async function copy() {
  if (!props.text) return;
  try {
    await navigator.clipboard.writeText(props.text);
    copied.value = true;
    window.setTimeout(() => (copied.value = false), 1200);
  } catch {
    /* clipboard can be unavailable in some webviews */
  }
}
</script>

<template>
  <div class="translation-card" data-role="translation-card">
    <p v-if="status === 'loading'" class="state" data-role="translation-loading">翻译中…</p>
    <p v-else-if="status === 'error'" class="state error" data-role="translation-error">
      {{ text || "翻译失败" }}
    </p>
    <template v-else>
      <p class="text" data-role="translation-text">{{ text }}</p>
      <button type="button" class="copy" data-action="copy-translation" @mousedown.prevent @click="copy">
        {{ copied ? "已复制" : "复制译文" }}
      </button>
    </template>
  </div>
</template>

<style scoped>
.translation-card {
  width: 260px;
  max-height: 220px;
  overflow-y: auto;
  padding: 8px 10px;
  border-radius: 6px;
  border: 1px solid var(--accent);
  background: var(--bg-elev);
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.45);
  color: var(--fg);
  font-size: 12.5px;
  line-height: 1.55;
}
.state {
  margin: 0;
  color: var(--fg-dim);
}
.error {
  color: var(--danger);
}
.text {
  margin: 0 0 6px;
  white-space: pre-wrap;
}
.copy {
  background: transparent;
  border: 1px solid var(--line);
  border-radius: 4px;
  color: var(--fg-dim);
  font-size: 11px;
  padding: 1px 6px;
  cursor: pointer;
}
</style>
