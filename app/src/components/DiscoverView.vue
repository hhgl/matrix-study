<script setup lang="ts">
// 「探索」— a full-page arXiv feed modelled on alphaXiv's home: a big search
// box, a latest / search / author switch, a stream of cards, and a preview
// pane with one large "import" action. Importing reuses the paper pipeline
// the import dialog already runs (probe → download → register).
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { trace } from "../lib/frontendLog";
import { useLlmConfig } from "../composables/useLlmConfig";
import { abstractHead } from "../lib/abstractHead";
import {
  BILIBILI_ORDERS,
  bilibiliThumb,
  COMMON_SPECS,
  DEFAULT_SPEC_RELEASE,
  SPEC_RELEASES,
  discoverPapers,
  importBilibili,
  importPaper,
  importSpec,
  onBilibiliProgress,
  onPaperProgress,
  onSpecProgress,
  probeBilibili,
  translateMany,
  probePaper,
  probeSpec,
  searchBilibili,
  type BilibiliHit,
  type BilibiliOrder,
  type BilibiliPreview,
  type Course,
  type FeedPaper,
  type NotebookPaper,
  type PaperNotebook,
  loadPaperNotebooks,
  queueNotebookPapers,
  type PaperPreview,
  type SpecPreview,
  type SpecVersion,
} from "../api";

const props = defineProps<{ visible: boolean; source?: DiscoverSource; targetNotebookId?: string }>();
/** Which catalogue the page shows: arXiv papers, 3GPP specs or B 站 courses. */
export type DiscoverSource = "arxiv" | "spec" | "bilibili";
const emit = defineEmits<{
  (event: "close"): void;
  (event: "imported", course: Course): void;
  (event: "notebook-queued", notebook: PaperNotebook, paperIds: string[]): void;
}>();


/** The three ways to find a paper; each maps to one arXiv query shape. */
const MODES: Array<{ id: "latest" | "search" | "author"; label: string; hint: string }> = [
  { id: "latest", label: "最新", hint: "" },
  { id: "search", label: "搜索", hint: "搜标题和摘要，例如 sliding window attention" },
  { id: "author", label: "作者", hint: "作者姓名，例如 Yann LeCun" },
];
const CATEGORIES = ["cs.LG", "cs.CV", "cs.CL", "cs.AI", "cs.NI", "cs.IT", "cs.RO", "stat.ML", "math.OC", "quant-ph"];
const PAGE = 24;
/** Name of the catalogue shown in the page header; which one is set by the entry point. */
const SOURCE_LABELS: Record<DiscoverSource, string> = {
  bilibili: "B 站课程",
  arxiv: "arXiv 论文",
  spec: "3GPP 规范",
};
/** Saved searches, so the page opens on what you were tracking last time. */
const SOURCES_KEY = "matrixstudy.discover.sources";
/** "1" when the user wants the English listing echoed in Chinese, like a bilingual feed. */
const TRANSLATE_KEY = "matrixstudy.discover.translate";
/** Passages per request: short enough that a reasoning model still answers. */
const TRANSLATE_BATCH = 10;
/** Abstracts per request once the model answers without thinking (measured: 3 in one request ≈ 1 alone). */
const ABSTRACT_BATCH = 3;
/** Requests in flight at once for abstracts. */
const ABSTRACT_CONCURRENCY = 3;
/** Counts CJK characters (the Chinese part of a bilingual line). */
const cjkCount = (text: string) => text.match(/[\u3400-\u9fff\uf900-\ufaff]/g)?.length ?? 0;
/** A passage that already reads as Chinese: a third of its letters are CJK. */
const isChinese = (text: string) => {
  const letters = text.replace(/[^\p{L}\p{N}]/gu, "");
  if (!letters) return false;
  return cjkCount(letters) * 10 >= letters.length * 3;
};
/** Whether a line *gained* Chinese: translations keep English terms in brackets, so the English source has no CJK and the result does. */
const becameChinese = (source: string, result: string) => cjkCount(result) > 0 && cjkCount(source) === 0;

const mode = ref<"latest" | "search" | "author">("latest");
const category = ref("cs.LG");
const text = ref("");
const papers = ref<FeedPaper[]>([]);
/** arXiv id → { title, authors } in Chinese, filled in after a listing loads. */
const zh = ref<
  Record<string, {
    title: string;
    authors: string;
    /** the first sentences, for the card's 2-line clamp */
    abstract: string;
    /** the whole paragraph, for the preview pane (translated on pick) */
    abstractFull?: string;
    settled?: { title?: boolean; authors?: boolean; abstract?: boolean; abstractFull?: boolean };
  }>
>({});
const translating = ref(false);
const translate = ref(localStorage.getItem(TRANSLATE_KEY) === "1");
const llm = useLlmConfig();
function currentModelName(): string {
  return llm.config.value?.model ?? "";
}
const total = ref(0);
const resultSort = ref("按提交时间倒序");
const resultQuery = ref("");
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
const importedPaper = ref("");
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

function submitSearch() {
  if (mode.value === "latest" && text.value.trim()) mode.value = "search";
  void load();
}

