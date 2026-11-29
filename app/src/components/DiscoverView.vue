<script setup lang="ts">
// 「探索」— a full-page arXiv feed modelled on alphaXiv's home: a big search
// box, a latest / search / author switch, a stream of cards, and a preview
// pane with one large "import" action. Importing reuses the paper pipeline
// the import dialog already runs (probe → download → register).
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  discoverPapers,
  importPaper,
  onPaperProgress,
  probePaper,
  type Course,
  type FeedPaper,
  type PaperPreview,
} from "../api";
import { useCoursesStore } from "../stores/courses";

const props = defineProps<{ visible: boolean }>();
const emit = defineEmits<{
  (event: "close"): void;
  (event: "imported", course: Course): void;
  /** The user picked a paper that is already in the library: open it in the reader. */
  (event: "open", course: Course): void;
}>();

const courses = useCoursesStore();
/** The papers already imported, newest first by library order (they prepend). */
const myPapers = computed(() => courses.courses.filter((c) => (c.kind ?? "") === "paper").reverse());

/** The three ways to find a paper; each maps to one arXiv query shape. */
const MODES: Array<{ id: "latest" | "search" | "author"; label: string; hint: string }> = [
  { id: "latest", label: "最新", hint: "" },
  { id: "search", label: "搜索", hint: "搜标题和摘要，例如 sliding window attention" },
  { id: "author", label: "作者", hint: "作者姓名，例如 Yann LeCun" },
];
const CATEGORIES = ["cs.LG", "cs.CV", "cs.CL", "cs.AI", "cs.NI", "cs.IT", "cs.RO", "stat.ML", "math.OC", "quant-ph"];
const PAGE = 24;
/** Saved searches, so the page opens on what you were tracking last time. */
const SOURCES_KEY = "matrixstudy.discover.sources";

const mode = ref<"latest" | "search" | "author">("latest");
const category = ref("cs.LG");
const text = ref("");
const papers = ref<FeedPaper[]>([]);
const total = ref(0);
const loading = ref(false);
const loaded = ref(false);
const error = ref("");
const selected = ref<FeedPaper | null>(null);
const preview = ref<PaperPreview | null>(null);
const previewing = ref(false);
const previewError = ref("");
const importing = ref(false);
const stage = ref("");
const importedId = ref("");
const sources = ref<Array<{ id: "search" | "author"; text: string }>>(loadSources());

const queryLabel = computed(() => {
  if (mode.value === "author") return text.value.trim() ? `au:${text.value.trim()}` : "";
  if (mode.value === "search") return text.value.trim();
  return `cat:${category.value}`;
});
const canSaveSource = computed(
  () => mode.value !== "latest" && text.value.trim() !== "" && !sourceSaved(),
);

