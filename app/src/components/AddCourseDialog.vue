<script setup lang="ts">
// "Add course" dialog: point at a directory, scan it (videos / PDF /
// transcripts / index), then register it as a course package.
import { computed, ref, watch } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCoursesStore } from "../stores/courses";
import {
  probeBilibili,
  importBilibili,
  attachTextbook,
  downloadTextbook,
  onBilibiliProgress,
  probeOcw,
  importOcw,
  cancelTask,
  onOcwProgress,
  probePaper,
  importPaper,
  onPaperProgress,
  discoverPapers,
  courseStatus,
  type BilibiliPreview,
  type FeedPaper,
  type PaperPreview,
  type OcwCourse,
  type Course,
  type CourseScan,
  type CourseStatus,
} from "../api";

const props = defineProps<{ visible: boolean; initialTab?: "course" | "paper" }>();
/** Two different jobs: a course has videos/lectures, a paper is one arXiv PDF. */
type ImportTab = "course" | "paper";
const tab = ref<ImportTab>(props.initialTab === "paper" ? "paper" : "course");
const courseSource = ref<"bili" | "ocw" | "local">("bili");
const COURSE_SOURCES: Array<{ id: "bili" | "ocw" | "local"; label: string }> = [
  { id: "bili", label: "B 站链接" },
  { id: "ocw", label: "开放课程网站" },
  { id: "local", label: "本地文件夹" },
];
/** Shown after a long import so "did everything arrive?" has an answer. */
const summary = ref<{ course: Course; status: CourseStatus | null } | null>(null);
const summaryLoading = ref(false);
const emit = defineEmits<{ close: []; added: [course: Course] }>();
const store = useCoursesStore();

const path = ref("");
const title = ref("");
const instructor = ref("");
const scan = ref<CourseScan | null>(null);
const scanning = ref(false);
const biliUrl = ref("");
const biliTitle = ref("");
const biliBase = ref("");
const biliPreview = ref<BilibiliPreview | null>(null);
const probing = ref(false);
const importing = ref(false);
const cancelling = ref(false);

/** Stops a running import at its next checkpoint; downloaded files stay. */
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