let feedRequest = 0;
async function load() {
  const request = ++feedRequest;
  loading.value = true;
  error.value = "";
  const input = mode.value === "latest" ? "" : queryLabel.value;
  const feedMode = mode.value;
  const feedCategory = category.value;
  try {
    const feed = await discoverPapers(input, feedMode === "latest" ? feedCategory : "", PAGE);
    if (request !== feedRequest) return;
    papers.value = feed.papers;
    total.value = feed.total;
    resultQuery.value = feed.query;
    resultSort.value = feedMode === "search" && input && !input.startsWith("au:")
      ? "按相关性排序" : "按提交时间倒序";
    loaded.value = true;
    void translateListing(feed.papers);
  } catch (e) {
    if (request !== feedRequest) return;
    papers.value = [];
    total.value = 0;
    error.value = message(e);
  } finally {
    if (request === feedRequest) loading.value = false;
  }
}

/**
 * Bilingual listing (alphaXiv style): the English title/author line stays and a
 * Chinese line is added under it. The page is sent in small batches (reasoning
 * models spend their output budget on long requests), every line is cached on
 * the backend, and passages that are already Chinese are skipped.
 */
async function translateListing(list: FeedPaper[]) {
  if (!translate.value || !list.length || translating.value) return;
  // Two kinds of passages: short lines (titles, author names) that travel ten
  // at a time, and abstracts (paragraphs) that each get a request of their own
  // so a reasoning model has room to answer.
  const shortTexts: string[] = [];
  const shortSlots: Array<{ paper: FeedPaper; field: "title" | "authors" }> = [];
  const abstracts: Array<{ paper: FeedPaper; text: string }> = [];
  for (const paper of list) {
    const done = zh.value[paper.arxivId];
    if (!done?.title && !done?.settled?.title && !isChinese(paper.title)) {
      shortTexts.push(paper.title);
      shortSlots.push({ paper, field: "title" });
    }
    const authors = paper.authors.join(", ");
    if (!done?.authors && !done?.settled?.authors && !isChinese(authors)) {
      shortTexts.push(authors);
      shortSlots.push({ paper, field: "authors" });
    }
    // the card clamps the abstract to two lines: translate what is shown,
    // not the whole paragraph (measured 0.4s vs 1.3s per abstract)
    const head = abstractHead(paper.abstract);
    if (!done?.abstract && !done?.settled?.abstract && !isChinese(head)) {
      abstracts.push({ paper, text: head });
    }
  }
  if (!shortTexts.length && !abstracts.length) return;
  translating.value = true;
  trace(`translate listing: ${shortTexts.length} lines, ${abstracts.length} abstracts`);
  const apply = (texts: string[], slots: Array<{ paper: FeedPaper; field: "title" | "authors" | "abstract" }>, results: Array<string | null>) => {
    results.forEach((text, i) => {
      const slot = slots[i];
      if (!text || !slot) return;
      const previous = zh.value[slot.paper.arxivId];
      const entry = previous ?? { title: "", authors: "", abstract: "" };
      const settled = previous?.settled ?? {};
      // unchanged English (a name list with no established Chinese form) is
      // not a translation: remember it as settled so it is not asked again
      const real = becameChinese(texts[i], text);
      entry[slot.field] = real ? text.trim() : "";
      settled[slot.field] = true;
      zh.value[slot.paper.arxivId] = { ...entry, settled };
    });
  };
  // A failed batch costs only itself; the listing is never hidden by an outage.
  try {
    for (let start = 0; start < shortTexts.length; start += TRANSLATE_BATCH) {
      const batch = shortTexts.slice(start, start + TRANSLATE_BATCH);
      try {
        apply(batch, shortSlots.slice(start, start + TRANSLATE_BATCH), await translateMany(batch));
      } catch (e) {
        trace(`translate listing batch failed: ${message(e)}`);
      }
    }
    // Abstracts used to go one per request; GLM/DeepSeek answer without
    // thinking, so a few travel together and several requests run at once.
    // The thinking-model case (MiniMax) keeps one per request: its budget is
    // spent on reasoning and a long request comes back with no text at all.
    const thinkingModel = /minimax/i.test(currentModelName());
    const groups: FeedPaper[][] = [];
    for (let i = 0; i < abstracts.length; i += thinkingModel ? 1 : ABSTRACT_BATCH) {
      groups.push(abstracts.slice(i, i + (thinkingModel ? 1 : ABSTRACT_BATCH)).map((a) => a.paper));
    }
    const textOf = new Map(abstracts.map((a) => [a.paper.arxivId, a.text]));
    let next = 0;
    const worker = async () => {
      while (next < groups.length) {
        const group = groups[next++];
        const texts = group.map((paper) => textOf.get(paper.arxivId) ?? paper.abstract);
        try {
          apply(texts, group.map((paper) => ({ paper, field: "abstract" as const })), await translateMany(texts));
        } catch (e) {
          trace(`translate listing abstract failed: ${message(e)}`);
        }
      }
    };
    await Promise.all(Array.from({ length: Math.min(ABSTRACT_CONCURRENCY, groups.length) }, worker));
  } finally {
    translating.value = false;
    trace(`translate listing: done, ${Object.values(zh.value).filter((z) => z.abstract).length} abstracts shown`);
  }
}

function toggleTranslate() {
  translate.value = !translate.value;
  localStorage.setItem(TRANSLATE_KEY, translate.value ? "1" : "0");
  if (translate.value) void translateListing(papers.value);
}

/** The preview pane shows the whole abstract: translate it in full once the paper is picked. */
async function translateFullAbstract(paper: FeedPaper) {
  const done = zh.value[paper.arxivId];
  if (!translate.value || done?.abstractFull || done?.settled?.abstractFull || isChinese(paper.abstract)) return;
  const entry = () => zh.value[paper.arxivId] ?? { title: "", authors: "", abstract: "" };
  try {
    const [text] = await translateMany([paper.abstract]);
    if (!text || !becameChinese(paper.abstract, text)) {
      zh.value[paper.arxivId] = { ...entry(), settled: { ...entry().settled, abstractFull: true } };
      return;
    }
    zh.value[paper.arxivId] = { ...entry(), abstractFull: text.trim() };
  } catch (e) {
    trace(`translate full abstract failed: ${message(e)}`);
  }
}