function loadSources() {
  try {
    const raw = localStorage.getItem(SOURCES_KEY);
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function sourceSaved(): boolean {
  const t = text.value.trim();
  return sources.value.some((s) => s.id === mode.value && s.text === t);
}

function saveSource() {
  if (!canSaveSource.value) return;
  sources.value.push({ id: mode.value as "search" | "author", text: text.value.trim() });
  localStorage.setItem(SOURCES_KEY, JSON.stringify(sources.value));
}

function removeSource(index: number) {
  sources.value.splice(index, 1);
  localStorage.setItem(SOURCES_KEY, JSON.stringify(sources.value));
}

function useSource(index: number) {
  const source = sources.value[index];
  if (!source) return;
  mode.value = source.id;
  text.value = source.text;
  void load();
}

function switchMode(next: "latest" | "search" | "author") {
  if (mode.value === next) return;
  mode.value = next;
  void load();
}

async function load() {
  if (loading.value) return;
  loading.value = true;
  error.value = "";
  const input = mode.value === "latest" ? "" : queryLabel.value;
  const feedMode = mode.value;
  const feedCategory = category.value;
  try {
    const feed = await discoverPapers(input, feedMode === "latest" ? feedCategory : "", PAGE);
    papers.value = feed.papers;
    total.value = feed.total;
    loaded.value = true;
  } catch (e) {
    papers.value = [];
    total.value = 0;
    error.value = message(e);
  } finally {
    loading.value = false;
  }
}

async function pick(paper: FeedPaper) {
  selected.value = paper;
  preview.value = null;
  previewError.value = "";
  importedId.value = "";
  previewing.value = true;
  try {
    preview.value = await probePaper(paper.version || paper.arxivId);
  } catch (e) {
    previewError.value = message(e);
  } finally {
    previewing.value = false;
  }
}

async function importSelected() {
  const paper = selected.value;
  if (!paper || importing.value) return;
  importing.value = true;
  stage.value = "读取 arXiv 元数据…";
  error.value = "";
  let stop: (() => void) | undefined;
  try {
    stop = await onPaperProgress((event) => {
      stage.value = event.detail || event.stage;
    });
  } catch {
    stop = undefined;
  }
  try {
    const course = await importPaper(paper.version || paper.arxivId);
    importedId.value = course.id;
    emit("imported", course);
  } catch (e) {
    error.value = message(e);
  } finally {
    stop?.();
    importing.value = false;
    stage.value = "";
  }
}

async function removeMine(paper: Course) {
  if (paper.id === courses.activeCourseId) return;
  const ask = (globalThis as { confirm?: (message: string) => boolean }).confirm;
  if (ask && !ask(`从列表中移除论文《${paper.title}》？\n磁盘上的文件不会被删除。`)) return;
  try {
    await courses.remove(paper.id);
  } catch {
    // the store keeps `error`
  }
}

function authorLine(paper: FeedPaper): string {
  const names = paper.authors.map((a) => a.trim()).filter(Boolean);
  if (!names.length) return "";
  return names.length > 4 ? `${names.slice(0, 4).join(", ")} 等 ${names.length} 人` : names.join(", ");
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function onKey(event: KeyboardEvent) {
  if (event.key === "Escape" && !importing.value) emit("close");
}

watch(
  () => props.visible,
  (visible) => {
    if (visible && !loaded.value && !loading.value) void load();
  },
);

onMounted(() => {
  window.addEventListener("keydown", onKey);
  if (props.visible && !loaded.value) void load();
});
onBeforeUnmount(() => window.removeEventListener("keydown", onKey));

defineExpose({ papers, selected, preview, importing, importedId, load, pick });
</script>

<template>
  <section v-show="visible" class="discover" data-role="discover-view">
    <header class="top">
      <h1>论文</h1>
      <button type="button" class="ghost" data-action="close-discover" @click="emit('close')">
        返回阅读
      </button>
    </header>

    <section v-if="myPapers.length" class="mine" data-role="my-papers">
      <p class="mine-title">
        我导入的论文 <span class="dim">{{ myPapers.length }}</span>
      </p>
      <ul class="mine-list">
        <li v-for="paper in myPapers" :key="paper.id" class="mine-item" :data-my-paper="paper.id">
          <button type="button" class="mine-main" data-action="open-my-paper" @click="emit('open', paper)">
            <span class="mine-title-text">{{ paper.title }}</span>
            <span v-if="paper.instructor" class="mine-sub">{{ paper.instructor }}</span>
          </button>
          <span v-if="paper.id === courses.activeCourseId" class="mine-now">当前</span>
          <button
            v-else
            type="button"
            class="mine-x"
            title="从列表移除"
            data-action="remove-my-paper"
            :data-paper-remove="paper.id"
            @click.stop="removeMine(paper)"
          >×</button>
        </li>
      </ul>
    </section>

    <p class="section-label">探索 arXiv</p>

    <form class="search" data-role="discover-search" @submit.prevent="load">
      <span class="search-icon">⌕</span>
      <input
        v-model="text"
        type="search"
        spellcheck="false"
        :placeholder="MODES.find((m) => m.id === mode)?.hint || `最新 ${category} 论文`"
        data-role="discover-text"
      />
      <select
        v-if="mode === 'latest'"
        v-model="category"
        class="cat"
        data-role="discover-category"
        @change="load"
      >
        <option v-for="c in CATEGORIES" :key="c" :value="c">{{ c }}</option>
      </select>
      <button type="submit" class="go" :disabled="loading" data-action="discover-run">
        {{ loading ? "加载中…" : mode === "latest" ? "刷新" : "搜索" }}
      </button>
    </form>

    <nav class="modes" role="tablist" aria-label="探索方式">
      <button
        v-for="m in MODES"
        :key="m.id"
        type="button"
        role="tab"
        :class="{ active: mode === m.id }"
        :aria-selected="mode === m.id"
        :data-mode="m.id"
        @click="switchMode(m.id)"
      >{{ m.label }}</button>
      <button
        v-if="canSaveSource"
        type="button"
        class="save"
        data-action="save-source"
        title="把当前搜索/作者存为订阅源"
        @click="saveSource"
      >＋ 订阅源</button>
      <span v-if="sources.length" class="sources" data-role="discover-sources">
        <button
          v-for="(s, i) in sources"
          :key="`${s.id}:${s.text}`"
          type="button"
          class="chip"
          :class="{ active: s.id === mode && s.text === text.trim() }"
          :data-source="s.id"
          :title="s.text"
          @click="useSource(i)"
        >{{ s.id === "author" ? "👤" : "⌕" }} {{ s.text }}
          <span class="chip-x" data-action="remove-source" @click.stop="removeSource(i)">×</span>
        </button>
      </span>
    </nav>

    <p v-if="loaded && !error" class="meta" data-role="discover-meta">
      {{ total > 0 ? `共 ${total} 篇 · 按提交时间倒序` : "没有匹配的论文" }}
      <span v-if="queryLabel && mode !== 'latest'" class="dim">· {{ queryLabel }}</span>
    </p>
    <p v-if="error" class="error" data-role="discover-error">{{ error }}</p>

    <div class="body">
      <ul v-if="papers.length" class="cards" data-role="discover-list">
        <li
          v-for="paper in papers"
          :key="paper.arxivId"
          class="card"
          :class="{ selected: selected?.arxivId === paper.arxivId, imported: importedId && paper.arxivId === selected?.arxivId }"
          :data-paper-id="paper.arxivId"
        >
          <button type="button" class="card-main" data-action="pick-paper" @click="pick(paper)">
            <span class="card-title">{{ paper.title }}</span>
            <span class="card-authors">
              <span class="avatar" aria-hidden="true">{{ paper.authors[0]?.trim()?.[0] ?? "·" }}</span>
              {{ authorLine(paper) }}
            </span>
            <span class="card-abstract">{{ paper.abstract }}</span>
            <span class="card-tags">
              <span class="tag">{{ paper.primaryCategory }}</span>
              <span>{{ paper.published }}</span>
              <span v-if="paper.comment" class="dim">· {{ paper.comment }}</span>
              <span v-if="paper.journalRef" class="dim">· {{ paper.journalRef.trim() }}</span>
            </span>
          </button>
          <button
            type="button"
            class="card-import"
            :disabled="importing"
            data-action="import-paper"
            @click="pick(paper).then(importSelected)"
          >导入</button>
        </li>
      </ul>
      <p v-else-if="loaded && !loading && !error" class="hint" data-role="discover-empty">
        换个关键词或分类试试。
      </p>

      <aside class="preview" data-role="paper-preview-pane">
        <template v-if="selected">
          <h2>{{ selected.title }}</h2>
          <p class="preview-authors">{{ selected.authors.join(", ") }}</p>
          <p class="preview-tags">
            <span class="tag" v-for="c in selected.categories.slice(0, 4)" :key="c">{{ c }}</span>
            <span>{{ selected.published }}</span>
            <a
              class="link"
              :href="`https://arxiv.org/abs/${selected.version || selected.arxivId}`"
              target="_blank"
              rel="noreferrer"
              data-action="open-arxiv"
            >arXiv ↗</a>
          </p>
          <p class="preview-abstract">{{ selected.abstract }}</p>
          <p v-if="preview" class="preview-status" data-role="preview-status">
            {{ preview.hasHtml ? "有 HTML 版 · 公式与章节更准" : "只有 PDF · 章节按页分" }}
            <span v-if="preview.year">· {{ preview.year }}</span>
          </p>
          <p v-if="previewing" class="dim" data-role="preview-loading">读取元数据…</p>
          <p v-else-if="previewError" class="error" data-role="preview-error">{{ previewError }}</p>
          <button
            type="button"
            class="import"
            :disabled="importing || !selected"
            data-action="import-selected"
            @click="importSelected"
          >{{ importing ? stage || "导入中…" : importedId ? "已导入 · 打开阅读" : "导入并阅读" }}</button>
          <p class="dim small">下载 PDF 与正文，生成章节锚点，约 10–30 秒。</p>
        </template>
        <p v-else class="dim" data-role="preview-empty">点一篇论文看摘要，再决定是否导入。</p>
      </aside>
    </div>
  </section>
</template>

<style scoped>
.discover {
  position: absolute;
  inset: 0;
  z-index: 8;
  display: flex;
  flex-direction: column;
  min-height: 0;
  padding: 18px 28px 20px;
  overflow: hidden;
  background: var(--bg);
  color: var(--fg);
}
.top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
}
/* the papers already imported sit above the arXiv feed: one page, two halves */
.mine {
  margin-bottom: 14px;
  padding: 10px 14px 12px;
  border: 1px solid var(--line);
  border-radius: 12px;
  background: var(--bg-elev);
}
.mine-title {
  margin: 0 0 6px;
  font-size: 13px;
  font-weight: 600;
}
.mine-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.mine-item {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  max-width: 100%;
  padding: 4px 6px 4px 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg);
}
.mine-item:hover {
  border-color: var(--accent);
}
.mine-main {
  display: inline-flex;
  align-items: baseline;
  gap: 6px;
  min-width: 0;
  padding: 0;
  border: 0;
  background: transparent;
  color: inherit;
  cursor: pointer;
}
.mine-title-text {
  max-width: 360px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 13px;
}
.mine-sub {
  font-size: 11px;
  color: var(--fg-dim);
  white-space: nowrap;
}
.mine-x {
  padding: 0 2px;
  border: 0;
  background: transparent;
  color: var(--fg-dim);
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
}
.mine-x:hover {
  color: var(--danger);
}
.mine-now {
  font-size: 11px;
  color: var(--accent);
}
.section-label {
  margin: 0 0 8px;
  font-size: 12px;
  color: var(--fg-dim);
}
h1 {
  margin: 0;
  font-size: 18px;
  font-weight: 600;
}
.ghost {
  height: 28px;
  padding: 0 12px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.ghost:hover {
  color: var(--fg);
  background: var(--bg-hover);
}
.search {
  display: flex;
  align-items: center;
  gap: 8px;
  max-width: 860px;
  padding: 0 0 0 16px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
}
.search:focus-within {
  border-color: var(--accent);
}
.search-icon {
  color: var(--fg-dim);
  font-size: 20px;
}
.search input {
  flex: 1;
  height: 44px;
  border: 0;
  background: transparent;
  color: var(--fg);
  font-size: 15px;
  outline: none;
}
.cat {
  height: 28px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-hover);
  color: var(--fg);
}
.go {
  height: 44px;
  padding: 0 20px;
  border: 0;
  border-radius: 999px;
  background: var(--accent);
  color: #fff;
  font-weight: 600;
  cursor: pointer;
}
.go:disabled {
  opacity: 0.6;
}
.modes {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  margin: 12px 0 6px;
}
.modes > button[role="tab"],
.save {
  height: 30px;
  padding: 0 14px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.modes > button.active,
.save {
  border-color: transparent;
  background: var(--accent-soft);
  color: var(--fg);
}
.sources {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-left: 6px;
}
.chip {
  height: 26px;
  padding: 0 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg-dim);
  font-size: 12px;
  cursor: pointer;
}
.chip.active {
  color: var(--fg);
  border-color: var(--accent);
}
.chip-x {
  margin-left: 4px;
  color: var(--fg-dim);
}
.chip-x:hover {
  color: var(--danger);
}
.meta {
  margin: 2px 0 10px;
  font-size: 12px;
  color: var(--fg-dim);
}
.body {
  flex: 1;
  display: flex;
  gap: 20px;
  min-height: 0;
}
.cards {
  flex: 1;
  min-width: 0;
  margin: 0;
  padding: 0 8px 20px 0;
  overflow-y: auto;
  list-style: none;
}
.card {
  display: flex;
  gap: 12px;
  align-items: flex-start;
  padding: 16px 18px;
  border: 1px solid transparent;
  border-bottom-color: var(--line);
  border-radius: 12px;
}
.card:hover,
.card.selected {
  background: var(--bg-elev);
}
.card.selected {
  border-color: var(--accent);
}
.card.imported {
  border-color: var(--accent);
}
.card-main {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 0;
  border: 0;
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
}
.card-title {
  font-size: 16px;
  font-weight: 600;
  line-height: 1.35;
}
.card-authors {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  color: var(--fg-dim);
}
.avatar {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border-radius: 50%;
  background: var(--bg-active);
  color: var(--fg);
  font-size: 11px;
}
.card-abstract {
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
  font-size: 13px;
  line-height: 1.55;
  color: var(--fg-dim);
}
.card-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  font-size: 12px;
  color: var(--fg-dim);
}
.tag {
  padding: 1px 7px;
  border-radius: 4px;
  background: var(--accent-soft);
  color: var(--fg);
}
.card-import {
  flex: 0 0 auto;
  height: 32px;
  margin-top: 2px;
  padding: 0 14px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-hover);
  color: var(--fg);
  cursor: pointer;
}
.card-import:hover {
  border-color: var(--accent);
  color: var(--accent);
}
.preview {
  flex: 0 0 320px;
  overflow-y: auto;
  padding: 16px 18px;
  border: 1px solid var(--line);
  border-radius: 12px;
  background: var(--bg-elev);
}
.preview h2 {
  margin: 0 0 6px;
  font-size: 16px;
  line-height: 1.4;
}
.preview-authors {
  margin: 0 0 8px;
  font-size: 12px;
  color: var(--fg-dim);
}
.preview-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
  margin: 0 0 12px;
  font-size: 12px;
  color: var(--fg-dim);
}
.link {
  color: var(--accent);
  text-decoration: none;
}
.preview-abstract {
  margin: 0 0 14px;
  font-size: 13px;
  line-height: 1.65;
}
.preview-status {
  margin: 0 0 12px;
  padding: 6px 10px;
  border-radius: 6px;
  background: var(--accent-soft);
  font-size: 12px;
}
.import {
  width: 100%;
  height: 44px;
  border: 0;
  border-radius: 8px;
  background: var(--accent);
  color: #fff;
  font-size: 15px;
  font-weight: 600;
  cursor: pointer;
}
.import:disabled {
  opacity: 0.55;
}
.small {
  margin: 8px 0 0;
  font-size: 12px;
}
.dim {
  color: var(--fg-dim);
}
.hint {
  margin: 40px auto;
  color: var(--fg-dim);
}
.error {
  margin: 6px 0;
  color: var(--danger);
  font-size: 13px;
}
</style>
