<script setup lang="ts">
// "Add paper" dialog. Two sources: paste an arXiv id or link (preview, then
// import), or pick a PDF that is already on disk. Both end up as one paper
// course. Courses and specs have their own dialogs.
import { computed, ref, watch } from "vue";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import {
  probePaper,
  importPaper,
  importLocalPaper,
  onPaperProgress,
  cancelTask,
  courseStatus,
  type PaperPreview,
  type Course,
  type CourseStatus,
} from "../api";

const props = defineProps<{ visible: boolean }>();
/** Shown after the import so "did everything arrive?" has an answer. */
const summary = ref<{ course: Course; status: CourseStatus | null } | null>(null);
const summaryLoading = ref(false);
const emit = defineEmits<{ close: []; added: [course: Course] }>();

/** Which source is showing; `arxiv` is the default. */
const tab = ref<"arxiv" | "local">("arxiv");
const paperInput = ref("");
const paperBase = ref("");
const paperPreview = ref<PaperPreview | null>(null);
const paperProbing = ref(false);
const paperImporting = ref(false);
const paperStage = ref("");
const cancelling = ref(false);
const error = ref("");
/** The PDF the user picked for the local tab: its path and file name. */
const localPdf = ref<{ path: string; name: string } | null>(null);

watch(
  () => props.visible,
  (visible) => {
    if (!visible) return;
    summary.value = null;
    tab.value = "arxiv";
    paperInput.value = "";
    paperBase.value = "";
    paperPreview.value = null;
    paperProbing.value = false;
    paperImporting.value = false;
    paperStage.value = "";
    cancelling.value = false;
    error.value = "";
    localPdf.value = null;
  },
);

const summaryWarnings = computed(() => {
  const status = summary.value?.status;
  if (!status) return [];
  const warnings: string[] = [];
  if (status.videos === 0 && status.textbook)
    warnings.push("纯教材课程：没有视频，可直接阅读 PDF 并提问，目录来自 PDF 书签。");
  else if (status.videos === 0) warnings.push("没有找到视频文件。");
  if (status.transcripts === 0 && status.videos > 0)
    warnings.push("还没有字幕：问答会缺少转写稿上下文。");
  else if (status.transcripts < status.videos)
    warnings.push(`字幕只有 ${status.transcripts}/${status.videos} 集，可对缺的集补转录。`);
  if (!status.textbook) warnings.push("没有教材 PDF：PDF 页签与页码跳转不可用。");
  if (status.placeholderIndex) warnings.push("章节是占位目录，可用「自动分章」按转写稿重排。");
  return warnings;
});

