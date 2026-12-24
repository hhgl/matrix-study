<script setup lang="ts">
// Step between the deck dialog and generation when "检查幻灯片大纲" is on:
// preview and edit the model's Markdown outline before making the HTML deck.

defineProps<{ outline: string; busy?: boolean }>();
const emit = defineEmits<{
  "update:outline": [value: string];
  close: [];
  generate: [];
}>();
</script>

<template>
  <div class="outline-overlay" data-role="deck-outline-dialog" role="dialog" aria-modal="true"
    aria-label="检查幻灯片大纲" @click.self="emit('close')">
    <section class="outline-panel">
      <header class="outline-head">
        <h2>检查幻灯片大纲</h2>
        <button type="button" data-action="close-dialog" aria-label="关闭" @click="emit('close')">✕</button>
      </header>
      <p class="outline-hint">预览并修改大纲后，点击「生成演示文稿」按此大纲创建 HTML 幻灯片。</p>
      <textarea :value="outline" data-role="deck-outline-text" rows="14"
        @input="emit('update:outline', ($event.target as HTMLTextAreaElement).value)"></textarea>
      <footer class="outline-foot">
        <button type="button" data-action="later" @click="emit('close')">稍后生成</button>
        <button type="button" class="outline-primary" data-action="generate" :disabled="busy"
          @click="emit('generate')">生成演示文稿</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.outline-overlay {
  position: fixed;
  inset: 0;
  z-index: 310;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 28px;
  background: rgba(15, 23, 42, 0.45);
}
.outline-panel {
  width: min(820px, 96vw);
  max-height: 92vh;
  overflow: auto;
  padding: 26px 30px 22px;
  border: 1px solid var(--line);
  border-radius: 18px;
  background: var(--panel);
  color: var(--fg);
  box-shadow: 0 24px 64px rgb(0 0 0 / 28%);
}
.outline-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 6px; }
.outline-head h2 { margin: 0; font-size: 20px; }
.outline-head button { border: 0; background: transparent; font-size: 18px; padding: 4px 8px; border-radius: 8px; cursor: pointer; color: var(--muted); }
.outline-head button:hover { background: var(--hover); }
.outline-hint { margin: 0 0 14px; color: var(--muted); font-size: 13px; }
.outline-panel textarea {
  width: 100%;
  box-sizing: border-box;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: 12px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
  line-height: 1.6;
  resize: vertical;
}
.outline-foot { display: flex; justify-content: flex-end; gap: 12px; margin-top: 18px; }
.outline-foot button {
  padding: 9px 20px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
  cursor: pointer;
}
.outline-foot button:hover:not(:disabled) { background: var(--hover); }
.outline-foot .outline-primary { border-color: var(--accent); background: var(--accent); color: var(--on-accent); font-weight: 600; }
.outline-foot button:disabled { opacity: 0.55; cursor: default; }
</style>
