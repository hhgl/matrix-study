<script setup lang="ts">
// NotebookLM-style "抽认卡" dialog: card count, difficulty, image option,
// language, source scope, topic and suggestion chips.

defineProps<{
  count: string;
  difficulty: string;
  images: string;
  language: string;
  topic: string;
  sourcesLabel: string;
  busy?: boolean;
}>();
const emit = defineEmits<{
  "update:count": [value: string];
  "update:difficulty": [value: string];
  "update:images": [value: string];
  "update:language": [value: string];
  "update:topic": [value: string];
  close: [];
  generate: [];
}>();

const SUGGESTIONS = ["核心概念梳理", "方法与流程对比", "证据与性能指标"];

function addSuggestion(text: string, current: string): void {
  const trimmed = current.trim();
  emit("update:topic", trimmed ? `${trimmed}；${text}` : text);
}
</script>

<template>
  <div class="fc-overlay" data-role="flashcard-dialog" role="dialog" aria-modal="true"
    aria-label="抽认卡" @click.self="emit('close')">
    <section class="fc-panel">
      <header class="fc-head">
        <h2><span aria-hidden="true">🗂️</span> 抽认卡</h2>
        <button type="button" class="fc-close" data-action="close-dialog" aria-label="关闭"
          @click="emit('close')">✕</button>
      </header>
      <div class="fc-grid">
        <label class="fc-field">
          <span>卡片数量</span>
          <select :value="count" data-role="flashcard-count"
            @change="emit('update:count', ($event.target as HTMLSelectElement).value)">
            <option value="few">较少（约 5 张）</option>
            <option value="standard">标准（默认）</option>
            <option value="many">更多（约 15 张）</option>
          </select>
        </label>
        <label class="fc-field">
          <span>难度等级</span>
          <select :value="difficulty" data-role="flashcard-difficulty"
            @change="emit('update:difficulty', ($event.target as HTMLSelectElement).value)">
            <option value="easy">简单</option>
            <option value="medium">中等（默认）</option>
            <option value="hard">困难</option>
          </select>
        </label>
        <label class="fc-field">
          <span>包含图片</span>
          <select :value="images" data-role="flashcard-images"
            @change="emit('update:images', ($event.target as HTMLSelectElement).value)">
            <option value="include">包含（默认）</option>
            <option value="none">不包含</option>
          </select>
        </label>
        <label class="fc-field">
          <span>选择语言</span>
          <select :value="language" data-role="flashcard-language"
            @change="emit('update:language', ($event.target as HTMLSelectElement).value)">
            <option value="zh">中文（简体）</option>
            <option value="en">English</option>
          </select>
        </label>
      </div>
      <div class="fc-field fc-sources-field">
        <span>来源</span>
        <span class="fc-sources" data-role="flashcard-sources">{{ sourcesLabel }} ›</span>
      </div>
      <label class="fc-field fc-topic">
        <span>主题应该是什么？</span>
        <textarea :value="topic" data-role="flashcard-topic" rows="4"
          placeholder="例如：前端列出 RAN 架构角色，后端说明对应的时间尺度与方法论。"
          @input="emit('update:topic', ($event.target as HTMLTextAreaElement).value)"></textarea>
      </label>
      <div class="fc-suggestions">
        <button v-for="item in SUGGESTIONS" :key="item" type="button" data-role="flashcard-suggestion"
          @click="addSuggestion(item, topic)">+ {{ item }}</button>
      </div>
      <footer class="fc-foot">
        <button type="button" data-action="later" @click="emit('close')">稍后生成</button>
        <button type="button" class="fc-primary" data-action="generate" :disabled="busy"
          @click="emit('generate')">立即生成</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.fc-overlay {
  position: fixed;
  inset: 0;
  z-index: 310;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 28px;
  background: rgba(15, 23, 42, 0.45);
}
.fc-panel {
  width: min(900px, 96vw);
  max-height: 92vh;
  overflow: auto;
  padding: 26px 30px 22px;
  border: 1px solid var(--line);
  border-radius: 18px;
  background: var(--panel);
  color: var(--fg);
  box-shadow: 0 24px 64px rgb(0 0 0 / 28%);
}
.fc-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 20px; }
.fc-head h2 { display: flex; gap: 8px; align-items: center; margin: 0; font-size: 20px; }
.fc-close { border: 0; background: transparent; font-size: 18px; padding: 4px 8px; border-radius: 8px; cursor: pointer; color: var(--muted); }
.fc-close:hover { background: var(--hover); }
.fc-grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 16px; margin-bottom: 16px; }
.fc-field { display: grid; gap: 8px; min-width: 0; }
.fc-field > span:first-child { font-size: 14px; font-weight: 600; }
.fc-field select {
  width: 100%;
  padding: 8px 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 13px;
}
.fc-sources-field { margin-bottom: 16px; }
.fc-sources {
  width: fit-content;
  padding: 8px 14px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  font-size: 14px;
}
.fc-topic textarea {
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
.fc-suggestions { display: flex; flex-wrap: wrap; gap: 10px; margin-top: 12px; }
.fc-suggestions button {
  padding: 7px 14px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 13px;
  cursor: pointer;
}
.fc-suggestions button:hover { background: var(--hover); }
.fc-foot { display: flex; justify-content: flex-end; gap: 12px; margin-top: 20px; }
.fc-foot button {
  padding: 9px 20px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
  cursor: pointer;
}
.fc-foot button:hover:not(:disabled) { background: var(--hover); }
.fc-foot .fc-primary { border-color: var(--accent); background: var(--accent); color: var(--on-accent); font-weight: 600; }
.fc-foot button:disabled { opacity: 0.55; cursor: default; }
</style>