async function pick(paper: FeedPaper) {
  selected.value = paper;
  preview.value = null;
  previewError.value = "";
  previewing.value = true;
  void translateFullAbstract(paper);
  try {
    const result = await probePaper(paper.version || paper.arxivId);
    if (selected.value === paper) preview.value = result;
  } catch (e) {
    if (selected.value === paper) previewError.value = message(e);
  } finally {
    if (selected.value === paper) previewing.value = false;
  }
}

const selectingPapers = ref(false);
const pickedPapers = ref<NotebookPaper[]>([]);
const showNotebookPicker = ref(false);
const notebookChoices = ref<PaperNotebook[]>([]);
const notebookTarget = ref("");
let newNotebookId = "";
const notebookTitle = ref("");
const queueBusy = ref(false);
const queueError = ref("");

function paperKey(paper: FeedPaper) { return paper.version || paper.arxivId; }

function togglePicked(paper: FeedPaper) {
  const arxivId = paperKey(paper);
  if (pickedPapers.value.some(item => item.arxivId === arxivId)) {
    pickedPapers.value = pickedPapers.value.filter(item => item.arxivId !== arxivId);
  } else {
    pickedPapers.value.push({ arxivId, title: paper.title });
  }
}

async function pickNotebook() {
  if (queueBusy.value || !pickedPapers.value.length) return;
  showNotebookPicker.value = true;
  queueBusy.value = true;
  queueError.value = "";
  notebookTarget.value = "";
  newNotebookId = crypto.randomUUID();
  notebookTitle.value = mode.value === "search" && text.value.trim()
    ? text.value.trim() : pickedPapers.value[0].title;
  try {
    notebookChoices.value = await loadPaperNotebooks<PaperNotebook>();
    notebookTarget.value = notebookChoices.value.some(item => item.id === props.targetNotebookId)
      ? props.targetNotebookId ?? "" : "";
  } catch (cause) {
    queueError.value = message(cause);
  } finally {
    queueBusy.value = false;
  }
}

async function queueSelection() {
  if (queueBusy.value || !pickedPapers.value.length) return;
  const title = notebookTarget.value ? null : notebookTitle.value.trim();
  if (!notebookTarget.value && !title) return;
  queueBusy.value = true;
  queueError.value = "";
  try {
    const requested = pickedPapers.value.map(item => ({ ...item }));
    const notebook = await queueNotebookPapers(notebookTarget.value || newNotebookId, title, requested);
    pickedPapers.value = [];
    selectingPapers.value = false;
    showNotebookPicker.value = false;
    emit("notebook-queued", notebook, requested.map(item => item.arxivId));
  } catch (cause) {
    queueError.value = message(cause);
  } finally {
    queueBusy.value = false;
  }
}

async function importSelected(paper: FeedPaper | null = selected.value) {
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
    importedPaper.value = paperKey(paper);
    emit("imported", course);
  } catch (e) {
    error.value = message(e);
  } finally {
    stop?.();
    importing.value = false;
    stage.value = "";
  }
}

// ---- 3GPP -----------------------------------------------------------------
/** The page opens on arXiv unless the caller asks for specs (e.g. the 协议 column). */
const source = ref<DiscoverSource>(props.source ?? "arxiv");
watch(
  () => props.source,
  (next) => {
    if (!next || next === source.value) return;
    source.value = next;
    error.value = "";
    specError.value = "";
    biliError.value = "";
  },
);
watch(
  () => props.source,
  (next) => {
    if (next) source.value = next;
  },
);
const specInput = ref("");
const specRelease = ref(DEFAULT_SPEC_RELEASE);
const specPreview = ref<SpecPreview | null>(null);
const specProbing = ref(false);
const specError = ref("");
const specImporting = ref(false);
const specStage = ref("");
const specImportedId = ref("");
/** The version the user picked explicitly; null = the release's recommended one. */
const specChosen = ref<SpecVersion | null>(null);
/**
 * The archive lists 100+ versions oldest first. Show the recommended one on
 * top, then the rest newest first, so the default is always in view.
 */
const specVersions = computed(() => {
  const all = [...(specPreview.value?.versions ?? [])];
  const rec = specPreview.value?.recommended;
  all.sort((a, b) => (a.code === rec?.code ? -1 : b.code === rec?.code ? 1 : 0));
  const rest = all.filter((v) => v.code !== rec?.code).sort((a, b) => b.code.localeCompare(a.code));
  return rec ? [rec, ...rest] : rest;
});
const specActive = computed(() => specChosen.value ?? specPreview.value?.recommended ?? null);
const specBusy = computed(() => importing.value || specImporting.value);

async function probeSpecNumber(input: string) {
  const text = input.trim();
  if (!text || specProbing.value) return;
  specProbing.value = true;
  specError.value = "";
  specPreview.value = null;
  specChosen.value = null;
  specImportedId.value = "";
  try {
    specPreview.value = await probeSpec(text, specRelease.value);
    specInput.value = specPreview.value.meta.number;
  } catch (e) {
    specError.value = message(e);
  } finally {
    specProbing.value = false;
  }
}