async function stopImport() {
  if (cancelling.value) return;
  cancelling.value = true;
  try {
    await cancelTask();
  } catch {
    // The job may have finished already; nothing to do.
  }
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

async function finishImport(course: Course) {
  summaryLoading.value = true;
  try {
    const status = await courseStatus(course.id).catch(() => null);
    summary.value = { course, status };
  } finally {
    summaryLoading.value = false;
  }
}

function openImported() {
  const done = summary.value;
  summary.value = null;
  if (done) emit("added", done.course);
}

async function probePaperInfo() {
  const input = paperInput.value.trim();
  if (!input || paperProbing.value || paperImporting.value) return;
  paperProbing.value = true;
  error.value = "";
  try {
    paperPreview.value = await probePaper(input);
  } catch (e) {
    paperPreview.value = null;
    error.value = message(e);
  } finally {
    paperProbing.value = false;
  }
}

async function pickLocalPdf() {
  if (paperImporting.value) return;
  error.value = "";
  try {
    const picked = await openFileDialog({
      multiple: false,
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    if (typeof picked !== "string") return; // cancelled
    localPdf.value = { path: picked, name: picked.split("/").pop() || picked };
  } catch (e) {
    error.value = message(e);
  }
}

/** Runs one import while showing the backend's stage messages. */
async function runImport(start: string, job: () => Promise<Course>) {
  if (paperImporting.value) return;
  paperImporting.value = true;
  cancelling.value = false;
  error.value = "";
  paperStage.value = start;
  let stop: (() => void) | undefined;
  try {
    stop = await onPaperProgress((event) => {
      paperStage.value = event.detail || event.stage;
    });
  } catch {
    stop = undefined;
  }
  try {
    const course = await job();
    paperStage.value = "";
    await finishImport(course);
  } catch (e) {
    error.value = message(e);
  } finally {
    stop?.();
    paperImporting.value = false;
  }
}

function importPaperCourse() {
  if (!paperPreview.value) return Promise.resolve();
  return runImport("读取 arXiv 元数据…", () =>
    importPaper(paperInput.value.trim(), paperBase.value.trim() || undefined),
  );
}

function importLocalCourse() {
  const picked = localPdf.value;
  if (!picked) return Promise.resolve();
  return runImport(`正在复制 ${picked.name}…`, () =>
    importLocalPaper(picked.path, paperBase.value.trim() || undefined),
  );
}
</script>

<template>
  <div v-if="visible" class="backdrop" data-add-paper-dialog @click.self="emit('close')">
    <div class="dialog" role="dialog" aria-label="添加论文">
      <header class="head">
        <h2>添加论文</h2>
        <p class="head-sub">arXiv 编号或链接，或者电脑里已有的 PDF</p>
        <button type="button" class="close" data-action="close-add-paper" @click="emit('close')">
          ✕
        </button>
      </header>

      <section v-if="summary || summaryLoading" class="summary" data-role="import-summary">
        <h3>导入结束</h3>
        <p v-if="summaryLoading">正在统计文件…</p>
        <ul v-else-if="summary" class="facts">
          <li>
            <span class="label">论文</span>
            <span data-role="summary-title">{{ summary.course.title }}</span>
          </li>
          <li>
            <span class="label">PDF</span>
            <span data-role="summary-textbook">{{
              summary.status?.textbook
                ? `${summary.status.textbook}（${summary.status.textbookPages ?? "?"} 页）`
                : "未附 PDF"
            }}</span>
          </li>
          <li>
            <span class="label">章节</span>
            <span data-role="summary-sections"
              >{{ summary.status?.chapters ?? 0 }} 章 {{ summary.status?.sections ?? 0 }} 节</span
            >
          </li>
        </ul>
        <ul v-if="summaryWarnings.length" class="warnings" data-role="summary-warnings">
          <li v-for="warning in summaryWarnings" :key="warning">{{ warning }}</li>
        </ul>
        <div class="row">
          <button type="button" class="primary" data-action="open-imported-course" @click="openImported">
            打开论文
          </button>
          <button type="button" class="secondary" data-action="dismiss-summary" @click="openImported">
            关闭
          </button>
        </div>
      </section>

      <nav class="tabs" role="tablist" aria-label="论文来源">
        <button
          type="button"
          role="tab"
          :aria-selected="tab === 'arxiv'"
          :class="{ active: tab === 'arxiv' }"
          data-action="paper-tab-arxiv"
          @click="tab = 'arxiv'"
        >
          arXiv 链接
        </button>
        <button
          type="button"
          role="tab"
          :aria-selected="tab === 'local'"
          :class="{ active: tab === 'local' }"
          data-action="paper-tab-local"
          @click="tab = 'local'"
        >
          本地 PDF
        </button>
      </nav>

      <section v-if="tab === 'arxiv'" class="block">
        <h3>粘贴 arXiv 编号 / 链接</h3>
        <div class="row">
          <input
            v-model="paperInput"
            type="text"
            spellcheck="false"
            placeholder="2310.06825 或 https://arxiv.org/abs/2310.06825"
            data-role="paper-input"
            :disabled="paperImporting"
            @keydown.enter="probePaperInfo"
          />
          <button
            type="button"
            class="secondary"
            :disabled="paperProbing || paperImporting"
            data-action="probe-paper"
            @click="probePaperInfo"
          >
            {{ paperProbing ? "读取中…" : "读取" }}
          </button>
        </div>
        <div v-if="paperPreview" class="preview" data-role="paper-preview">
          <strong>{{ paperPreview.title }}</strong>
          <span v-if="paperPreview.authors.length">
            · {{ paperPreview.authors.slice(0, 3).join("、") }}{{ paperPreview.authors.length > 3 ? " 等" : "" }}
          </span>
          <span v-if="paperPreview.year">· {{ paperPreview.year }}</span>
          <span>· {{ paperPreview.hasHtml ? "有 HTML 版（公式更准）" : "只有 PDF" }}</span>
        </div>
        <div class="row">
          <button
            type="button"
            :disabled="!paperPreview || paperImporting"
            data-action="import-paper"
            @click="importPaperCourse"
          >
            {{ paperImporting ? "导入中…" : "导入论文" }}
          </button>
        </div>
      </section>

      <section v-else class="block" data-role="local-paper-form">
        <div class="row">
          <button
            type="button"
            class="secondary"
            :disabled="paperImporting"
            data-action="pick-local-pdf"
            @click="pickLocalPdf"
          >
            选择 PDF…
          </button>
          <span v-if="localPdf" class="file" data-role="local-pdf-name">{{ localPdf.name }}</span>
          <span v-else class="file dim">还没有选择文件</span>
        </div>
        <p class="hint">
          文件会复制到课程文件夹；标题和作者从首页识别，章节来自 PDF 书签（没有书签就按页分节）。
        </p>
      </section>

      <section class="block">
        <div class="row">
          <input
            v-model="paperBase"
            type="text"
            spellcheck="false"
            placeholder="保存位置（默认 ~/Documents/MatrixStudy-Papers）"
            data-role="paper-base"
            :disabled="paperImporting"
          />
          <button
            v-if="tab === 'local'"
            type="button"
            class="primary"
            :disabled="!localPdf || paperImporting"
            data-action="import-local-paper"
            @click="importLocalCourse"
          >
            {{ paperImporting ? "导入中…" : "导入论文" }}
          </button>
        </div>
        <button
          v-if="paperImporting"
          type="button"
          class="secondary"
          data-action="cancel-import"
          @click="stopImport"
        >
          {{ cancelling ? "取消中…" : "取消" }}
        </button>
        <p v-if="paperStage" class="hint" data-role="paper-progress">{{ paperStage }}</p>
      </section>

      <p v-if="error" class="error" data-role="paper-error">{{ error }}</p>
    </div>
  </div>
</template>

<style scoped>
.backdrop {
  position: fixed;
  inset: 0;
  z-index: 100;
  display: grid;
  place-items: center;
  background: rgba(0, 0, 0, 0.45);
}
.dialog {
  width: min(520px, calc(100vw - 48px));
  max-height: calc(100vh - 48px);
  overflow-y: auto;
  padding: 16px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--bg-elev);
  color: var(--fg);
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.45);
}
.head {
  display: grid;
  grid-template-columns: 1fr auto;
  align-items: start;
  margin-bottom: 14px;
}
.head h2 {
  margin: 0;
  font-size: 17px;
}
.head-sub {
  grid-column: 1;
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--fg-dim);
}
.close {
  grid-column: 2;
  grid-row: 1 / span 2;
  border: 0;
  background: transparent;
  color: var(--fg-dim);
  font-size: 16px;
  cursor: pointer;
}
.tabs {
  display: flex;
  gap: 4px;
  margin: 0 0 12px;
  border-bottom: 1px solid var(--line);
}
.tabs button {
  padding: 7px 12px;
  border: 0;
  border-bottom: 2px solid transparent;
  border-radius: 6px 6px 0 0;
  background: transparent;
  color: var(--fg-dim);
}
.tabs button.active {
  border-bottom-color: var(--accent);
  color: var(--fg);
  font-weight: 600;
}
.file {
  align-self: center;
  min-width: 0;
  overflow: hidden;
  font-size: 13px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.file.dim {
  color: var(--fg-dim);
}
.row {
  display: flex;
  gap: 8px;
  margin-bottom: 8px;
}
input[type="text"] {
  flex: 1;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg);
  color: var(--fg);
  font: inherit;
}
input[type="text"]:disabled {
  opacity: 0.6;
}
button {
  padding: 8px 14px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-elev);
  color: var(--fg);
  font: inherit;
  cursor: pointer;
}
button.primary {
  border-color: var(--accent);
  background: var(--accent);
  color: #fff;
}
button.secondary {
  background: var(--bg);
}
button.link {
  border: 0;
  background: transparent;
  color: var(--accent);
  padding: 0;
}
button:disabled {
  opacity: 0.55;
  cursor: default;
}
.preview {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin: 0 0 8px;
  font-size: 12px;
  color: var(--fg-dim);
}
.hint {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--fg-dim);
}
.error {
  margin: 8px 0 0;
  color: var(--danger);
  font-size: 13px;
}
.summary h3 {
  margin: 0 0 8px;
  font-size: 14px;
}
.facts {
  margin: 0;
  padding: 0;
  list-style: none;
}
.facts li {
  display: grid;
  grid-template-columns: 48px 1fr;
  gap: 8px;
  padding: 4px 0;
  font-size: 13px;
}
.facts .label {
  color: var(--fg-dim);
}
.warnings {
  margin: 8px 0 0;
  padding: 8px 10px;
  border-left: 3px solid var(--accent);
  background: var(--accent-soft);
  font-size: 12px;
}
</style>
