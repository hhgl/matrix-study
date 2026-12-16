<script setup lang="ts">
// 朗读按钮：读一个英文词或术语。WebView 没有语音引擎时整个按钮不出现，
// 不让用户点了没反应。点击时 mousedown.prevent 不抢输入框焦点。
import { computed } from "vue";
import { canSpeak, speak, speakingText } from "../lib/speech";

const props = withDefaults(
  defineProps<{
    /** The word or term to read aloud. */
    text: string;
    label?: string;
  }>(),
  { label: "朗读" },
);

const supported = canSpeak();
const active = computed(() => speakingText.value === props.text.trim());
const title = computed(() => (active.value ? "停止朗读" : props.label));
</script>

<template>
  <button
    v-if="supported"
    type="button"
    class="speak"
    :class="{ on: active }"
    data-role="speak-button"
    :data-speak-text="text"
    :aria-label="title"
    :aria-pressed="active ? 'true' : 'false'"
    :title="title"
    @mousedown.prevent
    @click.stop="speak(text)"
  >
    <svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
      <path
        d="M3 6.2h2.2L8 3.6v8.8L5.2 9.8H3z M10.4 5.4a3.4 3.4 0 0 1 0 5.2 M12 3.6a5.6 5.6 0 0 1 0 8.8"
        fill="none"
        stroke="currentColor"
        stroke-width="1.4"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  </button>
</template>

<style scoped>
.speak {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
  vertical-align: middle;
}
.speak:hover {
  background: var(--bg-hover);
  color: var(--fg);
}
.speak.on {
  color: var(--accent);
}
</style>