const summaryWarnings = computed(() => {
  const status = summary.value?.status;
  if (!status) return [];
  const warnings: string[] = [];
  if (status.videos === 0) warnings.push("没有找到视频文件。");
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
const biliPercent = ref(0);
const biliStage = ref("");
const biliPdf = ref("");
const ocwUrl = ref("");
const ocwProxy = ref(localStorage.getItem("ocw.proxy") ?? "");
const ocwBase = ref("");
const ocwTitle = ref("");
const ocwPreview = ref<OcwCourse | null>(null);
const ocwProbing = ref(false);
const ocwImporting = ref(false);
const ocwStage = ref("");
const ocwDone = ref(0);
const ocwTotal = ref(0);
const ocwWithVideos = ref(true);
const ocwTranscribe = ref(true);
const ocwBilibili = ref("");

const paperInput = ref("");
const paperBase = ref("");
const paperPreview = ref<PaperPreview | null>(null);
const paperProbing = ref(false);
const paperImporting = ref(false);
const paperStage = ref("");
/** 探索: newest papers from the arXiv API, as a search / listing / author feed. */
const PAPER_FEEDS: Array<{ id: "latest" | "search" | "author"; label: string; hint: string }> = [
  { id: "latest", label: "最新", hint: "cs.LG / cs.CV / …" },
  { id: "search", label: "搜索", hint: "关键词，如 sliding window attention" },
  { id: "author", label: "作者", hint: "姓名，如 Yann LeCun" },
];
const PAPER_CATEGORIES = ["cs.LG", "cs.CV", "cs.CL", "cs.AI", "cs.NI", "cs.IT", "cs.RO", "stat.ML"];
const feedMode = ref<"latest" | "search" | "author">("latest");
const feedCategory = ref("cs.LG");
const feedText = ref("");
const feedPapers = ref<FeedPaper[]>([]);
const feedTotal = ref(0);
const feedLoading = ref(false);
const feedLoaded = ref(false);
const feedError = ref("");
const FEED_PAGE = 20;

/** The arXiv query the three feed modes map to. */
function feedInput(): string {
  const text = feedText.value.trim();
  if (feedMode.value === "author") return text ? `au:${text}` : "";
  if (feedMode.value === "search") return text;
  return "";
}

async function loadFeed() {
  if (feedLoading.value) return;
  feedLoading.value = true;
  feedError.value = "";
  try {
    const feed = await discoverPapers(feedInput(), feedCategory.value, FEED_PAGE);
    feedPapers.value = feed.papers;
    feedTotal.value = feed.total;
    feedLoaded.value = true;
  } catch (e) {
    feedPapers.value = [];
    feedTotal.value = 0;
    feedError.value = message(e);
  } finally {
    feedLoading.value = false;
  }
}

watch(tab, (next) => {
  if (next === "paper" && !feedLoaded.value && !feedLoading.value) void loadFeed();
});

function switchFeed(mode: "latest" | "search" | "author") {
  if (feedMode.value === mode) return;
  feedMode.value = mode;
  void loadFeed();
}

/** Picks a discovered paper for import: fills the id box and probes it. */
async function pickFeedPaper(paper: FeedPaper) {
  paperInput.value = paper.version || paper.arxivId;
  await probePaperInfo();
}

function authorLine(paper: FeedPaper): string {
  const names = paper.authors;
  if (names.length === 0) return "";
  if (names.length <= 3) return names.join(", ");
  return `${names.slice(0, 3).join(", ")} 等 ${names.length} 人`;
}
const adding = ref(false);
const error = ref("");

watch(
  () => props.visible,
  (visible) => {
    if (!visible) return;
    tab.value = props.initialTab === "paper" ? "paper" : "course";
    summary.value = null;
    paperInput.value = "";
    paperBase.value = "";
    paperPreview.value = null;
    paperProbing.value = false;
    paperImporting.value = false;
    paperStage.value = "";
    feedPapers.value = [];
    feedTotal.value = 0;
    feedLoaded.value = false;
    feedError.value = "";
    path.value = "";
    title.value = "";
    instructor.value = "";
    scan.value = null;
    error.value = "";
    scanning.value = false;
    adding.value = false;
    biliUrl.value = "";
    biliTitle.value = "";
    biliBase.value = "";
    biliPreview.value = null;
    probing.value = false;
    importing.value = false;
    biliPercent.value = 0;
    biliStage.value = "";
    biliPdf.value = "";
    ocwUrl.value = "";
    ocwBase.value = "";
    ocwTitle.value = "";
    ocwPreview.value = null;
    ocwProbing.value = false;
    ocwImporting.value = false;
    ocwStage.value = "";
    ocwDone.value = 0;
    ocwTotal.value = 0;
    ocwWithVideos.value = true;
    ocwTranscribe.value = true;
    ocwBilibili.value = "";
  },
);

const totalSeconds = computed(() =>
  (biliPreview.value?.episodes ?? []).reduce((sum, ep) => sum + (ep.durationSec || 0), 0),
);

const canAdd = computed(
  () =>
    !!scan.value &&
    (scan.value.videos.length > 0 || scan.value.pdf !== null) &&
    !adding.value,
);

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

async function doScan() {
  const target = path.value.trim();
  if (!target) {
    error.value = "请填写课程目录";
    return;
  }
  scanning.value = true;
  error.value = "";
  try {
    const result = await store.scan(target);
    scan.value = result;
    title.value = result.title;
  } catch (e) {
    scan.value = null;
    error.value = message(e);
  } finally {
    scanning.value = false;
  }
}

async function pickFolder() {
  error.value = "";
  try {
    const picked = await open({
      directory: true,
      multiple: false,
      title: "选择课程目录",
    });
    const target = Array.isArray(picked) ? picked[0] : picked;
    if (!target) return;
    path.value = target;
    await doScan();
  } catch (e) {
    error.value = message(e);
  }
}

async function probeBili() {
  const url = biliUrl.value.trim();
  if (!url) {
    error.value = "请填写 B 站视频地址";
    return;
  }
  probing.value = true;
  error.value = "";
  biliPreview.value = null;
  try {
    const preview = await probeBilibili(url);
    biliPreview.value = preview;
    biliTitle.value = preview.title;
  } catch (e) {
    error.value = message(e);
  } finally {
    probing.value = false;
  }
}

async function pickBiliBase() {
  const picked = await open({
    directory: true,
    multiple: false,
    title: "选择保存位置",
  });
  const target = Array.isArray(picked) ? picked[0] : picked;
  if (target) biliBase.value = target;
}

async function pickPdf() {
  const picked = await open({
    multiple: false,
    title: "选择教材 PDF",
    filters: [{ name: "PDF", extensions: ["pdf"] }],
  });
  const target = Array.isArray(picked) ? picked[0] : picked;
  if (target) biliPdf.value = target;
}

function searchForTextbook() {
  const hint = biliPreview.value?.textbookHints[0] ?? biliPreview.value?.title ?? "";
  if (!hint) return;
  void openUrl(`https://www.bing.com/search?q=${encodeURIComponent(`${hint} pdf`)}`);
}

function openFirstLink() {
  const link = biliPreview.value?.links[0];
  if (link) void openUrl(link);
}

async function doImport() {
  if (!biliPreview.value || importing.value) return;
  importing.value = true;
  error.value = "";
  biliPercent.value = 0;
  biliStage.value = "下载中";
  let stop: (() => void) | undefined;
  try {
    stop = await onBilibiliProgress((event) => {
      biliPercent.value = Math.round(event.percent);
      if (event.stage === "register") biliStage.value = "整理课程";
      if (event.detail) biliStage.value = event.detail;
    });
  } catch {
    stop = undefined;
  }
  try {
    const course = await importBilibili(
      biliUrl.value.trim(),
      biliBase.value.trim() || null,
      biliTitle.value.trim() || null,
    );
    if (biliPdf.value.trim()) {
      biliStage.value = "复制教材";
      const updated = await attachTextbook(course.id, biliPdf.value.trim());
      void finishImport(updated);
    } else if (biliPreview.value?.links.length) {
      biliStage.value = "自动查找教材";
      const updated = await downloadTextbook(course.id, biliPreview.value.links).catch(
        () => null,
      );
      void finishImport(updated ?? course);
    } else {
      void finishImport(course);
    }
  } catch (e) {
    error.value = message(e);
  } finally {
    importing.value = false;
    stop?.();
  }
}

async function probeOcwCourse() {
  const url = ocwUrl.value.trim();
  if (!url) {
    error.value = "请填写开放课程页面地址";
    return;
  }
  error.value = "";
  ocwPreview.value = null;
  ocwProbing.value = true;
  try {
    const preview = await probeOcw(url, ocwProxy.value);
    ocwPreview.value = preview;
    if (!ocwTitle.value.trim()) ocwTitle.value = preview.title;
  } catch (e) {
    error.value = message(e);
  } finally {
    ocwProbing.value = false;
  }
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

async function importPaperCourse() {
  if (!paperPreview.value || paperImporting.value) return;
  paperImporting.value = true;
  cancelling.value = false;
  error.value = "";
  paperStage.value = "读取 arXiv 元数据…";
  let stop: (() => void) | undefined;
  try {
    stop = await onPaperProgress((event) => {
      paperStage.value = event.detail || event.stage;
    });
  } catch {
    stop = undefined;
  }
  try {
    const course = await importPaper(
      paperInput.value.trim(),
      paperBase.value.trim() || undefined,
    );
    paperStage.value = "";
    await finishImport(course);
  } catch (e) {
    error.value = message(e);
  } finally {
    stop?.();
    paperImporting.value = false;
  }
}

async function pickOcwBase() {
  const target = await open({ directory: true, multiple: false, title: "选择保存位置" });
  if (typeof target === "string") ocwBase.value = target;
}

async function importOcwCourse() {
  if (!ocwPreview.value || ocwImporting.value) return;
  ocwImporting.value = true;
  cancelling.value = false;
  error.value = "";
  ocwStage.value = "下载讲义";
  ocwDone.value = 0;
  ocwTotal.value = ocwPreview.value.handouts.length;
  localStorage.setItem("ocw.proxy", ocwProxy.value.trim());
  const stopLabel = ocwWithVideos.value ? "下载视频" : "整理课程";
  let stop: (() => void) | undefined;
  try {
    stop = await onOcwProgress((event) => {
      ocwStage.value =
        event.stage === "handout"
          ? "下载讲义"
          : event.stage === "video"
            ? stopLabel
            : event.stage === "transcribe"
              ? "本地转录"
              : "整理课程";
      if (typeof event.done === "number") ocwDone.value = event.done;
      if (typeof event.total === "number") ocwTotal.value = event.total;
    });
  } catch {
    stop = undefined;
  }
  try {
    const course = await importOcw(
      ocwUrl.value.trim(),
      ocwBase.value.trim() || null,
      ocwProxy.value,
      ocwTitle.value.trim() || null,
      ocwWithVideos.value,
      ocwTranscribe.value,
      ocwBilibili.value,
    );
    await finishImport(course);
  } catch (e) {
    error.value = message(e);
  } finally {
    ocwImporting.value = false;
    cancelling.value = false;
    stop?.();
  }
}

async function submit() {
  if (!canAdd.value) return;
  adding.value = true;
  error.value = "";
  try {
    const course = await store.add(
      path.value.trim(),
      title.value.trim() || null,
      instructor.value.trim() || null,
    );
    emit("added", course);
  } catch (e) {
    error.value = message(e);
  } finally {
    adding.value = false;
  }
}
</script>

<template>
  <div v-if="visible" class="backdrop" data-add-course-dialog @click.self="emit('close')">
    <div class="dialog" role="dialog" :aria-label="tab === 'paper' ? '添加论文' : '添加课程'">
      <header class="head">
        <h2>{{ tab === "paper" ? "添加论文" : "添加课程" }}</h2>
        <button type="button" class="close" data-action="close-add-course" @click="emit('close')">
          ✕
        </button>
      </header>

      <div class="kind-switch" role="tablist" aria-label="要添加什么">
        <button
          type="button"
          role="tab"
          data-action="import-tab-course"
          :class="{ active: tab === 'course' }"
          :aria-selected="tab === 'course'"
          @click="tab = 'course'"
        >
          🎬 课程 <span class="sub">视频 + 讲义</span>
        </button>
        <button
          type="button"
          role="tab"
          data-action="import-tab-paper"
          :class="{ active: tab === 'paper' }"
          :aria-selected="tab === 'paper'"
          @click="tab = 'paper'"
        >
          📄 论文 <span class="sub">一篇 arXiv</span>
        </button>
      </div>

      <section v-if="summary || summaryLoading" class="summary" data-role="import-summary">
        <h3>导入结束</h3>
        <p v-if="summaryLoading">正在统计文件…</p>
        <ul v-else-if="summary" class="facts">
          <li>
            <span class="label">课程</span>
            <span data-role="summary-title">{{ summary.course.title }}</span>
          </li>
          <li>
            <span class="label">视频</span>
            <span data-role="summary-videos">{{ summary.status?.videos ?? 0 }} 集</span>
          </li>
          <li>
            <span class="label">字幕</span>
            <span data-role="summary-transcripts">{{ summary.status?.transcripts ?? 0 }} 集</span>
          </li>
          <li>
            <span class="label">教材</span>
            <span data-role="summary-textbook">{{
              summary.status?.textbook
                ? `${summary.status.textbook}（${summary.status.textbookPages ?? "?"} 页）`
                : "未附教材"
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
            打开课程
          </button>
          <button type="button" class="secondary" data-action="dismiss-summary" @click="openImported">
            关闭
          </button>
        </div>
      </section>

      <div v-show="tab === 'course'" class="tab-pane" data-role="import-pane-course">
      <div class="source-switch" role="tablist" aria-label="课程来源">
        <button
          v-for="src in COURSE_SOURCES"
          :key="src.id"
          type="button"
          role="tab"
          :class="{ active: courseSource === src.id }"
          :aria-selected="courseSource === src.id"
          :data-source="src.id"
          @click="courseSource = src.id"
        >{{ src.label }}</button>
      </div>

      <section v-show="courseSource === 'bili'" class="bili">
        <h3>从 B 站导入</h3>
        <div class="row">
          <input
            v-model="biliUrl"
            type="text"
            spellcheck="false"
            placeholder="https://www.bilibili.com/video/BV…"
            data-role="bilibili-url"
            :disabled="importing"
            @keydown.enter="probeBili"
          />
          <button
            type="button"
            class="secondary"
            :disabled="probing || importing"
            data-action="probe-bilibili"
            @click="probeBili"
          >
            {{ probing ? "解析中…" : "解析" }}
          </button>
        </div>
        <div v-if="biliPreview" class="bili-preview" data-role="bilibili-preview">
          <strong>{{ biliPreview.title }}</strong>
          <span>
            · {{ biliPreview.series ? "系列课 " : "" }}{{ biliPreview.episodes.length }} 集 ·
            {{ Math.round(totalSeconds / 60) }} 分钟
          </span>
          <span v-if="biliPreview.commentsScanned" class="bili-comments" data-role="bilibili-comments">
            已扫描评论 {{ biliPreview.commentsScanned }} 条
          </span>
        </div>
        <div class="row">
          <input
            v-model="biliBase"
            type="text"
            spellcheck="false"
            placeholder="保存位置（默认 ~/Videos）"
            data-role="bilibili-base"
            :disabled="importing"
          />
          <button
            type="button"
            class="secondary"
            :disabled="importing"
            data-action="pick-bilibili-dir"
            @click="pickBiliBase"
          >
            选择目录…
          </button>
        </div>
        <div class="row">
          <input
            v-model="biliTitle"
            type="text"
            placeholder="课程名（默认用视频标题）"
            data-role="bilibili-title"
            :disabled="importing"
          />
        </div>
        <div v-if="biliPreview?.textbookHints.length" class="bili-hints" data-role="bilibili-hints">
          <p class="label">简介与评论里提到的教材</p>
          <ul class="hint-list">
            <li v-for="hint in biliPreview.textbookHints" :key="hint">{{ hint }}</li>
          </ul>
          <p v-if="biliPreview.accessCodes.length" class="bili-codes" data-role="bilibili-codes">
            网盘提取码：{{ biliPreview.accessCodes.join(" / ") }}
          </p>
          <div class="row">
            <button type="button" class="ghost" data-action="search-textbook" @click="searchForTextbook">
              搜索这本书的 PDF
            </button>
            <button
              v-if="biliPreview.links.length"
              type="button"
              class="ghost"
              data-action="open-bilibili-link"
              @click="openFirstLink"
            >
              打开简介里的链接
            </button>
          </div>
        </div>
        <div class="row">
          <input
            :value="biliPdf"
            type="text"
            readonly
            placeholder="教材 PDF（可选，选好后下载完成时自动挂上）"
            data-role="bilibili-pdf"
          />
          <button
            type="button"
            class="secondary"
            :disabled="importing"
            data-action="pick-bilibili-pdf"
            @click="pickPdf"
          >
            选择 PDF…
          </button>
        </div>
        <p v-if="importing" class="bili-progress" data-role="bilibili-progress">
          <span>{{ biliStage }}</span>
          <span>{{ biliPercent }}%</span>
        </p>
        <div class="row">
          <button
            type="button"
            class="primary"
            :disabled="!biliPreview || importing"
            data-action="import-bilibili"
            @click="doImport"
          >
            {{ importing ? `下载中 ${biliPercent}%` : "下载并添加" }}
          </button>
          <button
            v-if="importing"
            type="button"
            class="secondary"
            :disabled="cancelling"
            data-action="cancel-import"
            @click="stopImport"
          >
            {{ cancelling ? "取消中…" : "取消" }}
          </button>
        </div>
        <p class="hint">
          下载完成后自动识别章节。需要本机已安装 <code>yt-dlp</code>（含字幕时优先用字幕分章）。
          仅用于个人学习，请勿传播下载内容。
        </p>
      </section>

      <section v-show="courseSource === 'ocw'" class="block">
        <h3>从开放课程网站导入（OCW）</h3>
        <div class="row">
          <input
            v-model="ocwUrl"
            type="text"
            spellcheck="false"
            placeholder="https://ocw.nycu.edu.tw/?post_type=course_page&p=…"
            data-role="ocw-url"
            :disabled="ocwImporting"
            @keydown.enter="probeOcwCourse"
          />
          <button
            type="button"
            class="secondary"
            :disabled="ocwProbing || ocwImporting"
            data-action="probe-ocw"
            @click="probeOcwCourse"
          >
            {{ ocwProbing ? "解析中…" : "解析" }}
          </button>
        </div>
        <div class="row">
          <input
            v-model="ocwProxy"
            type="text"
            spellcheck="false"
            placeholder="代理（可选，如 http://127.0.0.1:7890；境外课程站常需要）"
            data-role="ocw-proxy"
            :disabled="ocwImporting"
          />
        </div>
        <div v-if="ocwPreview" class="bili-preview" data-role="ocw-preview">
          <strong>{{ ocwPreview.title }}</strong>
          <span v-if="ocwPreview.instructor">· {{ ocwPreview.instructor }}</span>
          <span>· {{ ocwPreview.handouts.length }} 份讲义 · {{ ocwPreview.lectures.length }} 讲</span>
        </div>
        <div class="row">
          <input
            v-model="ocwBase"
            type="text"
            spellcheck="false"
            placeholder="保存位置（默认 ~/Videos）"
            data-role="ocw-base"
            :disabled="ocwImporting"
          />
          <button
            type="button"
            class="secondary"
            :disabled="ocwImporting"
            data-action="pick-ocw-dir"
            @click="pickOcwBase"
          >
            选择目录…
          </button>
        </div>
        <div class="row">
          <input
            v-model="ocwTitle"
            type="text"
            placeholder="课程名（默认用页面标题）"
            data-role="ocw-title"
            :disabled="ocwImporting"
          />
        </div>
        <div class="row">
          <input
            v-model="ocwBilibili"
            type="text"
            spellcheck="false"
            placeholder="B 站镜像链接（可选，如 https://www.bilibili.com/video/BV…；填了就从 B 站下载视频，比 YouTube 快）"
            data-role="ocw-bilibili"
            :disabled="ocwImporting"
          />
        </div>
        <label class="check">
          <input
            v-model="ocwWithVideos"
            type="checkbox"
            data-role="ocw-videos"
            :disabled="ocwImporting || !!ocwBilibili.trim()"
          />
          <span>同时从 YouTube 下载全部视频（未填 B 站链接时生效；需要代理）</span>
        </label>
        <label class="check">
          <input v-model="ocwTranscribe" type="checkbox" data-role="ocw-transcribe" :disabled="ocwImporting" />
          <span>没有字幕时用本地 Whisper 转录（较慢，每讲约十几分钟；需 ~/.venvs/whisper）</span>
        </label>
        <p v-if="ocwImporting" class="bili-progress" data-role="ocw-progress">
          <span>{{ ocwStage }}</span>
          <span>{{ ocwDone }}/{{ ocwTotal }}</span>
        </p>
        <div class="row">
          <button
            type="button"
            class="primary"
            :disabled="!ocwPreview || ocwImporting"
            data-action="import-ocw"
            @click="importOcwCourse"
          >
            {{ ocwImporting ? "导入中…" : "下载讲义并添加" }}
          </button>
          <button
            v-if="ocwImporting"
            type="button"
            class="secondary"
            :disabled="cancelling"
            data-action="cancel-import"
            @click="stopImport"
          >
            {{ cancelling ? "取消中…" : "取消" }}
          </button>
        </div>
        <p class="hint">
          下载页面上的全部讲义 PDF，按顺序合并成一本 <code>textbook.pdf</code>，并按讲义生成章节（点章节直接跳到对应页）。
          境外站点通常需要代理。
        </p>
      </section>

      <div v-show="courseSource === 'local'">
      <p class="hint">
        选择一个文件夹，里面放课程视频（可含一份 PDF 教材）；转写稿放在
        <code>transcripts/</code>，索引放在 <code>data/</code>。
      </p>
      <label class="field">
        <span>课程目录</span>
        <div class="row">
          <input
            v-model="path"
            type="text"
            spellcheck="false"
            placeholder="/Users/you/Videos/某门课"
            data-role="course-path"
            @keydown.enter="doScan"
          />
          <button
            type="button"
            class="secondary"
            :disabled="scanning"
            data-action="pick-course-dir"
            @click="pickFolder"
          >
            选择目录…
          </button>
          <button
            type="button"
            class="secondary"
            :disabled="scanning"
            data-action="scan-course"
            @click="doScan"
          >
            {{ scanning ? "扫描中…" : "扫描" }}
          </button>
        </div>
      </label>

      <div v-if="scan" class="scan" data-role="scan-summary">
        <ul class="facts">
          <li>
            <span class="label">视频</span>
            <span data-role="scan-videos">{{ scan.videos.length }} 个</span>
          </li>
          <li>
            <span class="label">PDF</span>
            <span data-role="scan-pdf">{{ scan.pdf ?? "无" }}</span>
          </li>
          <li>
            <span class="label">转写稿</span>
            <span data-role="scan-transcripts">{{ scan.transcriptFiles }} 个</span>
          </li>
          <li>
            <span class="label">章节索引</span>
            <span>{{ scan.hasIndex ? "已有" : "无（将只显示视频列表）" }}</span>
          </li>
        </ul>
        <ul v-if="scan.videos.length" class="files">
          <li v-for="name in scan.videos.slice(0, 5)" :key="name">{{ name }}</li>
          <li v-if="scan.videos.length > 5" class="more">
            还有 {{ scan.videos.length - 5 }} 个…
          </li>
        </ul>
      </div>

      <template v-if="scan">
        <label class="field">
          <span>课程名称</span>
          <input v-model="title" type="text" data-role="course-title" />
        </label>
        <label class="field">
          <span>授课教师（可选）</span>
          <input v-model="instructor" type="text" data-role="course-instructor" />
        </label>
      </template>
      </div>

      </div>

      <div v-show="tab === 'paper'" class="tab-pane" data-role="import-pane-paper">
      <section class="block discover" data-role="paper-feed">
        <div class="feed-bar">
          <div class="feed-tabs" role="tablist" aria-label="探索方式">
            <button
              v-for="mode in PAPER_FEEDS"
              :key="mode.id"
              type="button"
              role="tab"
              :class="{ active: feedMode === mode.id }"
              :aria-selected="feedMode === mode.id"
              :data-feed="mode.id"
              @click="switchFeed(mode.id)"
            >{{ mode.label }}</button>
          </div>
          <select
            v-if="feedMode === 'latest'"
            v-model="feedCategory"
            class="feed-cat"
            data-role="feed-category"
            @change="loadFeed"
          >
            <option v-for="c in PAPER_CATEGORIES" :key="c" :value="c">{{ c }}</option>
          </select>
          <input
            v-else
            v-model="feedText"
            type="search"
            spellcheck="false"
            :placeholder="PAPER_FEEDS.find((m) => m.id === feedMode)?.hint"
            data-role="feed-text"
            @keydown.enter="loadFeed"
          />
          <button
            type="button"
            class="secondary"
            :disabled="feedLoading"
            data-action="feed-refresh"
            @click="loadFeed"
          >{{ feedLoading ? "加载中…" : "刷新" }}</button>
        </div>
        <p v-if="feedLoaded && !feedError" class="feed-meta" data-role="feed-meta">
          {{ feedTotal > 0 ? `共 ${feedTotal} 篇，按提交时间倒序` : "没有匹配的论文" }}
        </p>
        <p v-if="feedError" class="error" data-role="feed-error">{{ feedError }}</p>
        <ul v-if="feedPapers.length" class="feed-list" data-role="feed-list">
          <li v-for="paper in feedPapers" :key="paper.arxivId" class="feed-item" :data-paper-id="paper.arxivId">
            <div class="feed-body">
              <button type="button" class="feed-title" data-action="feed-pick" @click="pickFeedPaper(paper)">
                {{ paper.title }}
              </button>
              <p v-if="authorLine(paper)" class="feed-authors">{{ authorLine(paper) }}</p>
              <p class="feed-abstract">{{ paper.abstract }}</p>
              <p class="feed-tags">
                <span class="tag">{{ paper.primaryCategory }}</span>
                <span>{{ paper.published }}</span>
                <span v-if="paper.comment" class="dim">· {{ paper.comment }}</span>
                <span v-if="paper.journalRef" class="dim">· {{ paper.journalRef.trim() }}</span>
              </p>
            </div>
            <button
              type="button"
              class="secondary feed-import"
              :disabled="paperImporting"
              data-action="feed-import"
              @click="pickFeedPaper(paper)"
            >导入</button>
          </li>
        </ul>
        <p v-else-if="feedLoaded && !feedLoading && !feedError" class="hint">
          换个关键词或分类试试。
        </p>
      </section>

      <section class="block">
        <h3>或粘贴 arXiv 编号 / 链接</h3>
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
        <div class="row">
          <input
            v-model="paperBase"
            type="text"
            spellcheck="false"
            placeholder="保存位置（默认 ~/Documents/MatrixStudy-Papers）"
            data-role="paper-base"
            :disabled="paperImporting"
          />
        </div>
        <div v-if="paperPreview" class="bili-preview" data-role="paper-preview">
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
          <button
            v-if="paperImporting"
            type="button"
            class="secondary"
            data-action="cancel-import"
            @click="stopImport"
          >
            {{ cancelling ? "取消中…" : "取消" }}
          </button>
        </div>
        <p v-if="paperStage" class="hint" data-role="paper-progress">{{ paperStage }}</p>
      </section>

      </div>

      <p v-if="error" class="error" data-role="course-error">{{ error }}</p>

      <footer class="foot" v-show="tab === 'course' && courseSource === 'local'">
        <button type="button" class="ghost" data-action="cancel-add-course" @click="emit('close')">
          取消
        </button>
        <button
          type="button"
          class="primary"
          :disabled="!canAdd"
          data-action="confirm-add-course"
          @click="submit"
        >
          {{ adding ? "添加中…" : "添加课程" }}
        </button>
      </footer>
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
  width: min(600px, calc(100vw - 48px));
  max-height: calc(100vh - 48px);
  overflow-y: auto;
  padding: 16px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--bg-elev);
  color: var(--fg);
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.45);
}
.bili {
  margin-bottom: 14px;
  padding-bottom: 12px;
  border-bottom: 1px solid var(--line);
}
.bili h3 {
  margin: 0 0 8px;
  font-size: 12px;
  color: var(--fg-dim);
  font-weight: 500;
}
.bili .row {
  margin-bottom: 8px;
}
.discover {
  margin-bottom: 14px;
  padding-bottom: 12px;
  border-bottom: 1px solid var(--line);
}
.feed-bar {
  display: flex;
  gap: 6px;
  align-items: center;
  margin-bottom: 8px;
}
.feed-tabs {
  display: flex;
  gap: 2px;
  border: 1px solid var(--line);
  border-radius: 6px;
  padding: 2px;
}
.feed-tabs button {
  height: 24px;
  padding: 0 10px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--fg-dim);
  font-size: 12px;
  cursor: pointer;
}
.feed-tabs button.active {
  background: var(--bg-active);
  color: var(--fg);
}
.feed-bar input[type="search"] {
  flex: 1;
  min-width: 0;
}
.feed-cat {
  flex: 0 0 auto;
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg);
  color: var(--fg);
  font: inherit;
  font-size: 12px;
}
.feed-meta {
  margin: 0 0 6px;
  font-size: 11px;
  color: var(--fg-dim);
}
.feed-list {
  list-style: none;
  margin: 0;
  padding: 0;
  max-height: 340px;
  overflow-y: auto;
  border: 1px solid var(--line);
  border-radius: 8px;
}
.feed-item {
  display: flex;
  gap: 10px;
  align-items: flex-start;
  padding: 10px 12px;
  border-bottom: 1px solid var(--line);
}
.feed-item:last-child {
  border-bottom: 0;
}
.feed-item:hover {
  background: var(--bg-hover);
}
.feed-body {
  flex: 1;
  min-width: 0;
}
.feed-title {
  display: block;
  width: 100%;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--fg);
  font: inherit;
  font-size: 13px;
  font-weight: 600;
  text-align: left;
  line-height: 1.35;
  cursor: pointer;
}
.feed-title:hover {
  color: var(--accent);
}
.feed-authors {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--fg-dim);
}
.feed-abstract {
  margin: 4px 0 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--fg-dim);
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.feed-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin: 6px 0 0;
  font-size: 11px;
  color: var(--fg-dim);
}
.feed-tags .tag {
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--accent-soft);
  color: var(--accent);
}
.feed-tags .dim {
  opacity: 0.8;
}
.feed-import {
  flex: 0 0 auto;
  height: 26px;
}
.bili-preview {
  display: flex;
  gap: 6px;
  margin: 0 0 8px;
  font-size: 12px;
  color: var(--fg-dim);
}
.bili-preview strong {
  color: var(--fg);
  font-weight: 500;
}
.bili-comments {
  margin-left: auto;
  color: var(--accent);
}
.bili-hints {
  margin: 0 0 10px;
}
.bili-hints .label {
  margin: 0 0 4px;
  color: var(--fg-dim);
  font-size: 11px;
}
.check {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--fg-dim);
  cursor: pointer;
}