async function probeCommonSpec(number: string) {
  specInput.value = number;
  await probeSpecNumber(number);
}

async function changeSpecRelease() {
  // Re-probe so `recommended` follows the release; keep an explicit choice
  // only when it belongs to the new release. Nothing to re-probe before a
  // spec has been chosen.
  if (!specPreview.value) return;
  const chosen = specChosen.value;
  const number = specInput.value.trim() || specPreview.value.meta.number;
  await probeSpecNumber(number);
  if (chosen && chosen.release === specRelease.value) specChosen.value = chosen;
}

async function importSpecSelected() {
  const preview = specPreview.value;
  if (!preview || specImporting.value) return;
  specImporting.value = true;
  specStage.value = "读取 3GPP 版本列表…";
  specError.value = "";
  let stop: (() => void) | undefined;
  try {
    stop = await onSpecProgress((event) => {
      specStage.value = event.detail || event.stage;
    });
  } catch {
    stop = undefined;
  }
  try {
    const course = await importSpec(preview.meta.number, specRelease.value, specChosen.value?.code);
    specImportedId.value = course.id;
    emit("imported", course);
  } catch (e) {
    specError.value = message(e);
  } finally {
    stop?.();
    specImporting.value = false;
    specStage.value = "";
  }
}

// ---- B 站课程探索 -----------------------------------------------------------
const biliText = ref("");
const biliOrder = ref<BilibiliOrder>("totalrank");
const biliHits = ref<BilibiliHit[]>([]);
/** Cover pictures as `data:` URLs, keyed by video id (the page cannot load the CDN directly). */
const biliThumbs = ref<Record<string, string>>({});
const thumbRequests = new Set<string>();

async function loadThumbs(hits: BilibiliHit[]) {
  await Promise.all(
    hits
      .filter((hit) => hit.pic && !biliThumbs.value[hit.bvid] && !thumbRequests.has(hit.bvid))
      .map(async (hit) => {
        thumbRequests.add(hit.bvid);
        try {
          const pic = hit.pic.startsWith("//") ? `https:${hit.pic}` : hit.pic;
          const data = await bilibiliThumb(pic);
          biliThumbs.value = { ...biliThumbs.value, [hit.bvid]: data };
        } catch {
          // A missing cover is not worth an error message; the card simply shows no picture.
        } finally {
          thumbRequests.delete(hit.bvid);
        }
      }),
  );
}
const biliPage = ref(1);
const biliLoading = ref(false);
const biliLoaded = ref(false);
const biliError = ref("");
const biliHasMore = computed(() => biliHits.value.length > 0 && biliHits.value.length % BILI_PAGE === 0);
/** `BV…` of the card in the preview pane. */
const biliSelected = ref<string | null>(null);
const biliPreview = ref<BilibiliPreview | null>(null);
const biliProbing = ref(false);
const biliPreviewError = ref("");
const biliImporting = ref(false);
const biliStage = ref("");
const biliImportedId = ref("");

async function loadBili(reset = true) {
  if (reset) biliPage.value = 1;
  const keyword = biliText.value.trim();
  if (!keyword) {
    biliError.value = "输入课程关键词，例如 线性代数 宋浩";
    return;
  }
  if (biliLoading.value) return;
  biliLoading.value = true;
  biliError.value = "";
  try {
    const hits = await searchBilibili(keyword, biliPage.value, biliOrder.value);
    biliHits.value = reset ? hits : [...biliHits.value, ...hits];
    biliLoaded.value = true;
    void loadThumbs(hits);
  } catch (e) {
    if (reset) biliHits.value = [];
    biliError.value = message(e);
  } finally {
    biliLoading.value = false;
  }
}

async function moreBili() {
  biliPage.value += 1;
  await loadBili(false);
}

function changeBiliOrder() {
  if (biliText.value.trim()) void loadBili();
}

function biliUrl(hit: BilibiliHit): string {
  return `https://www.bilibili.com/video/${hit.bvid}`;
}

async function pickBili(hit: BilibiliHit) {
  if (biliSelected.value === hit.bvid && biliPreview.value) return;
  biliSelected.value = hit.bvid;
  biliPreview.value = null;
  biliPreviewError.value = "";
  biliProbing.value = true;
  biliImportedId.value = "";
  try {
    biliPreview.value = await probeBilibili(biliUrl(hit));
  } catch (e) {
    biliPreviewError.value = message(e);
  } finally {
    biliProbing.value = false;
  }
}

async function importBili() {
  const hit = biliHits.value.find((h) => h.bvid === biliSelected.value);
  if (!hit || biliImporting.value) return;
  biliImporting.value = true;
  biliStage.value = "准备下载…";
  biliError.value = "";
  let stop: (() => void) | undefined;
  try {
    stop = await onBilibiliProgress((event) => {
      biliStage.value =
        event.percent > 0 ? `下载 ${Math.round(event.percent)}% · ${event.detail}` : event.detail || "下载中…";
    });
  } catch {
    stop = undefined;
  }
  try {
    const course = await importBilibili(biliUrl(hit));
    biliImportedId.value = course.id;
    emit("imported", course);
  } catch (e) {
    biliError.value = message(e);
  } finally {
    stop?.();
    biliImporting.value = false;
    biliStage.value = "";
  }
}

