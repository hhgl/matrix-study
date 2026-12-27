<script setup lang="ts">
// One captured frame and the derivation the vision model read from it.
// Rendered as a card: thumbnail (for checking the model's reading), the steps
// as Markdown+KaTeX, the symbols it used, and the jumps back to the video.
import { computed, ref, watch } from "vue";
import { resolveAsset, type Derivation } from "../api";
import { renderMarkdown, renderMathText } from "../lib/renderMarkdown";
import { formatClock } from "../lib/formatClock";

const props = defineProps<{ derivation: Derivation }>();
const emit = defineEmits<{
  (e: "jump", videoTime: number, pdfPage: number | null): void;
  (e: "ask", derivation: Derivation): void;
  (e: "delete", id: string): void;
}>();

const imageUrl = ref("");
const zoomed = ref(false);
const copied = ref<"latex" | "markdown" | "">("");

watch(
  () => props.derivation.imagePath,
  async (path) => {
    if (!path) {
      imageUrl.value = "";
      return;
    }
    try {
      imageUrl.value = await resolveAsset("derivation", path);
    } catch {
      imageUrl.value = "";
    }
  },
  { immediate: true },
);

const timeLabel = computed(() => formatClock(props.derivation.videoTime));

const confidenceLabel = computed(() => {
  switch (props.derivation.confidence) {
    case "high":
      return "识别清晰";
    case "low":
      return "识别存疑，请对照原图";
    default:
      return "识别一般";
  }
});

/** Returns the step's formula as block math, adding delimiters when the model
 *  omitted them (the prompt asks for $…$, but models slip). */
function latexBlock(latex: string): string {
  const text = latex.trim();
  if (!text) return "";
  if (text.includes("$")) return text;
  return `$$\n${text}\n$$`;
}

function symbolHtml(name: string): string {
  const text = name.trim();
  if (!text) return "";
  return renderMarkdown(text.includes("$") ? text : `$${text}$`);
}

function stepHtml(text: string, latex: string): string {
  const parts: string[] = [];
  if (text.trim()) parts.push(renderMarkdown(text));
  const formula = latexBlock(latex);
  if (formula) parts.push(renderMarkdown(formula));
  return parts.join("");
}

const markdown = computed(() => {
  const d = props.derivation;
  const lines: string[] = [`### ${d.title}`];
  if (d.summary) lines.push(d.summary);
  d.steps.forEach((step, index) => {
    lines.push(`${index + 1}. ${step.text}`.trim());
    if (step.latex) lines.push(`$$\n${step.latex}\n$$`);
  });
  if (d.result) lines.push(`**结论**：$${d.result}$`);
  if (d.symbols.length > 0) {
    lines.push("| 符号 | 含义 |", "| --- | --- |");
    for (const symbol of d.symbols) {
      lines.push(`| $${symbol.name}$ | ${symbol.meaning} |`);
    }
  }
  return lines.join("\n");
});

async function copy(kind: "latex" | "markdown") {
  const text =
    kind === "latex"
      ? props.derivation.steps
          .map((s) => s.latex)
          .filter(Boolean)
          .join("\n\n")
      : markdown.value;
  try {
    await navigator.clipboard.writeText(text);
    copied.value = kind;
    setTimeout(() => {
      if (copied.value === kind) copied.value = "";
    }, 1500);
  } catch {
    copied.value = "";
  }
}
</script>

