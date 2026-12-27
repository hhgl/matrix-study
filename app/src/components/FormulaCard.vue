<script setup lang="ts">
// One explained formula: the crop (to check what the model actually saw), the
// LaTeX it read, and five collapsible sections — 直觉 / 符号表 / 推导 /
// 前置知识 / 易错点·自测 — with a depth switch (直觉 / 本科 / 严格).
import { computed, reactive, ref, watch } from "vue";
import { resolveAsset, type FormulaExplanation, type FormulaLevel } from "../api";
import { renderMarkdown, renderMathText } from "../lib/renderMarkdown";

const props = defineProps<{ explanation: FormulaExplanation }>();
const emit = defineEmits<{
  (e: "level", level: FormulaLevel): void;
  (e: "ask", payload: { latex: string; why: string; title: string }): void;
  (e: "save-note", explanation: FormulaExplanation): void;
  (e: "jump", pdfPage: number): void;
  (e: "delete", id: string): void;
}>();

const LEVEL_LABELS: Array<{ value: FormulaLevel; label: string }> = [
  { value: "intuition", label: "直觉" },
  { value: "undergraduate", label: "本科" },
  { value: "rigorous", label: "严格" },
];

const open = reactive({
  overview: true,
  intuition: true,
  symbols: true,
  steps: false,
  prerequisites: false,
  pitfalls: false,
});

const imageUrl = ref("");
watch(
  () => props.explanation.imagePath,
  async (path) => {
    imageUrl.value = "";
    if (!path) return;
    try {
      imageUrl.value = await resolveAsset("formula", path);
    } catch {
      imageUrl.value = "";
    }
  },
  { immediate: true },
);

const confidenceLabel = computed(() => {
  switch (props.explanation.confidence) {
    case "high":
      return "识别清晰";
    case "low":
      return "识别存疑，请对照原图";
    default:
      return "识别一般";
  }
});

function toggle(section: keyof typeof open) {
  open[section] = !open[section];
}

function mathHtml(latex: string): string {
  const text = latex.trim();
  if (!text) return "";
  return renderMarkdown(text.includes("$") ? text : `$$\n${text}\n$$`);
}

function textHtml(text: string | undefined): string {
  return renderMarkdown(text ?? "");
}

function askStep(step: { latex: string; why: string; title: string }) {
  emit("ask", { latex: step.latex, why: step.why, title: step.title });
}

/** Markdown export: everything a reader needs to review the formula offline. */
function toMarkdown(): string {
  const e = props.explanation;
  const lines: string[] = [`### ${e.title}`, "", `$$${e.latex}$$`, ""];
  if (e.intuition) lines.push(`**直觉**：${e.intuition}`, "");
  if (e.symbols.length) {
    lines.push("| 符号 | 含义 | 类型 |", "| --- | --- | --- |");
    for (const s of e.symbols) lines.push(`| $${s.symbol}$ | ${s.meaning} | ${s.kind ?? ""} |`);
    lines.push("");
  }
  if (e.steps.length) {
    lines.push("**推导**", "");
    e.steps.forEach((s, i) => {
      lines.push(`${i + 1}. ${s.title}  $${s.latex}$  `, `   - 为什么：${s.why}`);
    });
    lines.push("");
  }
  if (e.prerequisites.length) {
    lines.push("**前置知识**", "");
    for (const p of e.prerequisites) lines.push(`- **${p.concept}**：${p.oneLiner}（${p.whyHere}）`);
    lines.push("");
  }
  if (e.pitfalls.length) {
    lines.push("**易错点**", "");
    for (const p of e.pitfalls) lines.push(`- ${p}`);
    lines.push("");
  }
  if (e.check.question) {
    lines.push(`**自测**：${e.check.question}`, "", `<details><summary>答案</summary>${e.check.answer}</details>`, "");
  }
  return lines.join("\n");
}

const copied = ref("");
async function copy(kind: "latex" | "markdown") {
  const text = kind === "latex" ? props.explanation.latex : toMarkdown();
  try {
    await navigator.clipboard.writeText(text);
    copied.value = kind;
    window.setTimeout(() => (copied.value = ""), 1200);
  } catch {
    /* clipboard unavailable */
  }
}
</script>