.check input {
  accent-color: var(--accent);
}

.hint-list {
  margin: 0 0 8px;
  padding-left: 16px;
  color: var(--fg);
  font-size: 12px;
  line-height: 1.6;
}
.hint-list li {
  word-break: break-all;
}
.bili-codes {
  margin: 0 0 8px;
  color: var(--accent);
  font-size: 12px;
}
.bili-progress {
  display: flex;
  justify-content: space-between;
  margin: 0 0 8px;
  font-size: 12px;
  color: var(--accent);
}
.head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
}
/* Course vs paper: two big halves so the first click already tells the two
   jobs apart, instead of stacking every form into one long scroll. */
.kind-switch {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 6px;
  margin-bottom: 12px;
  padding: 4px;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--bg);
}
.kind-switch button {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  padding: 8px 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--fg-dim);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}
.kind-switch button .sub {
  font-size: 11px;
  opacity: 0.8;
}
.kind-switch button.active {
  background: var(--bg-elev);
  color: var(--fg);
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.35);
}
/* Where the course comes from; only the chosen source is shown. */
.source-switch {
  display: flex;
  gap: 2px;
  margin-bottom: 12px;
  border-bottom: 1px solid var(--line);
}
.source-switch button {
  padding: 6px 10px;
  border: 0;
  border-bottom: 2px solid transparent;
  background: transparent;
  color: var(--fg-dim);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}
