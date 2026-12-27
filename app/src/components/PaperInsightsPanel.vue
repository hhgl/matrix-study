<script setup lang="ts">
// AI overview of the active paper: TL;DR / problem / method / results /
// limitations / glossary. The backend caches it, so opening the tab twice
// costs one model call at most.
import type { PaperCard, PaperSummary } from "../api";
import { renderMarkdown, renderMathText } from "../lib/renderMarkdown";

const props = withDefaults(
  defineProps<{
    summary: PaperSummary | null;
    loading: boolean;
    error: string;
    card?: PaperCard | null;
    cardLoading?: boolean;
    cardError?: string;
  }>(),
  { card: null, cardLoading: false, cardError: "" },
);
defineEmits<{
  (e: "generate", force: boolean): void;
  (e: "deep-read"): void;
  (e: "generate-card", force: boolean): void;
}>();

const cardHtml = () => (props.card?.markdown ? renderMarkdown(props.card.markdown) : "");
</script>

<template>
  <div class="paper-insights" data-paper-insights>
    <div class="insights-head">
      <h2>论文速览</h2>
      <div class="insights-actions">
        <button type="button" class="secondary" data-action="deep-read-insights" @click="$emit('deep-read')">
          深读全文（技能）
        </button>
        <button
          type="button"
          class="secondary"
          :disabled="loading"
          data-action="generate-insights"
          @click="$emit('generate', summary !== null)"
        >
          {{ summary ? "重新生成" : "生成速览" }}
        </button>
      </div>
    </div>

    <p v-if="error" class="insights-error" data-role="insights-error">{{ error }}</p>
    <p v-if="loading" class="insights-loading" data-role="insights-loading">
      正在阅读论文，生成速览…
    </p>

    <template v-if="summary && !loading">
      <section class="block" data-role="insights-tldr">
        <h3>一句话</h3>
        <p v-html="renderMathText(summary.tldr || '原文未说明')" />
      </section>
      <section class="block" data-role="insights-problem">
        <h3>要解决的问题</h3>
        <p v-html="renderMathText(summary.problem || '原文未说明')" />
      </section>
      <section class="block" data-role="insights-method">
        <h3>核心方法</h3>
        <p v-html="renderMathText(summary.method || '原文未说明')" />
      </section>
      <section v-if="summary.results.length" class="block" data-role="insights-results">
        <h3>关键结果</h3>
        <ul>
          <li v-for="(item, i) in summary.results" :key="i" v-html="renderMathText(item)" />
        </ul>
      </section>
      <section v-if="summary.limitations.length" class="block" data-role="insights-limits">
        <h3>局限与未验证之处</h3>
        <ul>
          <li v-for="(item, i) in summary.limitations" :key="i" v-html="renderMathText(item)" />
        </ul>
      </section>
      <section v-if="summary.terms.length" class="block" data-role="insights-terms">
        <h3>术语表</h3>
        <table>
          <tr v-for="(term, i) in summary.terms" :key="i">
            <td class="term" v-html="renderMathText(term.term)" />
            <td v-html="renderMathText(term.meaning)" />
          </tr>
        </table>
      </section>
    </template>

    <p v-else-if="!loading && !error" class="insights-empty" data-role="insights-empty">
      点「生成速览」让 AI 读完这篇论文，给出问题、方法、结果、局限和术语表。
    </p>

    <section class="card-block" data-role="paper-card">
      <div class="insights-head">
        <h2>研读卡片</h2>
        <button
          type="button"
          class="secondary"
          :disabled="cardLoading"
          data-action="generate-card"
          @click="$emit('generate-card', !!card)"
        >
          {{ card ? "重新生成卡片" : "生成研读卡片" }}
        </button>
      </div>
      <p v-if="cardError" class="insights-error" data-role="card-error">{{ cardError }}</p>
      <p v-if="cardLoading" class="insights-loading" data-role="card-loading">
        正在按 16 节结构精读论文，生成研读卡片…
      </p>
      <article
        v-else-if="card?.markdown"
        class="card-markdown"
        data-role="card-markdown"
        v-html="cardHtml()"
      />
      <p v-else-if="!cardError" class="insights-empty" data-role="card-empty">
        生成 16 节研读卡片：基本信息、研究问题、方法拆解、公式与证据链、局限、批判分析与研究设想（只依据原文，标注章节出处）。
      </p>
    </section>
  </div>
</template>

<style scoped>
.paper-insights {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 14px 18px 24px;
  color: var(--fg);
  font-size: 13px;
  line-height: 1.65;
}
.insights-actions {
  display: flex;
  gap: 8px;
}
.insights-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}
.insights-head h2 {
  margin: 0;
  font-size: 14px;
}
.block {
  margin-bottom: 14px;
}
.block h3 {
  margin: 0 0 4px;
  font-size: 12px;
  color: var(--fg-dim);
  font-weight: 600;
}
.block p {
  margin: 0;
}
.block ul {
  margin: 0;
  padding-left: 18px;
}
.block table {
  border-collapse: collapse;
  width: 100%;
}
.block td {
  border-bottom: 1px solid var(--line);
  padding: 4px 8px 4px 0;
  vertical-align: top;
}
.block td.term {
  white-space: nowrap;
  color: var(--accent);
}
.insights-error {
  color: var(--danger);
}
.insights-loading,
.insights-empty {
  color: var(--fg-dim);
}
.card-block {
  margin-top: 22px;
  padding-top: 16px;
  border-top: 1px solid var(--line);
}
.card-markdown {
  font-size: 13px;
  line-height: 1.7;
}
.card-markdown :deep(h2) {
  margin: 16px 0 4px;
  font-size: 13px;
  color: var(--accent);
}
.card-markdown :deep(h2:first-child) {
  margin-top: 0;
}
.card-markdown :deep(h3) {
  margin: 10px 0 4px;
  font-size: 12px;
}
.card-markdown :deep(p) {
  margin: 4px 0;
}
.card-markdown :deep(ul),
.card-markdown :deep(ol) {
  margin: 4px 0;
  padding-left: 18px;
}
.card-markdown :deep(table) {
  border-collapse: collapse;
  width: 100%;
  margin: 6px 0;
}
.card-markdown :deep(td),
.card-markdown :deep(th) {
  border-bottom: 1px solid var(--line);
  padding: 4px 8px 4px 0;
  vertical-align: top;
}
.card-markdown :deep(blockquote) {
  margin: 6px 0;
  padding-left: 10px;
  border-left: 2px solid var(--line);
  color: var(--fg-dim);
}
</style>