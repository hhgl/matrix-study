<script setup lang="ts">
// Whole-paper bilingual reader (对照读本): a block-by-block aligned view of
// the paper's stored text layer plus captions, equations, and images
// extracted from the PDF. The backend owns the generation/caching; this
// component only loads, generates with progress, and exports the bundle.
import { ref, watch } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import {
  exportReader,
  generateReader,
  loadReader,
  resolveAsset,
  type ReaderBlock,
  type ReaderBundle,
  type ReaderEvent,
  type ReaderFigure,
} from "../api";

const props = defineProps<{ courseId: string }>();
const emit = defineEmits<{ (e: "jump", page: number): void }>();

const bundle = ref<ReaderBundle | null>(null);
const loading = ref(false);
const generating = ref(false);
const error = ref("");
const progress = ref<ReaderEvent | null>(null);
const figureUrls = ref<Record<string, string>>({});
const exportMessage = ref("");
const exportError = ref("");
let loadSeq = 0;

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

async function resolveFigures(next: ReaderBundle | null) {
  if (!next) {
    figureUrls.value = {};
    return;
  }
  const urls: Record<string, string> = {};
  for (const figure of next.figures) {
    if (!figure.image_path) continue;
    try {
      urls[figure.image_path] = await resolveAsset("reader", `data/reader/${figure.image_path}`);
    } catch {
      /* the figure card still renders its caption without the picture */
    }
  }
  figureUrls.value = urls;
}

async function load() {
  const seq = ++loadSeq;
  error.value = "";
  exportMessage.value = "";
  exportError.value = "";
  bundle.value = null;
  figureUrls.value = {};
  if (!props.courseId) return;
  loading.value = true;
  try {
    const next = await loadReader(props.courseId);
    if (seq !== loadSeq) return;
    bundle.value = next;
    await resolveFigures(next);
  } catch (e) {
    if (seq === loadSeq) error.value = errorText(e);
  } finally {
    if (seq === loadSeq) loading.value = false;
  }
}

async function generate(force: boolean) {
  if (!props.courseId || generating.value) return;
  generating.value = true;
  error.value = "";
  exportMessage.value = "";
  exportError.value = "";
  progress.value = { stage: "prepare", message: "准备生成对照读本…", done: 0, total: 0, blockId: "", text: "" };
  try {
    const next = await generateReader(props.courseId, force, (event) => {
      progress.value = event;
    });
    bundle.value = next;
    await resolveFigures(next);
  } catch (e) {
    error.value = errorText(e);
  } finally {
    generating.value = false;
    progress.value = null;
  }
}

async function exportBundle() {
  if (!props.courseId || !bundle.value) return;
  exportMessage.value = "";
  exportError.value = "";
  try {
    const dir = await open({ directory: true, multiple: false, title: "选择导出对照读本的文件夹" });
    if (!dir || Array.isArray(dir)) return;
    const count = await exportReader(String(dir), props.courseId);
    exportMessage.value = `已导出 ${count} 个文件到 ${dir}`;
  } catch (e) {
    exportError.value = errorText(e);
  }
}

function figureFor(block: ReaderBlock): ReaderFigure | null {
  if (block.type !== "caption" || !bundle.value) return null;
  const ref = block.refs.find((item) => item.startsWith("F"));
  if (!ref) return null;
  return bundle.value.figures.find((figure) => figure.id === ref) ?? null;
}

function equationNumber(block: ReaderBlock): string | null {
  if (!bundle.value) return null;
  return bundle.value.equations.find((equation) => equation.id === block.id)?.equation_number ?? null;
}

function progressPercent(): number {
  const current = progress.value;
  if (!current || !current.total) return 0;
  return Math.min(100, Math.round((current.done / current.total) * 100));
}

watch(() => props.courseId, load, { immediate: true });
</script>

