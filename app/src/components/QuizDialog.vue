<script setup lang="ts">
// NotebookLM-style "测验" dialog: question count, difficulty, image option,
// question types (multi-select), language, source scope, topic and suggestions.

defineProps<{
  count: string;
  difficulty: string;
  images: string;
  types: string[];
  language: string;
  topic: string;
  sourcesLabel: string;
  busy?: boolean;
}>();
const emit = defineEmits<{
  "update:count": [value: string];
  "update:difficulty": [value: string];
  "update:images": [value: string];
  "update:types": [value: string[]];
  "update:language": [value: string];
  "update:topic": [value: string];
  close: [];
  generate: [];
}>();

const SUGGESTIONS = ["AI 代理角色", "智能网络优化", "技术规范解析"];
const TYPE_OPTIONS = [
  { value: "single", label: "单选题" },
  { value: "multiple", label: "多选题" },
  { value: "fill", label: "填空题" },
  { value: "short", label: "简答题" },
];

function toggleType(value: string, current: string[]): void {
  const next = current.includes(value)
    ? current.filter(item => item !== value)
    : [...current, value];
  emit("update:types", next);
}

function addSuggestion(text: string, current: string): void {
  const trimmed = current.trim();
  emit("update:topic", trimmed ? `${trimmed}；${text}` : text);
}
</script>

<template>
  <div class="qd-overlay" data-role="quiz-dialog" role="dialog" aria-modal="true"
    aria-label="测验" @click.self="emit('close')">
    <section class="qd-panel">
      <header class="qd-head">
        <h2><span aria-hidden="true">❓</span> 测验</h2>
        <button type="button" class="qd-close" data-action="close-dialog" aria-label="关闭"
          @click="emit('close')">✕</button>
      </header>
      <div class="qd-grid">
        <label class="qd-field">
          <span>问题数量</span>
          <select :value="count" data-role="quiz-count"
            @change="emit('update:count', ($event.target as HTMLSelectElement).value)">
            <option value="few">较少（约 5 题）</option>
            <option value="standard">标准（默认）</option>
            <option value="many">更多（约 12 题）</option>
          </select>
        </label>
        <label class="qd-field">
          <span>难度等级</span>
          <select :value="difficulty" data-role="quiz-difficulty"
            @change="emit('update:difficulty', ($event.target as HTMLSelectElement).value)">
            <option value="easy">简单</option>
            <option value="medium">中等（默认）</option>
            <option value="hard">困难</option>
          </select>
        </label>
        <label class="qd-field">
          <span>包含图片 <em class="qd-badge">新功能！</em></span>
          <select :value="images" data-role="quiz-images"
            @change="emit('update:images', ($event.target as HTMLSelectElement).value)">
            <option value="include">包含（默认）</option>
            <option value="none">不包含</option>
          </select>
        </label>
      </div>
      <div class="qd-field qd-types-field">
        <span>问题类型 <em class="qd-badge">新功能！</em></span>
        <div class="qd-types" role="group" aria-label="问题类型">
          <button
            v-for="option in TYPE_OPTIONS"
            :key="option.value"
            type="button"
            class="qd-type"
            :class="{ selected: types.includes(option.value) }"
            data-role="quiz-type-option"
            :data-value="option.value"
            :aria-pressed="types.includes(option.value)"
            @click="toggleType(option.value, types)"
          >
            <span class="qd-check" aria-hidden="true">{{ types.includes(option.value) ? "✓" : "" }}</span>
            {{ option.label }}
          </button>
        </div>
      </div>
      <div class="qd-grid qd-grid-bottom">
        <label class="qd-field">
          <span>选择语言</span>
          <select :value="language" data-role="quiz-language"
            @change="emit('update:language', ($event.target as HTMLSelectElement).value)">
            <option value="zh">中文（简体）</option>
            <option value="en">English</option>
          </select>
        </label>
        <div class="qd-field">
          <span>来源</span>
          <span class="qd-sources" data-role="quiz-sources">{{ sourcesLabel }} ›</span>
        </div>
      </div>
      <label class="qd-field qd-topic">
        <span>主题应该是什么？</span>
        <textarea :value="topic" data-role="quiz-topic" rows="4"
          placeholder="添加 5 道关于 RAN 代理 fabric 职责的多项选择题。"
          @input="emit('update:topic', ($event.target as HTMLTextAreaElement).value)"></textarea>
      </label>
      <div class="qd-suggestions">
        <button v-for="item in SUGGESTIONS" :key="item" type="button" data-role="quiz-suggestion"
          @click="addSuggestion(item, topic)">+ {{ item }}</button>
      </div>
      <footer class="qd-foot">
        <button type="button" data-action="later" @click="emit('close')">稍后生成</button>
        <button type="button" class="qd-primary" data-action="generate" :disabled="busy"
          @click="emit('generate')">立即生成</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.qd-overlay {
  position: fixed;
  inset: 0;
  z-index: 310;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 28px;
  background: rgba(15, 23, 42, 0.45);
}
.qd-panel {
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
.qd-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 20px; }
.qd-head h2 { display: flex; gap: 8px; align-items: center; margin: 0; font-size: 20px; }
.qd-close { border: 0; background: transparent; font-size: 18px; padding: 4px 8px; border-radius: 8px; cursor: pointer; color: var(--muted); }
.qd-close:hover { background: var(--hover); }
.qd-grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 16px; margin-bottom: 16px; }
.qd-grid-bottom { grid-template-columns: repeat(2, 1fr); }
.qd-field { display: grid; gap: 8px; min-width: 0; }
.qd-field > span:first-child { font-size: 14px; font-weight: 600; }
.qd-badge {
  margin-left: 6px;
  padding: 1px 6px;
  border-radius: 6px;
  background: #111;
  color: #fff;
  font-size: 11px;
  font-style: normal;
  font-weight: 600;
  vertical-align: middle;
}
.qd-field select {
  width: 100%;
  padding: 8px 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 13px;
}
.qd-types-field { margin-bottom: 16px; }
.qd-types { display: flex; flex-wrap: wrap; gap: 10px; }
.qd-type {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 8px 16px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 13px;
  cursor: pointer;
}
.qd-type.selected { border-color: var(--accent); background: var(--accent); color: var(--on-accent); font-weight: 600; }
.qd-check { display: inline-block; width: 14px; text-align: center; }
.qd-sources {
  width: fit-content;
  padding: 8px 14px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  font-size: 14px;
}
.qd-topic textarea {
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
.qd-suggestions { display: flex; flex-wrap: wrap; gap: 10px; margin-top: 12px; }
.qd-suggestions button {
  padding: 7px 14px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 13px;
  cursor: pointer;
}
.qd-suggestions button:hover { background: var(--hover); }
.qd-foot { display: flex; justify-content: flex-end; gap: 12px; margin-top: 20px; }
.qd-foot button {
  padding: 9px 20px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
  cursor: pointer;
}
.qd-foot button:hover:not(:disabled) { background: var(--hover); }
.qd-foot .qd-primary { border-color: var(--accent); background: var(--accent); color: var(--on-accent); font-weight: 600; }
.qd-foot button:disabled { opacity: 0.55; cursor: default; }
</style>