.source-switch button.active {
  border-bottom-color: var(--accent);
  color: var(--fg);
}
h2 {
  margin: 0;
  font-size: 14px;
}
.close {
  border: 0;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.summary {
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--bg-elev);
  padding: 10px 12px;
  margin-bottom: 14px;
}
.summary h3 {
  margin: 0 0 8px;
  font-size: 13px;
}
.summary .warnings {
  margin: 8px 0 0;
  padding-left: 18px;
  color: var(--danger);
  font-size: 12px;
  line-height: 1.6;
}
.hint {
  margin: 0 0 12px;
  color: var(--fg-dim);
  font-size: 11px;
  line-height: 1.6;
}
code {
  padding: 1px 4px;
  border-radius: 4px;
  background: var(--bg);
}
.field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-bottom: 10px;
  font-size: 12px;
}
.row {
  display: flex;
  gap: 8px;
}
input {
  flex: 1;
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg);
  color: var(--fg);
  font-size: 12px;
}
.scan {
  margin: 4px 0 10px;
  padding: 8px;
  border: 1px solid var(--line);
  border-radius: 8px;
}
.facts {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 16px;
  margin: 0;
  padding: 0;
  list-style: none;
  font-size: 12px;
}
.label {
  margin-right: 4px;
  color: var(--fg-dim);
}
.files {
  margin: 8px 0 0;
  padding-left: 16px;
  color: var(--fg-dim);
  font-size: 11px;
}
.more {
  list-style: none;
  margin-left: -12px;
}
.error {
  margin: 4px 0;
  color: var(--danger, #e06c75);
  font-size: 12px;
}
.foot {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 12px;
}
button {
  height: 28px;
  padding: 0 12px;
  border-radius: 6px;
  font-size: 12px;
  cursor: pointer;
}
.secondary,
.ghost {
  border: 1px solid var(--line);
  background: var(--bg);
  color: var(--fg);
}
.primary {
  border: 1px solid var(--accent);
  background: var(--accent);
  color: #fff;
}
.primary:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
</style>