<template>
  <section class="reader-panel" data-role="reader-panel">
    <header class="reader-head">
      <div class="reader-heading">
        <h2>对照读本</h2>
        <p v-if="bundle" class="reader-meta" data-role="reader-meta">
          {{ bundle.paper.title }}
          <span v-if="bundle.paper.venue"> · {{ bundle.paper.venue }}</span>
          <span v-if="bundle.model"> · {{ bundle.model }}</span>
          <span v-if="bundle.draft" class="reader-badge" data-role="reader-draft">草稿</span>
        </p>
      </div>
      <div class="reader-actions">
        <button
          type="button"
          class="secondary"
          data-action="reader-generate"
          :disabled="loading || generating || !courseId"
          @click="generate(false)"
        >
          {{ bundle ? "重新生成" : "生成对照读本" }}
        </button>
        <button
          v-if="bundle"
          type="button"
          class="secondary"
          data-action="reader-force"
          :disabled="generating || !courseId"
          @click="generate(true)"
        >
          全部重译
        </button>
        <button
          v-if="bundle"
          type="button"
          class="secondary"
          data-action="reader-export"
          :disabled="generating"
          @click="exportBundle"
        >
          导出
        </button>
      </div>
    </header>

    <p v-if="loading" class="reader-loading" data-role="reader-loading">正在读取对照读本…</p>
    <div v-if="progress" class="reader-progress" data-role="reader-progress">
      <p class="reader-progress-text">{{ progress.message }}</p>
      <div class="reader-progress-bar">
        <div class="reader-progress-fill" :style="{ width: `${progressPercent()}%` }"></div>
      </div>
      <p v-if="progress.total" class="reader-progress-count">{{ progress.done }} / {{ progress.total }}</p>
    </div>
    <p v-if="error" class="reader-error" data-role="reader-error">{{ error }}</p>
    <p v-if="exportError" class="reader-error" data-role="reader-export-error">{{ exportError }}</p>
    <p v-if="exportMessage" class="reader-exported" data-role="reader-exported">{{ exportMessage }}</p>

    <div v-if="!bundle && !loading && !generating" class="reader-empty" data-role="reader-empty">
      <p>
        生成后会按「原文 / 中文」逐块对照全文，并附上图注、公式与从 PDF 中提取的内嵌图片。
        已在知识库里的其他页面不受影响。
      </p>
      <button
        type="button"
        data-action="reader-generate-empty"
        :disabled="!courseId"
        @click="generate(false)"
      >
        生成对照读本
      </button>
    </div>

    <div v-if="bundle" class="reader-body" data-role="reader-body">
      <article
        v-for="block in bundle.blocks"
        :key="block.id"
        class="reader-block"
        :class="`kind-${block.type}`"
        :data-block-id="block.id"
      >
        <template v-if="block.type === 'heading'">
          <h3 class="reader-heading-text">{{ block.original_text }}</h3>
          <p v-if="block.translation" class="reader-zh">{{ block.translation }}</p>
        </template>

        <template v-else-if="block.type === 'caption' && figureFor(block)">
          <div class="reader-figure" :data-figure-id="figureFor(block)!.id">
            <figure v-if="figureFor(block)!.image_path && figureUrls[figureFor(block)!.image_path!]">
              <img
                :src="figureUrls[figureFor(block)!.image_path!]"
                :alt="figureFor(block)!.alt_text"
              />
            </figure>
            <p v-else class="reader-figure-missing">未提取到图片，请参见 PDF 原页。</p>
            <h3>{{ figureFor(block)!.alt_text }} · {{ block.translation || block.original_text }}</h3>
            <p class="reader-caption-original">{{ block.original_text }}</p>
            <p v-if="block.translation" class="reader-zh">{{ block.translation }}</p>
          </div>
        </template>

        <template v-else-if="block.type === 'equation'">
          <p class="reader-equation">
            <span class="reader-equation-latex">{{ block.original_text }}</span>
            <span v-if="equationNumber(block)" class="reader-equation-number">
              ({{ equationNumber(block) }})
            </span>
          </p>
        </template>

        <template v-else>
          <p class="reader-original">{{ block.original_text }}</p>
          <p v-if="block.translation" class="reader-zh">{{ block.translation }}</p>
        </template>

        <button
          type="button"
          class="reader-page-hit"
          data-action="reader-jump-page"
          :title="`跳到 PDF 第 ${block.page} 页`"
          @click="emit('jump', block.page)"
        >
          p.{{ block.page }} · {{ block.id }}
        </button>
      </article>

      <section v-if="bundle.glossary.length" class="reader-glossary" data-role="reader-glossary">
        <h3>术语表</h3>
        <ul>
          <li v-for="term in bundle.glossary" :key="term.term">
            <strong>{{ term.term }}</strong> — {{ term.translation }}
            <span v-if="term.note">（{{ term.note }}）</span>
          </li>
        </ul>
      </section>

      <section v-if="bundle.notes" class="reader-notes" data-role="reader-notes">
        <h3>翻译说明</h3>
        <pre>{{ bundle.notes }}</pre>
      </section>
    </div>
  </section>