<template>
  <article class="card" :data-derivation-id="derivation.id">
    <header class="head">
      <button
        v-if="imageUrl"
        type="button"
        class="thumb"
        data-action="zoom-frame"
        :title="zoomed ? '收起原图' : '查看原图'"
        @click="zoomed = !zoomed"
      >
        <img :src="imageUrl" alt="视频截图" />
      </button>
      <div class="head-text">
        <h3 class="title" v-html="renderMathText(derivation.title)" />
        <p v-if="derivation.summary" class="summary" v-html="renderMathText(derivation.summary)" />
        <div class="meta">
          <button
            type="button"
            class="chip"
            data-action="jump"
            :title="`跳到 ${timeLabel}`"
            @click="emit('jump', derivation.videoTime, derivation.pdfPage)"
          >
            {{ timeLabel }}
          </button>
          <span v-if="derivation.section" class="chip static">§{{ derivation.section }}</span>
          <span v-if="derivation.pdfPage" class="chip static">p.{{ derivation.pdfPage }}</span>
          <span class="chip static" :class="`confidence-${derivation.confidence}`">
            {{ confidenceLabel }}
          </span>
        </div>
      </div>
    </header>

    <img v-if="zoomed && imageUrl" class="full-frame" :src="imageUrl" alt="视频截图" />

    <ol v-if="derivation.steps.length" class="steps">
      <li v-for="(step, index) in derivation.steps" :key="index">
        <!-- eslint-disable-next-line vue/no-v-html -->
        <div class="step-body" v-html="stepHtml(step.text, step.latex)" />
      </li>
    </ol>
    <p v-else class="empty-frame">这一帧没有识别到推导步骤。</p>

    <div v-if="derivation.result" class="result">
      <span class="result-label">结论</span>
      <!-- eslint-disable-next-line vue/no-v-html -->
      <div class="step-body" v-html="stepHtml('', derivation.result)" />
    </div>

    <table v-if="derivation.symbols.length" class="symbols">
      <tbody>
        <tr v-for="symbol in derivation.symbols" :key="symbol.name">
          <!-- eslint-disable-next-line vue/no-v-html -->
          <td class="symbol-name" v-html="symbolHtml(symbol.name)" />
          <td class="symbol-meaning" v-html="renderMathText(symbol.meaning)" />
        </tr>
      </tbody>
    </table>

    <footer class="actions">
      <button type="button" data-action="copy-latex" @click="copy('latex')">
        {{ copied === "latex" ? "已复制" : "复制 LaTeX" }}
      </button>
      <button type="button" data-action="copy-markdown" @click="copy('markdown')">
        {{ copied === "markdown" ? "已复制" : "复制 Markdown" }}
      </button>
      <button type="button" data-action="ask" @click="emit('ask', derivation)">追问</button>
      <button
        type="button"
        class="danger"
        data-action="delete"
        @click="emit('delete', derivation.id)"
      >
        删除
      </button>
      <span class="model">{{ derivation.model }}</span>
    </footer>
  </article>
</template>

<style scoped>
.card {
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--bg-elev);
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.head {
  display: flex;
  gap: 10px;
}

.thumb {
  flex: 0 0 auto;
  width: 96px;
  height: 54px;
  padding: 0;
  border: 1px solid var(--line);
  border-radius: 4px;
  overflow: hidden;
  background: #000;
  cursor: zoom-in;
}

.thumb img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}

.head-text {
  min-width: 0;
}

.title {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--fg);
}

.summary {
  margin: 2px 0 0;
  font-size: 11px;
  color: var(--fg-dim);
}

.meta {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin-top: 6px;
}

.chip {
  font-size: 10px;
  padding: 1px 6px;
  border-radius: 10px;
  border: 1px solid var(--line);
  background: transparent;
  color: var(--fg-dim);
  font-variant-numeric: tabular-nums;
}

button.chip {
  cursor: pointer;
}

button.chip:hover {
  color: var(--fg);
  border-color: var(--accent);
}

.confidence-low {
  color: var(--danger);
  border-color: var(--danger);
}

.full-frame {
  width: 100%;
  border-radius: 4px;
  border: 1px solid var(--line);
}

.steps {
  margin: 0;
  padding-left: 18px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  color: var(--fg);
}

.step-body :deep(p) {
  margin: 0;
}

.step-body :deep(.katex-display) {
  margin: 4px 0;
  overflow-x: auto;
  overflow-y: hidden;
}

.result {
  border-top: 1px dashed var(--line);
  padding-top: 6px;
  font-size: 12px;
}

.result-label {
  font-size: 10px;
  color: var(--fg-dim);
  margin-right: 6px;
}

.symbols {
  border-collapse: collapse;
  font-size: 11px;
  color: var(--fg-dim);
}

.symbols td {
  border-top: 1px solid var(--line);
  padding: 2px 8px 2px 0;
}

.symbol-name {
  color: var(--fg);
  font-variant-numeric: tabular-nums;
}

.actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  border-top: 1px solid var(--line);
  padding-top: 6px;
}

.actions button {
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 4px;
  border: 1px solid var(--line);
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}

.actions button:hover {
  color: var(--fg);
  border-color: var(--accent);
}

.actions .danger:hover {
  color: var(--danger);
  border-color: var(--danger);
}

.model {
  margin-left: auto;
  font-size: 10px;
  color: var(--fg-dim);
}

.empty-frame {
  margin: 0;
  font-size: 12px;
  color: var(--fg-dim);
}
</style>
