<script setup lang="ts">
// NotebookLM-style "自定义演示文稿" dialog: format, language, duration, source
// scope, optional description and the outline-review toggle.

import type { DeckFormat } from "../lib/studio";

withDefaults(defineProps<{
  format: DeckFormat;
  language: string;
  duration: string;
  description: string;
  outlineFirst: boolean;
  sourcesLabel: string;
  busy?: boolean;
  /// 远程 NotebookLM 生成不支持「检查幻灯片大纲」，隐藏该开关或保留本地 HTML 流程。
  outlineSupported?: boolean;
}>(), { outlineSupported: true });
const emit = defineEmits<{
  "update:format": [value: DeckFormat];
  "update:language": [value: string];
  "update:duration": [value: string];
  "update:description": [value: string];
  "update:outlineFirst": [value: boolean];
  close: [];
  generate: [];
}>();

const FORMATS: { value: DeckFormat; title: string; blurb: string }[] = [
  {
    value: "detailed",
    title: "详细演示文稿",
    blurb: "一整套包含全文和详情的演示文稿，非常适合通过邮件发送或单独阅读。",
  },
  {
    value: "slides",
    title: "演示用幻灯片",
    blurb: "简洁直观的幻灯片，附带给要介绍的重点，为您的演讲提供全程支持。",
  },
];
</script>