</template>

<style scoped>
.reader-panel {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 18px 22px 32px;
  overflow-y: auto;
  height: 100%;
  box-sizing: border-box;
}
.reader-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}
.reader-heading h2 {
  margin: 0;
  font-size: 17px;
}
.reader-meta {
  margin: 4px 0 0;
  font-size: 12px;
  color: #8a7f70;
}
.reader-badge {
  margin-left: 6px;
  padding: 1px 6px;
  border-radius: 999px;
  background: #f6d58a;
  color: #6b4e12;
  font-size: 11px;
}
.reader-actions {
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
}
.reader-actions button,
.reader-empty button {
  padding: 6px 12px;
  border-radius: 8px;
  border: 1px solid #d9cdb8;
  background: #fbf6ec;
  color: #4a3f30;
  font-size: 12px;
  cursor: pointer;
}
.reader-actions button:disabled,
.reader-empty button:disabled {
  opacity: 0.5;
  cursor: default;
}
.reader-loading,
.reader-empty,
.reader-error,
.reader-exported {
  margin: 0;
  font-size: 13px;
  color: #6b5e4d;
}
.reader-error {
  color: #b4462f;
}
.reader-exported {
  color: #2f7a4a;
}
.reader-progress {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  color: #6b5e4d;
}
.reader-progress-text,
.reader-progress-count {
  margin: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.reader-progress-bar {
  height: 6px;
  border-radius: 999px;
  background: #eadfcd;
  overflow: hidden;
}
.reader-progress-fill {
  height: 100%;
  background: #c9974b;
  transition: width 0.2s ease;
}
.reader-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.reader-block {
  position: relative;
  padding: 10px 12px 14px;
  border-radius: 10px;
  background: #fdf9f0;
  border: 1px solid #efe4d1;
}
.reader-block.kind-heading {
  background: transparent;
  border-color: transparent;
  padding-left: 0;
  padding-right: 0;
}
.reader-heading-text {
  margin: 0 0 4px;
  font-size: 15px;
}
.reader-original {
  margin: 0;
  font-family: Georgia, "Times New Roman", serif;
  font-size: 14px;
  line-height: 1.55;
  color: #2f2a22;
  white-space: pre-wrap;
}
.reader-zh {
  margin: 6px 0 0;
  font-size: 13.5px;
  line-height: 1.6;
  color: #5c5040;
  white-space: pre-wrap;
}
.reader-figure figure {
  margin: 0 0 10px;
}
.reader-figure img {
  max-width: 100%;
  border-radius: 6px;
  background: #fff;
}
.reader-figure-missing {
  margin: 0 0 8px;
  font-size: 12px;
  color: #a08a6a;
  font-style: italic;
}
.reader-figure h3 {
  margin: 0 0 4px;
  font-size: 14px;
}
.reader-caption-original {
  margin: 0;
  font-size: 12.5px;
  color: #6b5e4d;
  white-space: pre-wrap;
}
.reader-equation {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 12px;
  margin: 0;
  font-family: "Cambria Math", "STIX Two Math", Georgia, serif;
  font-size: 15px;
}
.reader-equation-latex {
  white-space: pre-wrap;
}
.reader-equation-number {
  font-size: 12px;
  color: #8a7f70;
}
.reader-page-hit {
  position: absolute;
  right: 8px;
  bottom: 6px;
  border: none;
  background: transparent;
  color: #b09c7a;
  font-size: 10.5px;
  cursor: pointer;
  padding: 0;
}
.reader-page-hit:hover {
  color: #7a5f33;
  text-decoration: underline;
}
.reader-glossary,
.reader-notes {
  padding: 10px 12px;
  border-radius: 10px;
  background: #fbf6ec;
  border: 1px solid #efe4d1;
  font-size: 13px;
}
.reader-glossary h3,
.reader-notes h3 {
  margin: 0 0 6px;
  font-size: 14px;
}
.reader-glossary ul {
  margin: 0;
  padding-left: 18px;
}
.reader-notes pre {
  margin: 0;
  white-space: pre-wrap;
  font-family: inherit;
  color: #5c5040;
  line-height: 1.55;
}
</style>