<template>
  <article class="formula-card" data-role="formula-card">
    <header class="head">
      <div class="title-block">
        <h3 class="title" v-html="renderMathText(explanation.title)" />
        <span class="meta">
          p.{{ explanation.pdfPage }}
          <span class="badge" :class="'conf-' + explanation.confidence">{{ confidenceLabel }}</span>
          <span v-if="explanation.level === 'intuition'" class="badge level">直觉版</span>
          <span v-else-if="explanation.level === 'undergraduate'" class="badge level">本科版</span>
          <span v-else class="badge level">严格版</span>
        </span>
      </div>
      <div class="levels" role="tablist" aria-label="讲解深度">
        <button
          v-for="l in LEVEL_LABELS"
          :key="l.value"
          type="button"
          role="tab"
          :class="{ active: explanation.level === l.value }"
          :aria-selected="explanation.level === l.value"
          :data-level="l.value"
          @click="emit('level', l.value)"
        >{{ l.label }}</button>
      </div>
    </header>

    <section class="fold" :class="{ open: open.overview }" data-role="fold-overview">
      <button
        type="button"
        class="fold-head"
        data-action="toggle-overview"
        :aria-expanded="open.overview"
        @click="toggle('overview')"
      >
        <span class="chev">▸</span><span class="name">原图与公式</span>
        <span class="hint">{{ open.overview ? "点击收起" : "点击展开" }}</span>
      </button>
      <div v-if="open.overview" class="overview-body" data-role="formula-overview">
        <div v-if="imageUrl" class="crop" data-role="formula-crop">
          <img :src="imageUrl" alt="公式截图" />
        </div>
        <div class="latex" data-role="formula-latex" v-html="mathHtml(explanation.latex)" />
      </div>
    </section>

    <section class="fold" :class="{ open: open.intuition }" data-role="fold-intuition">
      <button type="button" class="fold-head" data-action="toggle-intuition" @click="toggle('intuition')">
        <span class="chev">▸</span><span class="name">直觉</span>
      </button>
      <div v-if="open.intuition" class="body prose" data-role="formula-intuition" v-html="textHtml(explanation.intuition)" />
    </section>

    <section class="fold" :class="{ open: open.symbols }" data-role="fold-symbols">
      <button type="button" class="fold-head" data-action="toggle-symbols" @click="toggle('symbols')">
        <span class="chev">▸</span><span class="name">符号表</span>
        <span class="hint">{{ explanation.symbols.length }} 个符号</span>
      </button>
      <table v-if="open.symbols" class="symbols" data-role="formula-symbols">
        <thead><tr><th>符号</th><th>含义</th><th>类型</th></tr></thead>
        <tbody>
          <tr v-for="s in explanation.symbols" :key="s.symbol">
            <td v-html="mathHtml('$' + s.symbol + '$')" />
            <td v-html="textHtml(s.meaning)" />
            <td class="kind" v-html="textHtml(s.kind)" />
          </tr>
        </tbody>
      </table>
    </section>

    <section class="fold" :class="{ open: open.steps }" data-role="fold-steps">
      <button type="button" class="fold-head" data-action="toggle-steps" @click="toggle('steps')">
        <span class="chev">▸</span><span class="name">推导</span>
        <span class="hint">{{ explanation.steps.length ? explanation.steps.length + ' 步' : '直觉版不展开推导，切到「本科」查看' }}</span>
      </button>
      <ol v-if="open.steps && explanation.steps.length" class="steps" data-role="formula-steps">
        <li v-for="(s, i) in explanation.steps" :key="i">
          <div class="step-head">
            <span class="step-title"><template>{{ i + 1 }}. </template><span v-html="renderMathText(s.title)" /></span>
            <button type="button" class="ask" data-action="ask-step" @click="askStep(s)">追问这一步</button>
          </div>
          <div class="latex" v-html="mathHtml(s.latex)" />
          <p class="why" v-html="renderMathText(s.why)" />
        </li>
      </ol>
      <p v-else-if="open.steps" class="body dim">直觉版只讲"在做什么"。切到「本科」或「严格」可看到带理由的逐步推导。</p>
    </section>

    <section class="fold" :class="{ open: open.prerequisites }" data-role="fold-prerequisites">
      <button type="button" class="fold-head" data-action="toggle-prerequisites" @click="toggle('prerequisites')">
        <span class="chev">▸</span><span class="name">前置知识</span>
        <span class="hint">{{ explanation.prerequisites.length }} 个概念</span>
      </button>
      <ul v-if="open.prerequisites" class="prereq" data-role="formula-prerequisites">
        <li v-for="p in explanation.prerequisites" :key="p.concept">
          <strong v-html="renderMathText(p.concept)" />：<span v-html="renderMathText(p.oneLiner)" />
          <span class="dim">（这里用到：<span v-html="renderMathText(p.whyHere)" />）</span>
        </li>
      </ul>
    </section>

    <section class="fold" :class="{ open: open.pitfalls }" data-role="fold-pitfalls">
      <button type="button" class="fold-head" data-action="toggle-pitfalls" @click="toggle('pitfalls')">
        <span class="chev">▸</span><span class="name">易错点 · 自测</span>
        <span class="hint">{{ explanation.pitfalls.length }} 条</span>
      </button>
      <div v-if="open.pitfalls" class="body" data-role="formula-pitfalls">
        <ul class="pitfalls">
          <li v-for="(p, i) in explanation.pitfalls" :key="i" v-html="renderMathText(p)" />
        </ul>
        <div v-if="explanation.check.question" class="check">
          <p class="q" v-html="renderMathText(explanation.check.question)" />
          <details>
            <summary data-action="show-answer">查看答案</summary>
            <p class="a" v-html="renderMathText(explanation.check.answer)" />
          </details>
        </div>
      </div>
    </section>

    <footer class="foot">
      <button type="button" data-action="copy-latex" @click="copy('latex')">
        {{ copied === 'latex' ? '已复制' : '复制 LaTeX' }}
      </button>
      <button type="button" data-action="copy-markdown" @click="copy('markdown')">
        {{ copied === 'markdown' ? '已复制' : '复制讲解' }}
      </button>
      <button type="button" data-action="save-as-note" @click="emit('save-note', explanation)">存为笔记</button>
      <button type="button" data-action="jump-page" @click="emit('jump', explanation.pdfPage)">跳回 p.{{ explanation.pdfPage }}</button>
      <span class="spacer" />
      <button type="button" class="danger" data-action="delete-formula" @click="emit('delete', explanation.id)">删除</button>
    </footer>
  </article>
