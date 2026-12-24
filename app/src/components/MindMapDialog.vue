<script setup lang="ts">
// NotebookLM-style pre-generation dialog for mind maps: language, sources
// scope and an optional topic, then "generate now" or "later".

defineProps<{
  language: string;
  topic: string;
  sourcesLabel: string;
  busy?: boolean;
}>();
const emit = defineEmits<{
  "update:language": [value: string];
  "update:topic": [value: string];
  close: [];
  generate: [];
}>();

const EXAMPLES = [
  "思维导图必须仅限于一个特定来源（例如“一篇介绍意大利的文章”）",
  "思维导图必须仅围绕重要的量子物理学概念展开",
  "创建一份思维导图，帮助我学习第一次世界大战的起因",
];
</script>

<template>
  <div class="mindmap-overlay" data-role="mindmap-dialog" role="dialog" aria-modal="true"
    aria-label="思维导图" @click.self="emit('close')">
    <section class="mindmap-panel">
      <header class="mindmap-head">
        <h2><span aria-hidden="true">🧠</span> 思维导图</h2>
        <button type="button" class="mindmap-close" data-action="close-dialog" aria-label="关闭"
          @click="emit('close')">✕</button>
      </header>
      <div class="mindmap-row">
        <label class="mindmap-field">
          <span>选择语言</span>
          <select :value="language" data-role="mindmap-language"
            @change="emit('update:language', ($event.target as HTMLSelectElement).value)">
            <option value="zh">中文（简体）</option>
            <option value="en">English</option>
          </select>
        </label>
        <div class="mindmap-field">
          <span>来源</span>
          <span class="mindmap-sources" data-role="mindmap-sources">{{ sourcesLabel }} ›</span>
        </div>
      </div>
      <label class="mindmap-field mindmap-topic">
        <span>主题应该是什么？</span>
        <textarea :value="topic" data-role="mindmap-topic" rows="5"
          placeholder="示例提示"
          @input="emit('update:topic', ($event.target as HTMLTextAreaElement).value)"></textarea>
        <ul class="mindmap-examples" aria-label="示例提示">
          <li v-for="example in EXAMPLES" :key="example">{{ example }}</li>
        </ul>
      </label>
      <footer class="mindmap-foot">
        <button type="button" data-action="later" @click="emit('close')">稍后生成</button>
        <button type="button" class="mindmap-primary" data-action="generate" :disabled="busy"
          @click="emit('generate')">立即生成</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.mindmap-overlay {
  position: fixed;
  inset: 0;
  z-index: 310;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 28px;
  background: rgba(15, 23, 42, 0.45);
}
.mindmap-panel {
  width: min(760px, 96vw);
  max-height: 90vh;
  overflow: auto;
  padding: 26px 30px 22px;
  border: 1px solid var(--line);
  border-radius: 18px;
  background: var(--panel);
  color: var(--fg);
  box-shadow: 0 24px 64px rgb(0 0 0 / 28%);
}
.mindmap-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 22px; }
.mindmap-head h2 { display: flex; gap: 8px; align-items: center; margin: 0; font-size: 20px; }
.mindmap-close { border: 0; background: transparent; font-size: 18px; padding: 4px 8px; border-radius: 8px; cursor: pointer; color: var(--muted); }
.mindmap-close:hover { background: var(--hover); }
.mindmap-row { display: flex; gap: 40px; margin-bottom: 18px; }
.mindmap-field { display: grid; gap: 8px; flex: 1; }
.mindmap-field > span:first-child { font-size: 14px; font-weight: 600; }
.mindmap-field select {
  width: fit-content;
  min-width: 170px;
  padding: 8px 12px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
}
.mindmap-sources {
  width: fit-content;
  padding: 8px 14px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  font-size: 14px;
}
.mindmap-topic textarea {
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
.mindmap-examples { margin: 0; padding: 0 0 0 18px; color: var(--muted); font-size: 13px; line-height: 1.8; }
.mindmap-foot { display: flex; justify-content: flex-end; gap: 12px; margin-top: 22px; }
.mindmap-foot button {
  padding: 9px 20px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
  cursor: pointer;
}
.mindmap-foot button:hover:not(:disabled) { background: var(--hover); }
.mindmap-foot .mindmap-primary {
  border-color: var(--accent);
  background: var(--accent);
  color: var(--on-accent);
  font-weight: 600;
}
.mindmap-foot button:disabled { opacity: 0.55; cursor: default; }
</style>