<template>
  <div class="deck-overlay" data-role="deck-dialog" role="dialog" aria-modal="true"
    aria-label="自定义演示文稿" @click.self="emit('close')">
    <section class="deck-panel">
      <header class="deck-head">
        <h2><span aria-hidden="true">📊</span> 自定义演示文稿</h2>
        <button type="button" class="deck-close" data-action="close-dialog" aria-label="关闭"
          @click="emit('close')">✕</button>
      </header>
      <p class="deck-label">格式</p>
      <div class="deck-formats" role="radiogroup" aria-label="格式">
        <button v-for="item in FORMATS" :key="item.value" type="button" class="deck-format"
          :class="{ selected: format === item.value }" role="radio" :aria-checked="format === item.value"
          :data-value="item.value" data-role="deck-format" @click="emit('update:format', item.value)">
          <span class="deck-format-check" aria-hidden="true">{{ format === item.value ? "✓" : "" }}</span>
          <strong>{{ item.title }}</strong>
          <span class="deck-format-blurb">{{ item.blurb }}</span>
        </button>
      </div>
      <div class="deck-row">
        <label class="deck-field">
          <span>选择语言</span>
          <select :value="language" data-role="deck-language"
            @change="emit('update:language', ($event.target as HTMLSelectElement).value)">
            <option value="zh">中文（简体）</option>
            <option value="en">English</option>
          </select>
        </label>
        <label class="deck-field">
          <span>时长</span>
          <select :value="duration" data-role="deck-duration"
            @change="emit('update:duration', ($event.target as HTMLSelectElement).value)">
            <option value="default">默认</option>
            <option value="short">短（约 5 分钟）</option>
            <option value="medium">中（约 10 分钟）</option>
            <option value="long">长（约 20 分钟）</option>
          </select>
        </label>
        <div class="deck-field">
          <span>来源</span>
          <span class="deck-sources" data-role="deck-sources">{{ sourcesLabel }} ›</span>
        </div>
      </div>
      <label class="deck-field deck-description">
        <span>请描述您要创建的演示文稿</span>
        <textarea :value="description" data-role="deck-description" rows="4"
          placeholder="添加一份概略提纲，或指定受众、风格和重点：“为新手用户创建一套演示文稿，采用大胆活泼的风格，注重分步说明。”"
          @input="emit('update:description', ($event.target as HTMLTextAreaElement).value)"></textarea>
      </label>
      <div v-if="outlineSupported !== false" class="deck-outline-row">
        <div class="deck-outline-text">
          <strong>检查幻灯片大纲</strong>
          <p>在创建演示文稿之前，请先预览并修改大纲。大纲草稿将在几分钟后准备就绪并显示在 Studio 中。</p>
        </div>
        <button type="button" class="deck-switch" :class="{ on: outlineFirst }" role="switch"
          :aria-checked="outlineFirst" data-role="deck-outline-toggle" aria-label="检查幻灯片大纲"
          @click="emit('update:outlineFirst', !outlineFirst)"><span aria-hidden="true">{{ outlineFirst ? "✓" : "" }}</span></button>
      </div>
      <footer class="deck-foot">
        <button type="button" data-action="later" @click="emit('close')">稍后生成</button>
        <button type="button" class="deck-primary" data-action="generate" :disabled="busy"
          @click="emit('generate')">立即生成</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.deck-overlay {
  position: fixed;
  inset: 0;
  z-index: 310;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 28px;
  background: rgba(15, 23, 42, 0.45);
}
.deck-panel {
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
.deck-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 18px; }
.deck-head h2 { display: flex; gap: 8px; align-items: center; margin: 0; font-size: 20px; }
.deck-close { border: 0; background: transparent; font-size: 18px; padding: 4px 8px; border-radius: 8px; cursor: pointer; color: var(--muted); }
.deck-close:hover { background: var(--hover); }
.deck-label { margin: 0 0 10px; font-size: 14px; font-weight: 600; }
.deck-formats { display: grid; grid-template-columns: 1fr 1fr; gap: 14px; margin-bottom: 18px; }
.deck-format {
  position: relative;
  display: grid;
  gap: 6px;
  padding: 16px 18px;
  border: 1px solid var(--line);
  border-radius: 14px;
  background: var(--bg-elev);
  color: var(--fg);
  text-align: left;
  cursor: pointer;
}
.deck-format strong { font-size: 15px; padding-right: 26px; }
.deck-format-blurb { color: var(--muted); font-size: 13px; line-height: 1.55; }
.deck-format-check {
  position: absolute;
  top: 14px;
  right: 14px;
  width: 22px;
  height: 22px;
  display: grid;
  place-items: center;
  border: 1px solid var(--line);
  border-radius: 50%;
  background: var(--panel);
  color: var(--on-accent);
  font-size: 13px;
}
.deck-format.selected { border-color: var(--accent); background: var(--accent-soft); }
.deck-format.selected .deck-format-check { border-color: var(--accent); background: var(--accent); }
.deck-row { display: flex; gap: 28px; margin-bottom: 16px; }
.deck-field { display: grid; gap: 8px; flex: 1; min-width: 0; }
.deck-field > span:first-child { font-size: 14px; font-weight: 600; }
.deck-field select {
  width: fit-content;
  min-width: 120px;
  padding: 8px 12px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
}
.deck-sources {
  width: fit-content;
  padding: 8px 14px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  font-size: 14px;
}
.deck-description textarea {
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
.deck-outline-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 18px;
  margin-top: 16px;
  padding: 14px 0 4px;
  border-top: 1px solid var(--line);
}
.deck-outline-text strong { display: block; font-size: 14px; margin-bottom: 4px; }
.deck-outline-text p { margin: 0; color: var(--muted); font-size: 13px; line-height: 1.55; }
.deck-switch {
  flex: none;
  width: 44px;
  height: 24px;
  display: grid;
  place-items: center;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  cursor: pointer;
  color: var(--on-accent);
  font-size: 12px;
}
.deck-switch span { width: 18px; height: 18px; display: grid; place-items: center; border-radius: 50%; background: var(--line); transform: translateX(-9px); transition: transform 0.15s ease, background 0.15s ease; }
.deck-switch.on { border-color: var(--accent); background: var(--accent); }
.deck-switch.on span { background: var(--panel); transform: translateX(9px); }
.deck-foot { display: flex; justify-content: flex-end; gap: 12px; margin-top: 20px; }
.deck-foot button {
  padding: 9px 20px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
  cursor: pointer;
}
.deck-foot button:hover:not(:disabled) { background: var(--hover); }
.deck-foot .deck-primary { border-color: var(--accent); background: var(--accent); color: var(--on-accent); font-weight: 600; }
.deck-foot button:disabled { opacity: 0.55; cursor: default; }
</style>
