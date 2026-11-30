<script setup lang="ts">
// 「公式」页签：当前公式详解卡 + 本论文里解释过的公式列表。
import FormulaCard from "./FormulaCard.vue";
import type { FormulaExplanation, FormulaLevel } from "../api";

defineProps<{
  current: FormulaExplanation | null;
  items: FormulaExplanation[];
  pending: { pdfPage: number; level: string } | null;
  error: string;
  loading: boolean;
}>();

const emit = defineEmits<{
  (e: "level", level: FormulaLevel): void;
  (e: "ask", payload: { latex: string; why: string; title: string }): void;
  (e: "save-note", explanation: FormulaExplanation): void;
  (e: "jump", pdfPage: number): void;
  (e: "delete", id: string): void;
  (e: "select", explanation: FormulaExplanation): void;
  (e: "retry"): void;
  (e: "cancel"): void;
}>();
</script>

<template>
  <section class="formula-panel" data-formula-panel>
    <p v-if="pending" class="state" data-role="formula-pending">
      正在解释第 {{ pending.pdfPage }} 页的公式（{{ pending.level === "intuition" ? "直觉版" : pending.level === "undergraduate" ? "本科版" : "严格版" }}）…
      <button type="button" data-action="cancel-formula" @click="emit('cancel')">取消</button>
    </p>
    <p v-else-if="error" class="state error" data-role="formula-error">
      {{ error }}
      <button type="button" data-action="retry-formula" @click="emit('retry')">重试</button>
    </p>
    <p v-else-if="!current && !items.length" class="state" data-role="formula-empty">
      还没有解释过公式。回到「论文」页签，点工具栏「解释公式」，在页面上框住一个公式即可。
    </p>

    <FormulaCard
      v-if="current"
      :explanation="current"
      @level="emit('level', $event)"
      @ask="emit('ask', $event)"
      @save-note="emit('save-note', $event)"
      @jump="emit('jump', $event)"
      @delete="emit('delete', $event)"
    />

    <details v-if="items.length > 1" class="history" data-role="formula-history">
      <summary>本文已解释的公式（{{ items.length }}）</summary>
      <ul>
        <li v-for="f in items" :key="f.id">
          <button
            type="button"
            class="history-item"
            :class="{ active: current?.id === f.id }"
            data-action="select-formula"
            @click="emit('select', f)"
          >
            <span class="page">p.{{ f.pdfPage }}</span>
            <span class="name">{{ f.title }}</span>
            <span class="lvl">{{ f.level === "intuition" ? "直觉" : f.level === "undergraduate" ? "本科" : "严格" }}</span>
          </button>
        </li>
      </ul>
    </details>

    <p v-if="loading" class="state dim">加载中…</p>
  </section>
</template>

<style scoped>
.formula-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  overflow-y: auto;
  color: var(--fg);
}
.state {
  margin: 0;
  color: var(--fg-dim);
}
.state.error {
  color: var(--danger);
}
.state button {
  margin-left: 8px;
  font-size: 11px;
  padding: 1px 8px;
  border: 1px solid var(--line);
  border-radius: 4px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.state.error button {
  margin-left: 8px;
  font-size: 11px;
  padding: 1px 8px;
  border: 1px solid var(--danger);
  border-radius: 4px;
  background: transparent;
  color: var(--danger);
  cursor: pointer;
}
.dim {
  color: var(--fg-dim);
}
.history summary {
  cursor: pointer;
  color: var(--fg-dim);
  font-size: 11px;
}
.history ul {
  list-style: none;
  margin: 6px 0 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.history-item {
  width: 100%;
  display: flex;
  align-items: baseline;
  gap: 8px;
  padding: 4px 6px;
  background: transparent;
  border: 1px solid transparent;
  border-radius: 4px;
  color: var(--fg);
  font: inherit;
  font-size: 12px;
  text-align: left;
  cursor: pointer;
}
.history-item:hover,
.history-item.active {
  border-color: var(--line);
  background: var(--bg-hover);
}
.history-item .page,
.history-item .lvl {
  color: var(--fg-dim);
  font-size: 11px;
  white-space: nowrap;
}
.history-item .name {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