const BILI_PAGE = 20;
/** `1752:1`-free, human duration: `1:04:12` or `12:04`. */
function clock(sec: number): string {
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  return h
    ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`
    : `${m}:${String(s).padStart(2, "0")}`;
}

function count(n: number): string {
  if (n >= 100_000_000) return `${(n / 100_000_000).toFixed(1)} 亿`;
  if (n >= 10_000) return `${Math.round(n / 10_000)} 万`;
  return String(n);
}

function date(pubdate: number): string {
  if (!pubdate) return "";
  const d = new Date(pubdate * 1000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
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
  if (event.key === "Escape" && !specBusy.value && !biliImporting.value) emit("close");
}

watch(
  () => props.visible,
  (visible) => {
    if (visible && source.value === "arxiv" && !loaded.value && !loading.value) void load();
  },
);

onMounted(() => {
  window.addEventListener("keydown", onKey);
  if (props.visible && source.value === "arxiv" && !loaded.value) void load();
});
// switching back to arXiv loads the feed if it has never been loaded
watch(source, (next) => {
  if (next === "arxiv" && props.visible && !loaded.value && !loading.value) void load();
});
onBeforeUnmount(() => window.removeEventListener("keydown", onKey));

defineExpose({
  biliHits,
  biliPreview,
  biliImporting,
  biliImportedId,
  loadBili,
  pickBili,
  papers,
  selected,
  preview,
  importing,
  importedId,
  load,
  pick,
  source,
  specPreview,
  specImporting,
  specImportedId,
  probeSpecNumber,
});
</script>

<template>
  <section v-show="visible" class="discover" data-role="discover-view">
    <header class="top">
      <span class="page-kind" data-role="discover-kind">{{ SOURCE_LABELS[source] }}</span>
      <button type="button" class="ghost" data-action="close-discover" @click="emit('close')">
        返回阅读
      </button>
    </header>

    <template v-if="source === 'bilibili'">
    <form class="search" data-role="bili-search" @submit.prevent="loadBili(true)">
      <span class="search-icon">▶</span>
      <input
        v-model="biliText"
        type="search"
        spellcheck="false"
        placeholder="课程关键词，例如 线性代数 宋浩 / 信号与系统"
        aria-label="B 站课程关键词"
        data-role="bili-text"
      />
      <select v-model="biliOrder" class="cat" aria-label="排序" data-role="bili-order" @change="changeBiliOrder">
        <option v-for="o in BILIBILI_ORDERS" :key="o.id" :value="o.id">{{ o.label }}</option>
      </select>
      <button type="submit" class="go" :disabled="biliLoading" data-action="bili-search">搜索</button>
    </form>

    <p class="meta" data-role="bili-meta">
      B 站公开课 · 多 P 合集会整套下载并自动分章、抓取字幕；YouTube 课程后续加入。
    </p>
    <p v-if="biliError" class="error" data-role="bili-error">{{ biliError }}</p>

    <div class="body">
      <div class="list-col">
      <ul class="cards bili" data-role="bili-list">
        <li
          v-for="hit in biliHits"
          :key="hit.bvid"
          class="card bili-card"
          :class="{ selected: biliSelected === hit.bvid }"
          :data-bvid="hit.bvid"
        >
          <div
            class="card-main bili-main"
            role="button"
            tabindex="0"
            data-action="pick-bili"
            @click="pickBili(hit)"
            @keydown.enter.prevent="pickBili(hit)"
          >
            <img v-if="biliThumbs[hit.bvid]" class="thumb" :src="biliThumbs[hit.bvid]" alt="" loading="lazy" />
            <span class="card-body">
              <span class="card-title">{{ hit.title }}</span>
              <span class="card-tags">
                <span class="tag">▶ {{ clock(hit.durationSec) }}</span>
                <span>{{ hit.author }}</span>
              </span>
              <span class="card-tags dim">
                <span v-if="hit.play">{{ count(hit.play) }} 播放</span>
                <span>{{ date(hit.pubdate) }}</span>
              </span>
            </span>
          </div>
        </li>
      </ul>
      <div v-if="biliLoaded && !biliHits.length && !biliLoading" class="dim center" data-role="bili-empty">
        没有搜到视频，换个关键词试试。
      </div>
      <button
        v-if="biliHasMore"
        type="button"
        class="more"
        :disabled="biliLoading"
        data-action="bili-more"
        @click="moreBili"
      >{{ biliLoading ? "加载中…" : "更多结果" }}</button>
      </div>

      <aside class="preview" data-role="bili-preview-pane">
        <template v-if="biliSelected">
          <template v-if="biliProbing && !biliPreview">
            <p class="dim" data-role="bili-loading">读取视频信息…</p>
          </template>
          <p v-else-if="biliPreviewError" class="error" data-role="bili-preview-error">{{ biliPreviewError }}</p>
          <template v-else-if="biliPreview">
            <h2 data-role="bili-title">{{ biliPreview.title }}</h2>
            <p class="preview-tags">
              <span class="tag">{{ biliPreview.series ? `合集 ${biliPreview.episodes.length} P` : "单个视频" }}</span>
              <a class="link" :href="biliUrl(biliHits.find((h) => h.bvid === biliSelected)!)" target="_blank" rel="noreferrer" data-action="open-bili">B 站 ↗</a>
            </p>
            <p class="preview-status" data-role="bili-status">
              共 {{ clock(biliPreview.episodes.reduce((n, e) => n + e.durationSec, 0)) }}
              <span v-if="biliPreview.commentsScanned" class="dim">· 已扫描评论 {{ biliPreview.commentsScanned }} 条</span>
            </p>
            <ul v-if="biliPreview.episodes.length > 1" class="versions" data-role="bili-episodes">
              <li v-for="e in biliPreview.episodes.slice(0, 12)" :key="e.index">
                <span class="version static">
                  <span class="v-num">P{{ e.index }}</span>
                  <span class="v-date">{{ e.title }}</span>
                  <span class="v-size dim">{{ clock(e.durationSec) }}</span>
                </span>
              </li>
              <li v-if="biliPreview.episodes.length > 12" class="dim small">… 共 {{ biliPreview.episodes.length }} P</li>
            </ul>
            <p v-if="biliPreview.description" class="desc" data-role="bili-desc">{{ biliPreview.description.slice(0, 400) }}</p>
            <ul v-if="biliPreview.textbookHints.length" class="hints" data-role="bili-hints">
              <li v-for="h in biliPreview.textbookHints" :key="h">📖 {{ h }}</li>
            </ul>
          </template>
        </template>
        <p v-else class="dim" data-role="preview-empty">搜索后点一个视频，这里显示分 P、时长、简介和教材线索。</p>
        <button
          v-if="biliSelected && biliPreview"
          type="button"
          class="import"
          :disabled="biliImporting"
          data-action="import-bili"
          @click="importBili"
        >{{ biliImporting ? biliStage || "下载中…" : biliImportedId ? "已导入 · 打开课程" : "下载并导入" }}</button>
        <p v-if="biliSelected && biliPreview" class="dim small">下载到本地后自动分章、提取字幕；大合集可能需要几十分钟。</p>
      </aside>
    </div>
    </template>

    <template v-else-if="source === 'spec'">
    <form class="search" data-role="spec-search" @submit.prevent="probeSpecNumber(specInput)">
      <span class="search-icon">📐</span>
      <input
        v-model="specInput"
        type="search"
        spellcheck="false"
        placeholder="规范号，例如 38.331（NR RRC）"
        aria-label="3GPP 规范号"
        data-role="spec-number"
      />
      <select v-model="specRelease" class="cat" aria-label="Release" data-role="spec-release" @change="changeSpecRelease">
        <option v-for="r in SPEC_RELEASES" :key="r.release" :value="r.release">
          Rel-{{ r.release }}{{ r.note ? ` · ${r.note}` : "" }}
        </option>
      </select>
      <button type="submit" class="go" :disabled="specProbing" data-action="spec-probe">
        {{ specProbing ? "查询…" : "查版本" }}
      </button>
    </form>

    <p class="meta" data-role="spec-meta">
      5G（38 系列）常用规范 · 默认 <b>Rel-16</b> 的最新冻结版；也可输入其它规范号。
    </p>
    <p v-if="specError" class="error" data-role="spec-error">{{ specError }}</p>

    <div class="body">
      <ul class="cards specs" data-role="spec-list">
        <li
          v-for="[number, title] in COMMON_SPECS"
          :key="number"
          class="card spec"
          :class="{ selected: specPreview?.meta.number === number }"
          :data-spec="number"
        >
          <button type="button" class="card-main" data-action="pick-spec" @click="probeCommonSpec(number)">
            <span class="card-title"><span class="tag">TS {{ number }}</span> {{ title }}</span>
            <span class="card-tags"><span>5G · 38 系列</span></span>
          </button>
        </li>
      </ul>

      <aside class="preview" data-role="spec-preview-pane">
        <template v-if="specPreview">
          <h2>TS {{ specPreview.meta.number }}</h2>
          <p class="preview-authors">{{ specPreview.meta.title }}</p>
          <p class="preview-tags">
            <span class="tag">3GPP</span>
            <span>Rel-{{ specPreview.meta.release }}</span>
            <a class="link" :href="specPreview.meta.url" target="_blank" rel="noreferrer" data-action="open-3gpp">3GPP ↗</a>
          </p>
          <p class="preview-status" data-role="spec-status">
            共 {{ specVersions.length }} 个版本 · 推荐
            <b>{{ specActive?.version }}</b>
            <span v-if="specActive" class="dim">{{ specActive.frozen ? "冻结版" : "草案" }} · {{ specActive.date }}</span>
          </p>
          <div v-if="specProbing" class="dim" data-role="spec-loading">读取版本列表…</div>
          <ul v-else class="versions" data-role="spec-versions">
            <li v-for="v in specVersions.slice(0, 12)" :key="v.code">
              <button
                type="button"
                class="version"
                :class="{ active: specActive?.code === v.code }"
                :data-version="v.code"
                data-action="choose-version"
                @click="specChosen = v"
              >
                <span class="v-num">V{{ v.version }}</span>
                <span class="v-flag" :class="{ draft: !v.frozen }">{{ v.frozen ? "冻结" : "草案" }}</span>
                <span class="v-date">{{ v.date }}</span>
                <span class="v-size dim">{{ v.size }}</span>
              </button>
            </li>
          </ul>
          <button
            type="button"
            class="import"
            :disabled="specImporting"
            data-action="import-spec"
            @click="importSpecSelected"
          >{{ specImporting ? specStage || "导入中…" : specImportedId ? "已导入 · 打开阅读" : "导入并阅读" }}</button>
          <p class="dim small">下载 docx 并用 pandoc 转成可检索的章节，约 15–30 秒。</p>
        </template>
        <p v-else class="dim" data-role="preview-empty">点一个常用规范，或输入规范号查版本。</p>
      </aside>
    </div>
    </template>

    <template v-else>
    <form class="search" data-role="discover-search" @submit.prevent="submitSearch">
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
        {{ loading ? "加载中…" : mode === "latest" && !text.trim() ? "刷新" : "搜索" }}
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
      <button
        type="button"
        class="translate"
        :class="{ active: translate }"
        :aria-pressed="translate"
        data-action="toggle-translate"
        :title="translate ? '关闭中文对照' : '标题与作者显示中文对照'"
        @click="toggleTranslate"
      >{{ translating ? "翻译中…" : translate ? "中 ✓" : "译" }}</button>
    </nav>

    <div class="batch-actions" aria-label="批量加入专题">
      <button type="button" :aria-pressed="selectingPapers"
        @click="selectingPapers = !selectingPapers; showNotebookPicker = false">批量选择</button>
      <template v-if="selectingPapers">
        <span role="status">已选 {{ pickedPapers.length }} 篇</span>
        <button type="button" :disabled="!pickedPapers.length || queueBusy" @click="pickNotebook">加入专题</button>
        <button type="button" :disabled="!pickedPapers.length || queueBusy"
          @click="pickedPapers = []; showNotebookPicker = false">清空选择</button>
      </template>
    </div>
    <details v-if="selectingPapers && pickedPapers.length" class="batch-actions">
      <summary>已选文献清单</summary>
      <ul>
        <li v-for="item in pickedPapers" :key="item.arxivId">
          {{ item.title }}
          <button type="button" :disabled="queueBusy"
            @click="pickedPapers = pickedPapers.filter(paper => paper.arxivId !== item.arxivId)">移除</button>
        </li>
      </ul>
    </details>
    <form v-if="showNotebookPicker && selectingPapers" class="batch-actions" @submit.prevent="queueSelection">
      <label>目标专题
        <select v-model="notebookTarget" :disabled="queueBusy">
          <option value="">新建专题</option>
          <option v-for="item in notebookChoices" :key="item.id" :value="item.id">{{ item.title }}</option>
        </select>
      </label>
      <label v-if="!notebookTarget">专题名称
        <input v-model="notebookTitle" :disabled="queueBusy" required />
      </label>
      <button :disabled="queueBusy || (!notebookTarget && !notebookTitle.trim())">
        {{ notebookTarget ? "添加到专题" : "新建专题并添加" }}
      </button>
      <button type="button" :disabled="queueBusy" @click="showNotebookPicker = false">取消</button>
      <p v-if="queueError" role="alert">{{ queueError }}</p>
    </form>

    <p v-if="loaded && !error" class="meta" data-role="discover-meta">
      {{ total > 0 ? `共 ${total} 篇 · ${resultSort}` : "没有匹配的论文" }}
      <span v-if="queryLabel && mode !== 'latest'" class="dim" :title="resultQuery">· {{ queryLabel }}</span>
    </p>
    <p v-if="error" class="error" data-role="discover-error">{{ error }}</p>

    <div class="body">
      <ul v-if="papers.length" class="cards" data-role="discover-list">
        <li
          v-for="paper in papers"
          :key="paper.arxivId"
          class="card"
          :class="{ selected: selected?.arxivId === paper.arxivId, imported: importedPaper === paperKey(paper) }"
          :data-paper-id="paper.arxivId"
        >
          <input v-if="selectingPapers" type="checkbox" class="batch-select"
            :checked="pickedPapers.some(item => item.arxivId === paperKey(paper))"
            :aria-label="`选择 ${paper.title}`" :disabled="queueBusy" @change="togglePicked(paper)" />
          <button type="button" class="card-main" data-action="pick-paper" @click="pick(paper)">
            <span class="card-title">{{ paper.title }}</span>
            <span v-if="translate && zh[paper.arxivId]?.title" class="card-title zh" data-role="card-title-zh">{{ zh[paper.arxivId].title }}</span>
            <span class="card-authors">
              <span class="avatar" aria-hidden="true">{{ paper.authors[0]?.trim()?.[0] ?? "·" }}</span>
              <span class="author-line">{{ authorLine(paper) }}</span>
              <span v-if="translate && zh[paper.arxivId]?.authors" class="zh author-zh" data-role="card-authors-zh">{{ zh[paper.arxivId].authors }}</span>
            </span>
            <span class="card-abstract">{{ paper.abstract }}</span>
            <span v-if="translate && zh[paper.arxivId]?.abstract" class="card-abstract zh" data-role="card-abstract-zh">{{ zh[paper.arxivId].abstract }}</span>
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
            @click="importSelected(paper)"
          >导入</button>
        </li>
      </ul>
      <p v-else-if="loaded && !loading && !error" class="hint" data-role="discover-empty">
        可尝试更具体的主题、英文关键词、论文标题或 arXiv 编号。
      </p>

      <aside class="preview" data-role="paper-preview-pane">
        <template v-if="selected">
          <h2>{{ selected.title }}</h2>
          <h2 v-if="translate && zh[selected.arxivId]?.title" class="zh" data-role="preview-title-zh">{{ zh[selected.arxivId].title }}</h2>
          <p class="preview-authors">{{ selected.authors.join(", ") }}</p>
          <p v-if="translate && zh[selected.arxivId]?.authors && zh[selected.arxivId].authors !== selected.authors.join(', ')" class="preview-authors zh" data-role="preview-authors-zh">{{ zh[selected.arxivId].authors }}</p>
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
          <p v-if="translate && (zh[selected.arxivId]?.abstractFull || zh[selected.arxivId]?.abstract)" class="preview-abstract zh" data-role="preview-abstract-zh">{{ zh[selected.arxivId].abstractFull || zh[selected.arxivId].abstract }}</p>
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
            @click="importSelected()"
          >{{ importing ? stage || "导入中…" : importedPaper === paperKey(selected) ? "已导入 · 打开阅读" : "导入并阅读" }}</button>
          <p class="dim small">下载 PDF 与正文，生成章节锚点，约 10–30 秒。</p>
        </template>
        <p v-else class="dim" data-role="preview-empty">点一篇论文看摘要，再决定是否导入。</p>
      </aside>
    </div>
    </template>
  </section>
</template>

<style scoped>
.batch-actions { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 6px 14px; }
.batch-actions label { display: flex; align-items: center; gap: 6px; }
.batch-actions button, .batch-actions input, .batch-actions select {
  padding: 5px 8px; border: 1px solid var(--line); border-radius: 6px;
  background: var(--panel); color: var(--fg); font: inherit;
}
.batch-actions li { margin-block: 4px; }
.batch-actions summary { cursor: pointer; }
.batch-actions button:enabled { cursor: pointer; }
.batch-actions [aria-pressed="true"] { background: var(--accent-soft); color: var(--accent); }
.batch-actions [role="alert"] { margin: 0; color: var(--danger); }
.batch-select { margin-inline: 8px 0; flex-shrink: 0; }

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
/* catalogue switch: arXiv papers | 3GPP specs */
.page-kind {
  font-size: 13px;
  font-weight: 600;
  color: var(--fg-dim);
  letter-spacing: 0.02em;
}
/* 3GPP version list: newest first, frozen versions emphasised */
.versions {
  margin: 8px 0 12px;
  padding: 0;
  list-style: none;
  max-height: 260px;
  overflow: auto;
  border: 1px solid var(--line);
  border-radius: 8px;
}
.version {
  display: grid;
  grid-template-columns: 84px 40px 1fr auto;
  gap: 8px;
  align-items: center;
  width: 100%;
  padding: 7px 10px;
  border: 0;
  border-bottom: 1px solid var(--line);
  background: transparent;
  color: var(--fg);
  text-align: left;
  font-size: 12px;
  cursor: pointer;
}
.version:last-child {
  border-bottom: 0;
}
.version:hover {
  background: var(--bg-hover);
}
.version.active {
  background: var(--accent-soft);
}
.v-num {
  font-weight: 600;
}
.v-flag {
  font-size: 11px;
  color: var(--fg-dim);
}
.v-flag.draft {
  color: var(--danger);
}
.specs .card-title {
  display: flex;
  gap: 8px;
  align-items: baseline;
}

/* the papers already imported sit above the arXiv feed: one page, two halves */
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
  color: var(--on-accent);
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
  min-height: 0;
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
/* the Chinese echo: same size as the English line it mirrors, slightly lighter */
.card-title.zh,
.preview h2.zh {
  font-weight: 500;
  color: var(--fg);
}
.card-authors {
  flex-wrap: wrap;
}
.card-authors .author-line {
  min-width: 0;
}
.card-authors .zh,
.preview-authors.zh,
.card-abstract.zh,
.preview-abstract.zh {
  color: var(--fg);
}
.card-abstract.zh {
  margin-top: 2px;
  -webkit-line-clamp: 2;
}
.card-authors .author-zh {
  flex-basis: 100%;
  padding-left: 26px; /* under the names, past the avatar */
}
.translate {
  flex: 0 0 auto;
  margin-left: auto;
  padding: 3px 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: transparent;
  color: var(--fg-dim);
  font-size: 12px;
  cursor: pointer;
}
.translate.active {
  color: var(--accent);
  border-color: var(--accent);
  background: var(--accent-soft);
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
  color: var(--on-accent);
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

/* ---- B 站课程 ---- */
/* the list and its "more" button stack in one column; `.more` is width:100%
   of *this* column, not a flex sibling of the list (which squeezed the cards
   to nothing: 8 px wide). */
.list-col {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  min-height: 0;
}
.bili-main {
  display: flex;
  flex-direction: row;
  gap: 14px;
  align-items: center; /* the cover is a fixed 16:9 tile, the text block is centred against it */
  width: 100%;
  min-width: 0;
  color: var(--fg);
  cursor: pointer;
}
/* Every cover is shown in the same 16:9 tile whatever its native size or
   orientation (B 站 returns 16:10, 4:3 and portrait covers): `cover` crops
   the overflow so the grid stays even; `object-position: left` keeps the
   title text that UP hosts put on the left edge of their covers. */
.bili-card .thumb {
  flex: 0 0 168px;
  width: 168px;
  aspect-ratio: 16 / 9;
  object-fit: cover;
  object-position: left center;
  border-radius: 8px;
  background: var(--bg-hover);
}
.bili-card .card-body {
  flex: 1 1 auto;
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  color: var(--fg);
}
.bili-card .card-title {
  display: block;
  overflow: hidden;
  color: var(--fg);
}
.more {
  display: block;
  flex: 0 0 auto;
  width: 100%;
  margin: 8px 0 0;
  padding: 8px;
  border-radius: 8px;
  border: 1px solid var(--line);
  background: var(--panel);
  color: var(--fg);
  cursor: pointer;
}
.more:disabled {
  opacity: 0.6;
}
.center {
  text-align: center;
  padding: 24px 0;
}
.version.static {
  cursor: default;
  text-align: left;
}
.hints {
  list-style: none;
  margin: 8px 0 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--fg);
}
.desc {
  margin: 10px 0 0;
  font-size: 13px;
  line-height: 1.5;
  color: var(--fg-dim);
  white-space: pre-line;
  max-height: 180px;
  overflow: auto;
}
</style>
