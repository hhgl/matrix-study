<script setup lang="ts">
// NotebookLM-style "创建报告" dialog: format (interactive / document) and an
// editable report template card.

import { ref } from "vue";
import type { ReportFormat } from "../lib/studio";

defineProps<{
  format: ReportFormat;
  template: string;
  templateDescription: string;
  busy?: boolean;
}>();
const emit = defineEmits<{
  "update:format": [value: ReportFormat];
  "update:template": [value: string];
  "update:templateDescription": [value: string];
  close: [];
  generate: [];
}>();

const FORMATS: { value: ReportFormat; title: string; blurb: string; badge?: string }[] = [
  {
    value: "interactive",
    title: "互动式",
    blurb: "包含嵌入式“Studio”内容的互动式报告",
    badge: "新功能！",
  },
  { value: "document", title: "文档", blurb: "结构化纯文本文档" },
];

const editing = ref(false);
</script>

<template>
  <div class="report-overlay" data-role="report-dialog" role="dialog" aria-modal="true"
    aria-label="创建报告" @click.self="emit('close')">
    <section class="report-panel">
      <header class="report-head">
        <h2><span aria-hidden="true">📄</span> 创建报告</h2>
        <button type="button" class="report-close" data-action="close-dialog" aria-label="关闭"
          @click="emit('close')">✕</button>
      </header>
      <p class="report-label">格式</p>
      <div class="report-formats" role="radiogroup" aria-label="格式">
        <button v-for="item in FORMATS" :key="item.value" type="button" class="report-format"
          :class="{ selected: format === item.value }" role="radio" :aria-checked="format === item.value"
          :data-value="item.value" data-role="report-format"
          @click="emit('update:format', item.value)">
          <span class="report-format-check" aria-hidden="true">{{ format === item.value ? "✓" : "" }}</span>
          <strong>{{ item.title }}<em v-if="item.badge" class="report-badge">{{ item.badge }}</em></strong>
          <span class="report-format-blurb">{{ item.blurb }}</span>
        </button>
      </div>
      <p class="report-label">模板</p>
      <div class="report-template" :class="{ editing }" data-role="report-template">
        <template v-if="!editing">
          <div class="report-template-text">
            <strong>{{ template }}</strong>
            <p>{{ templateDescription }}</p>
          </div>
          <button type="button" class="report-edit" data-action="edit-template" aria-label="编辑模板"
            title="编辑模板" @click="editing = true">✎</button>
        </template>
        <template v-else>
          <label class="report-edit-field">
            <span>模板名称</span>
            <input :value="template" data-role="report-template-name"
              @input="emit('update:template', ($event.target as HTMLInputElement).value)" />
          </label>
          <label class="report-edit-field">
            <span>模板说明</span>
            <textarea :value="templateDescription" data-role="report-template-description" rows="3"
              @input="emit('update:templateDescription', ($event.target as HTMLTextAreaElement).value)"></textarea>
          </label>
          <button type="button" class="report-edit-done" data-action="save-template"
            @click="editing = false">完成</button>
        </template>
      </div>
      <footer class="report-foot">
        <button type="button" data-action="later" @click="emit('close')">稍后生成</button>
        <button type="button" class="report-primary" data-action="generate" :disabled="busy"
          @click="emit('generate')">立即生成</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.report-overlay {
  position: fixed;
  inset: 0;
  z-index: 310;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 28px;
  background: rgba(15, 23, 42, 0.45);
}
.report-panel {
  width: min(860px, 96vw);
  max-height: 92vh;
  overflow: auto;
  padding: 26px 30px 22px;
  border: 1px solid var(--line);
  border-radius: 18px;
  background: var(--panel);
  color: var(--fg);
  box-shadow: 0 24px 64px rgb(0 0 0 / 28%);
}
.report-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 20px; }
.report-head h2 { display: flex; gap: 8px; align-items: center; margin: 0; font-size: 20px; }
.report-close { border: 0; background: transparent; font-size: 18px; padding: 4px 8px; border-radius: 8px; cursor: pointer; color: var(--muted); }
.report-close:hover { background: var(--hover); }
.report-label { margin: 0 0 10px; font-size: 14px; font-weight: 600; }
.report-formats { display: grid; grid-template-columns: 1fr 1fr; gap: 14px; margin-bottom: 20px; }
.report-format {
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
.report-format strong { display: flex; align-items: center; gap: 8px; font-size: 15px; padding-right: 26px; }
.report-badge {
  font-style: normal;
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
}
.report-format-blurb { color: var(--muted); font-size: 13px; line-height: 1.55; }
.report-format-check {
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
.report-format.selected { border-color: var(--accent); background: var(--accent-soft); }
.report-format.selected .report-format-check { border-color: var(--accent); background: var(--accent); }
.report-template {
  display: flex;
  align-items: flex-start;
  gap: 14px;
  width: fit-content;
  max-width: 100%;
  padding: 16px 18px;
  border: 1px solid var(--line);
  border-radius: 14px;
  background: var(--accent-soft);
  margin-bottom: 20px;
}
.report-template.editing { width: 100%; flex-direction: column; box-sizing: border-box; }
.report-template-text { max-width: 420px; }
.report-template-text strong { display: block; font-size: 15px; margin-bottom: 6px; }
.report-template-text p { margin: 0; color: var(--muted); font-size: 13px; line-height: 1.55; }
.report-edit {
  flex: none;
  width: 34px;
  height: 34px;
  display: grid;
  place-items: center;
  border: 0;
  border-radius: 50%;
  background: var(--panel);
  color: var(--muted);
  font-size: 14px;
  cursor: pointer;
}
.report-edit:hover { background: var(--hover); color: var(--fg); }
.report-edit-field { display: grid; gap: 6px; }
.report-edit-field span { font-size: 13px; font-weight: 600; }
.report-edit-field input, .report-edit-field textarea {
  width: 100%;
  box-sizing: border-box;
  padding: 8px 12px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--panel);
  color: var(--fg);
  font-size: 14px;
  line-height: 1.5;
  resize: vertical;
}
.report-edit-done {
  padding: 7px 16px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--panel);
  color: var(--fg);
  font-size: 13px;
  cursor: pointer;
  align-self: flex-end;
}
.report-foot { display: flex; justify-content: flex-end; gap: 12px; margin-top: 6px; }
.report-foot button {
  padding: 9px 20px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 14px;
  cursor: pointer;
}
.report-foot button:hover:not(:disabled) { background: var(--hover); }
.report-foot .report-primary { border-color: var(--accent); background: var(--accent); color: var(--on-accent); font-weight: 600; }
.report-foot button:disabled { opacity: 0.55; cursor: default; }
</style>