</template>

<style scoped>
.formula-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--line);
  border-left: 3px solid var(--accent);
  border-radius: 6px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 12.5px;
  line-height: 1.6;
}
.head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}
.title {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
}
.meta {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--fg-dim);
  font-size: 11px;
}
.badge {
  padding: 0 6px;
  border-radius: 999px;
  border: 1px solid var(--line);
  color: var(--fg-dim);
}
.badge.conf-low {
  border-color: var(--danger);
  color: var(--danger);
}
.badge.level {
  border-color: var(--accent);
  color: var(--accent);
}
.levels {
  display: inline-flex;
  border: 1px solid var(--line);
  border-radius: 5px;
  overflow: hidden;
}
.levels button {
  padding: 2px 8px;
  font-size: 11px;
  background: transparent;
  border: none;
  color: var(--fg-dim);
  cursor: pointer;
}
.levels button.active {
  background: var(--accent-soft);
  color: var(--accent);
}
.crop img {
  max-width: 100%;
  max-height: 140px;
  border: 1px solid var(--line);
  border-radius: 4px;
  display: block;
}
.latex {
  padding: 6px 8px;
  background: var(--bg);
  border-radius: 4px;
  overflow-x: auto;
}
.fold {
  border-top: 1px solid var(--line);
}
.overview-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-bottom: 8px;
}
.fold-head {
  width: 100%;
  display: flex;
  align-items: baseline;
  gap: 6px;
  padding: 5px 0;
  background: transparent;
  border: none;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.chev {
  color: var(--fg-dim);
  font-size: 10px;
  transition: transform 0.12s ease;
}
.fold.open .chev {
  transform: rotate(90deg);
}
.name {
  font-size: 11px;
  font-weight: 600;
}
.hint {
  flex: 1;
  color: var(--fg-dim);
  font-size: 11px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.body {
  margin: 0 0 6px;
}
.prose {
  white-space: pre-wrap;
}
.dim {
  color: var(--fg-dim);
}
.symbols {
  width: 100%;
  border-collapse: collapse;
  margin-bottom: 6px;
  font-size: 12px;
}
.symbols th,
.symbols td {
  text-align: left;
  padding: 3px 6px;
  border-bottom: 1px solid var(--line);
}
.symbols .kind {
  color: var(--fg-dim);
}
.steps {
  margin: 0 0 6px;
  padding-left: 0;
  list-style: none;
}
.steps li {
  padding: 4px 0;
  border-bottom: 1px dashed var(--line);
}
.step-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.step-title {
  font-weight: 600;
}
.ask {
  font-size: 11px;
  padding: 1px 6px;
  border: 1px solid var(--accent);
  border-radius: 4px;
  background: var(--accent-soft);
  color: var(--accent);
  cursor: pointer;
}
.why {
  margin: 4px 0 0;
  color: var(--fg-dim);
}
.prereq,
.pitfalls {
  margin: 0 0 6px;
  padding-left: 16px;
}
.check {
  margin-top: 4px;
  padding: 6px 8px;
  border: 1px dashed var(--line);
  border-radius: 4px;
}
.check .q {
  margin: 0 0 4px;
}
.check summary {
  cursor: pointer;
  color: var(--accent);
}
.foot {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  border-top: 1px solid var(--line);
  padding-top: 6px;
}
.foot button {
  font-size: 11px;
  padding: 2px 8px;
  border: 1px solid var(--line);
  border-radius: 4px;
  background: transparent;
  color: var(--fg);
  cursor: pointer;
}
.foot button.danger {
  color: var(--danger);
}
.spacer {
  flex: 1;
}
</style>
