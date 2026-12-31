<script setup lang="ts">
// Root layout: left index tree, middle PDF viewer, right video player. The
// chat pane is a placeholder for the next iteration (streaming + screenshots).

import { ref, computed, watch, onMounted, onBeforeUnmount, nextTick, provide } from "vue";
import { useIndexStore } from "./stores/index";
import { useLinkageStore } from "./stores/linkage";
import { useChatStore } from "./stores/chat";
import { useCoursesStore } from "./stores/courses";
import { useDerivationsStore } from "./stores/derivations";
import { useHighlightsStore } from "./stores/highlights";
import { useFormulasStore } from "./stores/formulas";
import { useSplitLayout, PANE_DRAGGING_KEY } from "./composables/useSplitLayout";
import IndexTree from "./components/IndexTree.vue";
import PdfViewer from "./components/PdfViewer.vue";
import TextbookNotes from "./components/TextbookNotes.vue";
import VideoPlayer from "./components/VideoPlayer.vue";
import ChatPanel from "./components/ChatPanel.vue";
import DerivationPanel from "./components/DerivationPanel.vue";
import PaperInsightsPanel from "./components/PaperInsightsPanel.vue";
import EnglishMiningPanel from "./components/EnglishMiningPanel.vue";
import ReaderPanel from "./components/ReaderPanel.vue";
import NotesPanel from "./components/NotesPanel.vue";
import FormulaPanel from "./components/FormulaPanel.vue";
import ReadingPanel, { type ReadingState } from "./components/ReadingPanel.vue";
import KnowledgeBase from "./components/KnowledgeBase.vue";
import { useReadingsStore } from "./stores/readings";
import Divider from "./components/Divider.vue";
import EpisodePicker from "./components/EpisodePicker.vue";
import {
  paperInsights,
  paperCard as fetchPaperCard,
  annotateText,
  closeReadText,
  importNotebookPaper,
  loadIndex,
  addCourseSupplement,
  removeCourseSupplement,
  openCourseSupplement,
  type CourseSupplement,
  type PaperNotebook,
} from "./api";
import { listPrompts } from "./api";
import { looksChinese } from "./lib/textDetect";
import type { Citation, Course, Derivation, Highlight, PaperCard, PaperSummary, FormulaExplanation, FormulaLevel, ResearchMode } from "./api";
import ModelPicker from "./components/ModelPicker.vue";
import AddCourseDialog from "./components/AddCourseDialog.vue";
import AddPaperDialog from "./components/AddPaperDialog.vue";
import AddSpecDialog from "./components/AddSpecDialog.vue";
import DiscoverView from "./components/DiscoverView.vue";
import DiaryView from "./components/DiaryView.vue";
import NewsView from "./components/NewsView.vue";
import IdeaView from "./components/IdeaView.vue";
import LibraryPanel, { type LibraryFocus } from "./components/LibraryPanel.vue";
import SpecReader from "./components/SpecReader.vue";
import ResearchAssistant from "./components/ResearchAssistant.vue";
import PaperNotebooks from "./components/PaperNotebooks.vue";
import TeamPanel from "./components/TeamPanel.vue";
import { specSectionAnchor } from "./lib/specLayout";
import SideRail from "./components/SideRail.vue";
import SettingsPanel from "./components/SettingsPanel.vue";
import { applyColorTheme, readColorTheme } from "./lib/colorTheme";
import SubtitlePanel from "./components/SubtitlePanel.vue";
import { loadTranscriptLines, type SubtitleLine } from "./api";
import {
  subtitleRowHeight,
  clampRowPx,
  rowPxAfterDrag,
  rowRatioForStorage,
  rowPxFromRatio,
} from "./lib/subtitles";
import { askPrompt } from "./lib/paperPrompts";
import { mainPaneHidden } from "./lib/mainPaneHidden";
import { DEFAULT_HIGHLIGHT_COLOR, isHighlightColor, type HighlightColor } from "./lib/highlightColors";
import { withWatchdog, READING_WATCHDOG_MS } from "./lib/watchdog";
import { loadPaperReadings, readingFor, recordReading, savePaperReadings, type PaperReadingMap } from "./lib/paperReading";
import type { Section, SectionLocation } from "./lib/segmentQuery";
import { nearestVideoLocation } from "./lib/segmentQuery";
import { resolveAsset, onAutoChapters, autoChapters, dubEpisode, listDubbed, onDubProgress, attachTextbook, type AutoChaptersEvent, type DubProgress } from "./api";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { textbookLabel, textbookList } from "./lib/textbooks";
import { useLlmConfig } from "./composables/useLlmConfig";
import { trace, reportError } from "./lib/frontendLog";
import { cssSelectionToCropRect, type Rect } from "./lib/pdfCoords";
import { cropCanvasToPng, blobToBase64 } from "./lib/cropCanvas";
import { cropVideoFrame, type CropRect } from "./lib/cropFrame";

const indexStore = useIndexStore();
const linkage = useLinkageStore();
const chat = useChatStore();
const courses = useCoursesStore();
const derivations = useDerivationsStore();
const highlights = useHighlightsStore();
const formulas = useFormulasStore();
const layout = useSplitLayout();
// Expose the shared pane-drag flag so the PDF viewer can hold its re-fit
// while a divider is dragged (one trailing re-render instead of a flash
// on every pointer move).
provide(PANE_DRAGGING_KEY, layout.paneDragging);

// Background chapter generation for courses added without chapter data; the
// backend pushes progress through the `auto-chapters` event.
const chapterJob = ref<AutoChaptersEvent | null>(null);
let stopChapterJob: (() => void) | undefined;
const chapterJobLabel = computed(() => {
  const job = chapterJob.value;
  if (!job) return "";
  if (job.state === "running") {
    return job.total ? `自动分章 ${job.done ?? 0}/${job.total}` : "自动分章…";
  }
  if (job.state === "done") return `自动分章完成（${job.chapters ?? 0} 章）`;
  return "自动分章失败";
});

// A placeholder index means the course was added without chapter data; the
// user can regenerate chapters by hand if the automatic run failed.
const canAutoChapters = computed(() => {
  const index = indexStore.index;
  return (
    !!index &&
    index.chapters.length === 1 &&
    index.chapters[0].title === "全部视频"
  );
});

async function runAutoChapters() {
  const id = courses.active?.id;
  if (!id) return;
  try {
    await autoChapters(id);
  } catch (e) {
    reportError("app", `auto chapters: ${e instanceof Error ? e.message : String(e)}`);
  }
}

async function handleAutoChapters(event: AutoChaptersEvent) {
  chapterJob.value = event;
  if (event.state === "failed") {
    reportError("app", `auto chapters failed: ${event.detail ?? ""}`);
  }
  if (event.state === "done") {
    trace(`auto chapters done: ${event.chapters ?? 0} chapters`);
    if (event.courseId === courses.active?.id) {
      await loadCourseContent();
    }
  }
  if (event.state !== "running") {
    window.setTimeout(() => {
      if (chapterJob.value === event) chapterJob.value = null;
    }, 6000);
  }
}

// The workspace wraps (top row + bottom divider + chat pane). Its height is
// fixed during a chat-pane drag, so the chat pane can grow up to nearly the
// whole workspace without the top row's shrinking re-clamping it. Width is
// observed off .panes to stay consistent with the previous behavior.
const workspaceRef = ref<HTMLElement | null>(null);
const panesRef = ref<HTMLElement | null>(null);
let resizeObserver: ResizeObserver | null = null;

// Feed the chat store the current playback position so it can attach a
// ±2-minute transcript window around the playhead to each question.
chat.setPlayback(() => ({
  episodeId: linkage.currentEpisodeId,
  currentTime: linkage.currentTime,
  pdfPage: linkage.pdfPage,
}));

const pdfSrc = ref("");
const pdfMissing = ref(false);
const textbookIndex = ref(0);
const textbookPages = new Map<string, number>();
const videoSrc = ref("");
const videoElKey = ref(0); // forces the <video> element to reload on episode change
const settingsOpen = ref(false);
const colorTheme = ref(readColorTheme());
watch(colorTheme, applyColorTheme, { immediate: true, flush: "sync" });
const courseDialogOpen = ref(false);
/**
 * The reader stays mounted when discovery or the topic library is open.
 */
const mainView = ref<"reader" | "papers" | "topics" | "research" | "diary" | "team" | "news" | "ideas">("reader");
const onPapers = computed(() => mainView.value === "papers");
const onTopics = computed(() => mainView.value === "topics");
const onResearch = computed(() => mainView.value === "research");
const onDiary = computed(() => mainView.value === "diary");
const onNews = computed(() => mainView.value === "news");
const onIdeas = computed(() => mainView.value === "ideas");
const researchRef = ref<InstanceType<typeof ResearchAssistant>>();
function openResearch(sourceIds?: string[], notebookId?: string, question?: string, mode?: ResearchMode) {
  mainView.value = "research";
  if (sourceIds) researchRef.value?.setSources(sourceIds, notebookId, question, mode);
}

// Prompt overrides from the settings panel; missing keys keep the literals.
const promptMap = ref<Record<string, string>>({});
void listPrompts()
  .then((rows) => {
    const map: Record<string, string> = {};
    for (const row of rows) map[row.key] = row.value;
    promptMap.value = map;
  })
  .catch(() => {});

function analyzePaperGroup(ids: string[], name: string, groupId?: string) {
  const question = (promptMap.value["research.compareQuestion"] || "这组论文「{name}」之间有什么关联？请比较它们的研究问题、方法、结果和局限，指出可以直接比较的证据、继承关系与分歧。").replace("{name}", name);
  // 分组 id 就是专题 id：关联分析的记忆与笔记落在同一专题作用域。
  openResearch(ids, groupId, question, "compare");
}
function deepReadActivePaper() {
  const id = courses.active?.id;
  if (!id) return;
  openResearch(
    [id],
    undefined,
    promptMap.value["research.deepReadQuestion"] ||
      "请深读这篇论文：重建研究问题与约束、承重设计、关键公式与数字例子、证据边界和局限。",
    "closeReading",
  );
}
/** Which catalogue the 探索 page opens on; each library column sends the user to its own one. */
const discoverSource = ref<"arxiv" | "bilibili">("arxiv");
const selectedNotebookId = ref("");
const discoverNotebookId = ref("");
const notebookUpdate = ref<PaperNotebook>();
const importingNotebooks = ref<string[]>([]);
const notebookImportErrors = ref<Record<string, string>>({});
const notebookJobs = new Map<string, Set<string>>();

function discoverForNotebook(id: string) {
  openPapers("arxiv");
  discoverNotebookId.value = id;
}

function closeDiscovery() {
  if (discoverNotebookId.value) mainView.value = "topics";
  else closePapers();
  discoverNotebookId.value = "";
}

function openResearchTopic(_notebookId: string) {
  mainView.value = "topics";
}

// 多智能体协同研读：从专题详情页发起，独立于研究助手的对话流。
const teamNotebook = ref<{ id: string; title: string; sourceIds: string[]; question?: string } | null>(null);
const onTeam = computed(() => mainView.value === "team");
const teamPaperTitles = computed<Record<string, string>>(() => {
  const map: Record<string, string> = {};
  for (const course of courses.courses) map[course.id] = course.title;
  return map;
});
function openTeamRun(notebookId: string, sourceIds: string[], question?: string) {
  const notebook = courses.paperGroups.find(group => group.id === notebookId);
  teamNotebook.value = {
    id: notebookId,
    title: notebook?.name ?? notebookId,
    sourceIds,
    question,
  };
  mainView.value = "team";
}

/** NotebookLM tab in the topic library: jump straight into the research assistant bound to that notebook. */
function openNotebookLmNotebook(id: string, title: string) {
  mainView.value = "research";
  void researchRef.value?.openNotebookLmNotebook(id, title);
}

function onNotebookQueued(notebook: PaperNotebook, paperIds: string[]) {
  selectedNotebookId.value = notebook.id;
  notebookUpdate.value = notebook;
  discoverNotebookId.value = "";
  mainView.value = "topics";
  void runNotebookImports(notebook.id, paperIds);
}

async function runNotebookImports(id: string, paperIds: string[]) {
  const existing = notebookJobs.get(id);
  if (existing) {
    for (const paperId of paperIds) existing.add(paperId);
    return;
  }
  const pending = new Set(paperIds);
  notebookJobs.set(id, pending);
  importingNotebooks.value = [...importingNotebooks.value, id];
  notebookImportErrors.value[id] = "";
  try {
    for (const arxivId of pending) {
      try {
        const notebook = await importNotebookPaper(id, arxivId);
        notebookUpdate.value = notebook;
        await courses.load();
      } catch (cause) {
        notebookImportErrors.value[id] = String(cause);
      }
    }
  } finally {
    notebookJobs.delete(id);
    importingNotebooks.value = importingNotebooks.value.filter(item => item !== id);
  }
}

function openPapers(source: "arxiv" | "bilibili" = "arxiv") {
  discoverNotebookId.value = "";
  discoverSource.value = source;
  mainView.value = "papers";
  chatFullscreen.value = false;
}
function closePapers() {
  mainView.value = "reader";
}
/** A paper imported on the papers page becomes the active course; show it in the reader. */
async function onPaperImported(course: Course) {
  if (!await onCourseAdded(course)) return;
  if (course.kind === "spec") {
    libraryFocus.value = "spec";
    libraryOpen.value = true;
  }
  closePapers();
}

/** 资讯页导入论文成功：加入库并回到阅读器。 */
async function onNewsImported(course: Course) {
  if (!await onCourseAdded(course)) return;
  mainView.value = "reader";
}

// Remember the open library column and the last document read in each category.
const LIBRARY_KEY = "matrixstudy.library.open";
const LIBRARY_FOCUS_KEY = "matrixstudy.library.focus";
const libraryOpen = ref(localStorage.getItem(LIBRARY_KEY) !== "0");
const libraryFocus = ref<LibraryFocus>(
  localStorage.getItem(LIBRARY_FOCUS_KEY) === "paper" || localStorage.getItem(LIBRARY_FOCUS_KEY) === "spec"
    ? (localStorage.getItem(LIBRARY_FOCUS_KEY) as "paper" | "spec")
    : "course",
);
watch(libraryOpen, (open) => localStorage.setItem(LIBRARY_KEY, open ? "1" : "0"));
watch(libraryFocus, (focus) => localStorage.setItem(LIBRARY_FOCUS_KEY, focus));
function courseCategory(course: Course): LibraryFocus {
  return course.kind === "paper" || course.kind === "spec" ? course.kind : "course";
}

const lastRead: Partial<Record<LibraryFocus, string>> = {};
const emptyLibrary = ref<LibraryFocus>();
const emptyLibraryText: Record<LibraryFocus, string> = {
  spec: "还没有协议，点「📑 添加协议」从 3GPP 下载。",
  course: "还没有课程，可从左侧添加课程。",
  paper: "还没有论文，可从左侧探索 arXiv 并导入。",
};
watch(() => courses.active, (course) => {
  if (course) lastRead[courseCategory(course)] = course.id;
}, { immediate: true });

let libraryRequest = 0;
let readerSwitch = Promise.resolve();
function toggleLibrary(focus: LibraryFocus) {
  const active = courses.active;
  const alreadyOnCategory = active && courseCategory(active) === focus && !emptyLibrary.value;
  if (mainView.value === "reader" && libraryOpen.value && libraryFocus.value === focus && alreadyOnCategory) {
    libraryOpen.value = false;
    return;
  }
  closePapers();
  libraryFocus.value = focus;
  libraryOpen.value = true;
  const request = ++libraryRequest;
  readerSwitch = readerSwitch.then(async () => {
    if (request !== libraryRequest || mainView.value !== "reader") return;
    const matching = courses.courses.filter(course => courseCategory(course) === focus);
    const next = matching.find(course => course.id === courses.activeCourseId)
      ?? matching.find(course => course.id === lastRead[focus])
      ?? (focus === "course" ? matching[0] : matching[matching.length - 1]);
    emptyLibrary.value = next ? undefined : focus;
    if (!next || next.id === courses.activeCourseId) return;
    try {
      await courses.switchTo(next.id);
      await onCourseSwitched();
    } catch (cause) {
      loadError.value = String(cause);
    }
  });
}

/** Three dialogs, one per kind of material, so each shows only its own form. */
const paperDialogOpen = ref(false);
const specDialogOpen = ref(false);

function openCourseDialog(kind: "course" | "paper") {
  if (kind === "paper") paperDialogOpen.value = true;
  else courseDialogOpen.value = true;
}

// ---- subtitles ----------------------------------------------------------
// The teacher's accent is hard to follow, so the transcript can be shown over
// the video, synced to the playhead. Preference survives restarts.
const SUBTITLE_PREF_KEY = "matrixstudy.subtitles";
const subtitlesOn = ref(
  typeof localStorage !== "undefined" && localStorage.getItem(SUBTITLE_PREF_KEY) === "1",
);
const subtitleLines = ref<SubtitleLine[]>([]);
const videoStageRef = ref<HTMLElement | null>(null);
const videoAspect = ref(16 / 9);
const subtitleRowPx = ref(0);
let stageObserver: ResizeObserver | null = null;

/** Size the subtitle row: a user-dragged ratio wins; otherwise it adapts to
 *  the real video area (letterbox space, or a ~3-line slice when the picture
 *  is height-bound). */
function refreshSubtitleRow() {
  const stage = videoStageRef.value;
  if (!stage || !subtitlesOn.value || !subtitleLines.value.length) {
    subtitleRowPx.value = 0;
    return;
  }
  const h = stage.clientHeight;
  const overridden = subtitleRowRatio.value != null
    ? rowPxFromRatio(subtitleRowRatio.value, h)
    : null;
  subtitleRowPx.value =
    overridden ??
    subtitleRowHeight(stage.clientWidth, h, videoAspect.value);
}

// When an explicit height is set it must also pin max-height: the panel's
// CSS `max-height: 45%` backstop (for auto mode) would otherwise silently cap
// a user-dragged row below the height the state thinks it has.
const subtitleRowStyle = computed(() =>
  subtitleRowPx.value > 0
    ? { height: `${subtitleRowPx.value}px`, maxHeight: `${subtitleRowPx.value}px` }
    : {},
);

// ---- subtitle row resize (drag the handle between video and panel) --------
// A user-dragged size is stored as a stage-height ratio (scales with window
// resizes) and overrides the adaptive default until double-click reset.

const SUBTITLE_ROW_RATIO_KEY = "matrixstudy.subtitleRowRatio";
const subtitleRowRatio = ref<number | null>(
  typeof localStorage !== "undefined"
    ? Number(localStorage.getItem(SUBTITLE_ROW_RATIO_KEY)) || null
    : null,
);
let subtitleDrag: { startY: number; startPx: number } | null = null;

function persistSubtitleRatio() {
  try {
    if (subtitleRowRatio.value == null) localStorage.removeItem(SUBTITLE_ROW_RATIO_KEY);
    else localStorage.setItem(SUBTITLE_ROW_RATIO_KEY, String(subtitleRowRatio.value));
  } catch {
    // storage may be unavailable; the drag still works for this session
  }
}

function startSubtitleResize(e: PointerEvent) {
  const stage = videoStageRef.value;
  if (!stage) return;
  subtitleDrag = { startY: e.clientY, startPx: subtitleRowPx.value || 96 };
  (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  e.preventDefault();
}

function moveSubtitleResize(e: PointerEvent) {
  const drag = subtitleDrag;
  const stage = videoStageRef.value;
  if (!drag || !stage) return;
  const px = rowPxAfterDrag(drag.startPx, drag.startY, e.clientY, stage.clientHeight);
  subtitleRowRatio.value = rowRatioForStorage(px, stage.clientHeight);
  subtitleRowPx.value = px;
}

function endSubtitleResize() {
  if (!subtitleDrag) return;
  subtitleDrag = null;
  persistSubtitleRatio();
}

function resetSubtitleRow() {
  subtitleRowRatio.value = null;
  persistSubtitleRatio();
  refreshSubtitleRow();
}

function resizeSubtitleWithKey(e: KeyboardEvent) {
  const stage = videoStageRef.value;
  if (!stage || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
  e.preventDefault();
  const base = subtitleRowPx.value || 96;
  const px = clampRowPx(base + (e.key === "ArrowUp" ? 16 : -16), stage.clientHeight);
  subtitleRowRatio.value = rowRatioForStorage(px, stage.clientHeight);
  subtitleRowPx.value = px;
  persistSubtitleRatio();
}

function toggleSubtitles() {
  subtitlesOn.value = !subtitlesOn.value;
  try {
    localStorage.setItem(SUBTITLE_PREF_KEY, subtitlesOn.value ? "1" : "0");
  } catch {
    // storage may be unavailable; the toggle still works for this session
  }
}

const loadError = ref("");
const startupError = ref("");

// Capture any uncaught error that prevents the first paint from rendering.
// The ResizeObserver loop warning fires on startup in many apps and is
// never actionable, so ignore it to avoid hijacking the banner.
function isBenignNoise(msg: string): boolean {
  return msg.includes("ResizeObserver loop completed with undelivered notifications");
}
if (typeof window !== "undefined") {
  window.addEventListener("error", (e) => {
    const msg = e.message ?? String(e.error ?? "unknown");
    if (isBenignNoise(msg)) return;
    startupError.value = startupError.value || `error: ${msg}`;
  });
  window.addEventListener("unhandledrejection", (e) => {
    const r = e.reason;
    const msg = r instanceof Error ? r.message : String(r);
    if (isBenignNoise(msg)) return;
    startupError.value = startupError.value || `promise: ${msg}`;
  });
}

// PDF box-select: when on, the PDF pane renders a draggable selection
// overlay; the captured rectangle is converted to PNG and attached to the
// chat pending images queue.
const selectionMode = ref(false);
const noteCapture = ref(false);
const textbookNotes = ref<InstanceType<typeof TextbookNotes> | null>(null);
const pdfViewerRef = ref<InstanceType<typeof PdfViewer> | null>(null);
/** How the PDF is sized in its column: fill the width, or shrink a whole page into view. */
const PDF_FIT_KEY = "matrixstudy.pdf.fit";
const pdfFit = ref<"width" | "page">((localStorage.getItem(PDF_FIT_KEY) as "width" | "page" | null) ?? "width");
watch(pdfFit, (mode) => localStorage.setItem(PDF_FIT_KEY, mode));
const cropError = ref("");

async function onPdfSelect(rect: Rect) {
  trace(`onPdfSelect rect=${JSON.stringify(rect)}`);
  const viewer = pdfViewerRef.value;
  trace(`onPdfSelect viewer=${viewer ? "ok" : "null"}`);
  const canvas = viewer?.getCanvas() ?? null;
  trace(`onPdfSelect canvas=${canvas ? `${canvas.width}x${canvas.height}` : "null"}`);
  if (!canvas) {
    cropError.value = "PDF 未就绪,无法截图";
    return;
  }
  const dpr = window.devicePixelRatio || 1;
  const crop = cssSelectionToCropRect(
    rect,
    {
      cssWidth: canvas.clientWidth || canvas.width / dpr,
      cssHeight: canvas.clientHeight || canvas.height / dpr,
      dpr,
    },
  );
  trace(`onPdfSelect crop=${JSON.stringify(crop)} dpr=${dpr}`);
  const noteTarget = noteCapture.value ? textbookNotes.value : null;
  const page = Math.max(1, linkage.pdfPage);
  const reference = noteTarget ? textbookReference(page) : "";
  try {
    const blob = await cropCanvasToPng(canvas, crop);
    const dataBase64 = await blobToBase64(blob);
    if (noteTarget) {
      if (textbookNotes.value !== noteTarget || !noteCapture.value) return;
      noteTarget.appendScreenshot(dataBase64, page, reference);
      if (textbookNotes.value === noteTarget && noteCapture.value) {
        exitCropModes();
        centerTab.value = "textbook-notes";
      }
      return;
    }
    if (formulaMode.value) {
      trace(`box-select captured ${crop.sw}x${crop.sh}px, explaining formula`);
      selectionMode.value = false;
      formulaMode.value = false;
      lastFormulaCrop = {
        imageBase64: dataBase64,
        pdfPage: Math.max(1, linkage.pdfPage),
        context: await formulaContext(rect),
      };
      await explainPdfFormula(dataBase64);
      return;
    }
    if (figureMode.value) {
      trace(`box-select captured ${crop.sw}x${crop.sh}px, analysing figure`);
      selectionMode.value = false;
      figureMode.value = false;
      await analyzePdfFigure(dataBase64);
      return;
    }
    chat.addPendingImage({ mediaType: "image/png", dataBase64 });
    trace(`box-select captured ${crop.sw}x${crop.sh}px, queued for chat`);
    selectionMode.value = false;
  } catch (e) {
    cropError.value = `截图失败: ${e instanceof Error ? e.message : String(e)}`;
    reportError("pdf", cropError.value);
  }
}

function onPdfSelectCancel() {
  trace("box-select cancelled by user");
  // "取消" on the confirm bar ends the whole crop mode, not just this drag.
  exitCropModes();
}

// Video pane: capture the current video frame as a PNG and queue it for the
// next chat question (same pending-image queue as PDF box-select).
const videoPlayerRef = ref<InstanceType<typeof VideoPlayer> | null>(null);
// 切到专题/研究/日记时主区只是 v-show 隐藏，video 元素还挂着会继续出声；显式暂停。
// 不自动续播，回来由用户自己点播放。
watch(mainView, (view, prev) => {
  if (mainPaneHidden(view)) {
    videoPlayerRef.value?.getVideo()?.pause();
  } else if (prev && mainPaneHidden(prev)) {
    // WKWebView 的 <video> 在 v-show 隐藏 → 恢复后渲染层黑屏（声音正常）。
    // 暂停态下 currentTime 微移不会送新帧，必须 play/pause 抖动一次强制解码器送帧。
    requestAnimationFrame(() => videoPlayerRef.value?.repaint());
  }
});
async function captureVideoFrame() {
  cropError.value = "";
  try {
    const player = videoPlayerRef.value;
    if (!player) throw new Error("视频未就绪");
    const blob = await player.captureFrame();
    const dataBase64 = await blobToBase64(blob);
    chat.addPendingImage({ mediaType: "image/png", dataBase64 });
    trace("video frame captured and queued for chat");
    const episodeId = linkage.currentEpisodeId;
    if (episodeId) {
      void analyzeCapturedFrame(episodeId, linkage.currentTime, dataBase64);
    }
  } catch (e) {
    cropError.value = `视频截图失败: ${e instanceof Error ? e.message : String(e)}`;
    reportError("video", cropError.value);
  }
}

// Middle-pane tabs: the textbook and the derivations read from captured
// frames. Both stay mounted (v-show) so switching back does not reload the
// PDF or lose scroll state.
const centerTab = ref<"pdf" | "derivations" | "reading" | "knowledge" | "insights" | "formulas" | "notes" | "textbook-notes" | "reader" | "english">("pdf");

/// Papers have no video pane: the center column takes the whole width.
const isPaper = computed(() => (courses.active?.kind ?? "") === "paper");
const paperSection = ref<Section | null>(null);
let paperSectionPage = 0;
/** A 3GPP spec course: read as HTML, no PDF, no video. */
const isSpec = computed(() => (courses.active?.kind ?? "") === "spec");
/** Whether the center pane shows a document reader (PDF or spec HTML). */
const isDocument = computed(() => isPaper.value || isSpec.value);
/** Textbook-only courses have no episodes: read the PDF full width too. */
const hasEpisodes = computed(() => (indexStore.index?.episodes.length ?? 0) > 0);
const docMode = computed(
  () => isDocument.value || (indexStore.loaded && !hasEpisodes.value),
);
/** Clause the spec reader should scroll to; set from the tree. */
const specAnchor = ref<string | null>(null);
const specReaderRef = ref<InstanceType<typeof SpecReader> | null>(null);
/** History of clauses visited in the spec, so 上一处 can step back. */
const specHistory = ref<string[]>([]);
const specAnchorPage = computed(() => {
  const anchor = specAnchor.value;
  const section = anchor ? indexStore.sectionsFlat.find((row) => specSectionAnchor(row) === anchor)
    ?? indexStore.sectionByNumber(anchor) : undefined;
  return section && section.pdfPage > 0 ? section.pdfPage : null;
});
const specCanGoBack = computed(() => specHistory.value.length > 1);
/** Jumps the spec to a clause (by number or title) and remembers where we came from. */
function goSpecClause(anchor: string) {
  const wanted = anchor.trim();
  if (!wanted) return;
  centerTab.value = "pdf";
  if (specHistory.value[specHistory.value.length - 1] !== wanted) specHistory.value.push(wanted);
  if (specAnchor.value === wanted) void specReaderRef.value?.scrollTo(wanted);
  else specAnchor.value = wanted;
}
function specGoBack() {
  if (specHistory.value.length <= 1) return;
  specHistory.value.pop();
  specAnchor.value = specHistory.value[specHistory.value.length - 1] ?? null;
}
function specGoTop() {
  specHistory.value = [];
  goSpecClause("1");
}

// ── Paper overview tab ────────────────────────────────────────────────────
const paperSummary = ref<PaperSummary | null>(null);
const paperSummaryLoading = ref(false);
const paperSummaryError = ref("");
const paperCard = ref<PaperCard | null>(null);
const paperCardLoading = ref(false);
const paperCardError = ref("");

async function loadPaperCard(force = false) {
  const courseId = courses.active?.id;
  if (!courseId || paperCardLoading.value) return;
  paperCardLoading.value = true;
  paperCardError.value = "";
  try {
    paperCard.value = await fetchPaperCard(courseId, force);
  } catch (e) {
    paperCardError.value = e instanceof Error ? e.message : String(e);
  } finally {
    paperCardLoading.value = false;
  }
}

async function loadPaperSummary(force = false) {
  const courseId = courses.active?.id;
  if (!courseId || paperSummaryLoading.value) return;
  paperSummaryLoading.value = true;
  paperSummaryError.value = "";
  try {
    paperSummary.value = await paperInsights(courseId, force);
  } catch (e) {
    paperSummaryError.value = e instanceof Error ? e.message : String(e);
  } finally {
    paperSummaryLoading.value = false;
  }
}

// ── Auto-translate the selected passage ───────────────────────────────────
type AnnotationState = {
  status: "idle" | "loading" | "ready" | "error";
  translation: string;
  explanation: string;
};
const selectionAnnotation = ref<AnnotationState>({ status: "idle", translation: "", explanation: "" });
let translationSeq = 0;

// ── 精读 (close reading) of the selected paper sentence ───────────────────
const IDLE_READING: ReadingState = { status: "idle", reading: null, error: "" };
const selectionReading = ref<ReadingState>({ ...IDLE_READING });
let readingSeq = 0;

/** The sentence the 精读 tab is about, with the page it sits on. */
const readingPassage = ref<{ sentence: string; context: string; page: number } | null>(null);

/** The passage the reading belongs to, so a stale answer is never shown. */
let readingText = "";

/** Every reading that comes back is filed in the knowledge base on its own. */
const readings = useReadingsStore();

/**
 * 精读 belongs to the paper it was asked about: one reading per paper, kept
 * across tab changes, highlight filing, paper switches and restarts.
 */
const paperReadings = ref<PaperReadingMap>(loadPaperReadings());
/** The paper `readingPassage` currently belongs to. */
const readingCourseId = ref("");

async function closeReadSelection(text: string) {
  const sentence = text.trim();
  if (sentence.length < 2 || looksChinese(sentence)) return;
  const seq = ++readingSeq;
  const courseId = courses.active?.id ?? "";
  readingText = sentence;
  readingCourseId.value = courseId;
  // One sentence either side, so the model can tell what the sentence is doing.
  const context = pdfViewerRef.value?.contextAround(sentence) || "";
  const passage = { sentence, context, page: Math.max(1, linkage.pdfPage) };
  readingPassage.value = passage;
  selectionReading.value = { status: "loading", reading: null, error: "" };
  // The reading is studied in its own tab, not in the margin card.
  centerTab.value = "reading";
  try {
    // A reply that never comes must not leave the tab spinning: give up after
    // the watchdog and fall through to the retry button.
    const reading = await withWatchdog(
      closeReadText(
      sentence,
      context || undefined,
      {
        courseId,
        pdfPage: passage.page,
        section: pdfViewerRef.value?.sectionOf(sentence) || undefined,
        context: context || undefined,
      },
      ),
      READING_WATCHDOG_MS,
      "精读超时（150 秒无响应）：模型没有回话，请点「重试」或换一个模型",
    );
    if (seq !== readingSeq || readingText !== sentence) return;
    selectionReading.value = { status: "ready", reading, error: "" };
    paperReadings.value = recordReading(paperReadings.value, courseId, passage, reading);
    savePaperReadings(paperReadings.value);
    // Filed: the knowledge base lists it from now on.
    if (readings.loaded) void readings.load();
    // Already a highlight for this passage? Keep the reading with it.
    const existing = activeHighlightId.value
      ? highlights.forPage(passage.page).find((h) => h.id === activeHighlightId.value)
      : undefined;
    if (existing && existing.text.trim() === sentence && !existing.closeReading) {
      void highlights.attachReading(existing.id, reading);
    }
  } catch (err) {
    if (seq !== readingSeq || readingText !== sentence) return;
    const message = err instanceof Error ? err.message : String(err);
    selectionReading.value = { status: "error", reading: null, error: message };
  }
}

/** Shows the reading kept for the paper (or the empty state). */
function showPaperReading(courseId: string) {
  const kept = readingFor(paperReadings.value, courseId);
  if (kept) {
    readingPassage.value = { ...kept.passage };
    readingText = kept.passage.sentence;
    selectionReading.value = { status: "ready", reading: kept.reading, error: "" };
  } else {
    readingPassage.value = null;
    selectionReading.value = { ...IDLE_READING };
  }
}

/** Cannot clear a reading: cancelling a pending request keeps the paper's last one. */
function closeSelectionReading() {
  readingSeq += 1;
  readingText = "";
  showPaperReading(readingCourseId.value);
}

/** Shows the reading kept for the paper that is open now (or none). */
function restorePaperReading(courseId: string) {
  readingSeq += 1;
  readingCourseId.value = courseId;
  showPaperReading(courseId);
}

// Switching papers keeps each paper's reading; coming back shows it again.
watch(() => courses.active?.id ?? "", (id) => restorePaperReading(id), { immediate: true });

/** Passage currently picked in the PDF, reused when saving a personal note. */
const activeSelection = ref<{ text: string; rect: { x: number; y: number; width: number; height: number } } | null>(null);
const activeHighlightId = ref<string | null>(null);
const selectionNote = computed(
  () => highlights.items.find((h) => h.id === activeHighlightId.value)?.note ?? "",
);

/** The filed highlight the open card belongs to (the reader clicked its passage). */
const activeHighlight = computed(
  () => highlights.items.find((h) => h.id === activeHighlightId.value) ?? null,
);
const selectionQuestion = computed(() => activeHighlight.value?.question ?? "");
const selectionColor = computed<HighlightColor | null>(() => {
  const color = activeHighlight.value?.color;
  return isHighlightColor(color) ? color : null;
});

/** The highlight whose question the chat is answering right now. */
const pendingAnswerHighlight = ref<string | null>(null);
const selectionAnswering = computed(
  () => chat.streaming && !!pendingAnswerHighlight.value && pendingAnswerHighlight.value === activeHighlightId.value,
);
/** While the answer streams the card shows it live; afterwards the filed answer. */
const selectionAnswer = computed(() => {
  if (selectionAnswering.value) {
    const last = chat.messages[chat.messages.length - 1];
    if (last?.role === "assistant" && last.text.trim()) return last.text;
  }
  return activeHighlight.value?.answer ?? "";
});

function onHighlightColor(color: HighlightColor) {
  const id = activeHighlightId.value;
  if (id) void highlights.setColor(id, color);
}

/**
 * A click on a filed highlight: the card shows its question, answer, note and
 * colour. A highlight filed before it was translated gets its translation now.
 */
async function onHighlightOpen(highlight: Highlight) {
  activeHighlightId.value = highlight.id;
  activeSelection.value = { text: highlight.text, rect: highlight.rect };
  if (highlight.translation || highlight.explanation) {
    selectionAnnotation.value = {
      status: "ready",
      translation: highlight.translation ?? "",
      explanation: highlight.explanation ?? "",
    };
    return;
  }
  const seq = ++translationSeq;
  selectionAnnotation.value = { status: "loading", translation: "", explanation: "" };
  try {
    const annotation = await annotateText(highlight.text);
    if (seq !== translationSeq || activeHighlightId.value !== highlight.id) return;
    selectionAnnotation.value = { status: "ready", ...annotation };
    void highlights.attachAnnotation(
      highlight.id,
      annotation.translation,
      annotation.explanation,
      highlight.question ?? "",
    );
  } catch (err) {
    if (seq !== translationSeq) return;
    const message = err instanceof Error ? err.message : String(err);
    selectionAnnotation.value = { status: "error", translation: message, explanation: "" };
  }
}

/** Fires on every pdf.js text selection; shows the translation beside it. */
async function onPdfTextSelect(payload: {
  text: string;
  rect?: { x: number; y: number; width: number; height: number };
}) {
  const text = payload.text.trim();
  activeSelection.value = payload.rect ? { text, rect: payload.rect } : null;
  // Reuse the highlight already saved for this exact passage so the note field
  // edits the existing entry instead of creating duplicates.
  const page = Math.max(1, linkage.pdfPage);
  activeHighlightId.value =
    highlights.forPage(page).find((h) => h.text.trim() === text)?.id ?? null;
  const seq = ++translationSeq;
  if (text.length < 2 || looksChinese(text)) {
    selectionAnnotation.value = { status: "idle", translation: "", explanation: "" };
    return;
  }
  selectionAnnotation.value = { status: "loading", translation: "", explanation: "" };
  try {
    const annotation = await annotateText(text);
    if (seq !== translationSeq) return; // a newer selection won the race
    selectionAnnotation.value = { status: "ready", ...annotation };
  } catch (err) {
    if (seq !== translationSeq) return;
    const message = err instanceof Error ? err.message : String(err);
    selectionAnnotation.value = { status: "error", translation: message, explanation: "" };
  }
}

// ── Highlights & notes ────────────────────────────────────────────────────
const pageHighlights = computed(() => highlights.forPage(Math.max(1, linkage.pdfPage)));

/** Section number covering the page on screen, for highlight metadata. */
function sectionForPage(page: number): string | null {
  const index = indexStore.index;
  if (!index) return null;
  let found: string | null = null;
  for (const chapter of index.chapters ?? []) {
    for (const section of chapter.sections ?? []) {
      if (section.pdfPage && section.pdfPage <= page) found = section.number;
    }
  }
  return found;
}

/** The generated annotation currently on screen, if it is ready. */
function currentAnnotation() {
  const state = selectionAnnotation.value;
  return state.status === "ready"
    ? { translation: state.translation, explanation: state.explanation }
    : { translation: "", explanation: "" };
}

async function saveSelectionHighlight(
  payload: { text: string; rect: { x: number; y: number; width: number; height: number } },
  note = "",
  question = "",
  color: HighlightColor = DEFAULT_HIGHLIGHT_COLOR,
) {
  const courseId = courses.active?.id;
  if (!courseId) return null;
  const page = Math.max(1, linkage.pdfPage);
  const ownReading =
    selectionReading.value.status === "ready" &&
    selectionReading.value.reading &&
    readingCourseId.value === courseId &&
    readingPassage.value?.sentence.trim() === payload.text.trim()
      ? { closeReading: selectionReading.value.reading }
      : {};
  const record = await highlights.add({
    courseId,
    pdfPage: page,
    text: payload.text,
    rect: payload.rect,
    section: sectionForPage(page),
    color,
    note,
    question,
    ...currentAnnotation(),
    ...ownReading,
  });
  if (record) {
    activeHighlightId.value = record.id;
    activeSelection.value = { text: payload.text, rect: payload.rect };
  }
  return record;
}

type PickedPassage = { text: string; rect: { x: number; y: number; width: number; height: number } };

/** Personal note typed into the margin card: create the highlight if needed. */
async function onPdfNote(payload: PickedPassage & { note: string; color?: HighlightColor }) {
  if (activeHighlightId.value) {
    // Submit the note together with the annotation shown above the input box.
    await highlights.setNote(activeHighlightId.value, payload.note);
    const annotation = currentAnnotation();
    await highlights.attachAnnotation(
      activeHighlightId.value,
      annotation.translation,
      annotation.explanation,
      activeHighlight.value?.question ?? "",
    );
    return;
  }
  const selection = activeSelection.value ?? { text: payload.text, rect: payload.rect };
  await saveSelectionHighlight(selection, payload.note, "", payload.color);
}

function onHighlightJump(page: number, section?: string) {
  if (isSpec.value) {
    centerTab.value = "pdf";
    if (section) goSpecClause(section);
    return;
  }
  linkage.setPdfPage(page);
  centerTab.value = "pdf";
}

async function openInsightsTab() {
  centerTab.value = "insights";
  if (!paperSummary.value && !paperSummaryError.value) await loadPaperSummary(false);
}

// ── Figure interpretation (crop a figure out of the paper) ────────────────
const figureMode = ref(false);

/** Print the Chinese translation under each PDF paragraph (the page is re-laid out). */
const pdfTranslated = ref(localStorage.getItem("matrixstudy.pdf.translate") === "1");
watch(pdfTranslated, (next) => localStorage.setItem("matrixstudy.pdf.translate", next ? "1" : "0"));

function toggleFigureMode() {
  if (figureMode.value) {
    exitCropModes();
    return;
  }
  figureMode.value = true;
  formulaMode.value = false;
  selectionMode.value = true;
  cropError.value = "";
}

async function analyzePdfFigure(dataBase64: string) {
  const courseId = courses.active?.id ?? "";
  if (!courseId) return;
  const record = await derivations.analyzeFigure(
    courseId,
    Math.max(1, linkage.pdfPage),
    dataBase64,
  );
  if (record) centerTab.value = "derivations";
}
// ── Formula explainer (crop a formula, get a teachable explanation) ───────
const formulaMode = ref(false);
let lastFormulaCrop: { imageBase64: string; pdfPage: number; context: string } | null = null;

function toggleFormulaMode() {
  if (formulaMode.value) {
    exitCropModes();
    return;
  }
  formulaMode.value = true;
  figureMode.value = false;
  selectionMode.value = true;
  cropError.value = "";
}

/** Sentence(s) around the crop: the page text closest to the selected box. */
async function formulaContext(rect: Rect): Promise<string> {
  const viewer = pdfViewerRef.value;
  if (!viewer) return "";
  try {
    return await viewer.textNear?.({ x: rect.left, y: rect.top, width: rect.width, height: rect.height }) ?? "";
  } catch {
    return "";
  }
}

async function explainPdfFormula(dataBase64: string, level: FormulaLevel = "intuition", force = false) {
  const courseId = courses.active?.id ?? "";
  if (!courseId || !lastFormulaCrop) return;
  centerTab.value = "formulas";
  const record = await formulas.explain(
    courseId,
    lastFormulaCrop.pdfPage,
    dataBase64,
    lastFormulaCrop.context,
    level,
    force,
  );
  if (record) cropError.value = "";
}

function onFormulaLevel(level: FormulaLevel) {
  if (!lastFormulaCrop) return;
  void explainPdfFormula(lastFormulaCrop.imageBase64, level);
}

function onFormulaAsk(payload: { latex: string; why: string; title: string }) {
  const f = formulas.current;
  const lines = [
    `关于公式「${f?.title ?? ""}」（第 ${f?.pdfPage ?? "?"} 页）的这一步推导：`,
    "",
    `$$${payload.latex}$$`,
    "",
    `这一步的说明是：${payload.why || "（模型没有给出理由）"}`,
    "",
    "请把这一步为什么成立讲清楚：用到了哪个定义或定理？能不能用一个具体例子说明？",
  ];
  chat.setDraft(lines.join("\n"));
}

async function onFormulaSaveNote(f: FormulaExplanation) {
  const courseId = courses.active?.id ?? "";
  if (!courseId) return;
  await highlights.add({
    courseId,
    pdfPage: f.pdfPage,
    text: f.latex,
    rect: { x: 0.05, y: 0.05, width: 0.9, height: 0.04 },
    section: sectionForPage(f.pdfPage),
    color: "blue",
    note: `公式：${f.title}\n${f.intuition}`,
    translation: f.latex,
    explanation: f.steps.map((s) => `${s.title}：${s.why}`).join("\n"),
  });
}

async function loadFormulas() {
  const courseId = courses.active?.id ?? "";
  if (!courseId) return;
  await formulas.load(courseId);
}

watch(() => isSpec.value ? courses.active?.id : null, (specId) => {
  if (specId) {
    centerTab.value = "pdf";
    specHistory.value = ["1"];
    specAnchor.value = "1";
  } else {
    specAnchor.value = null;
    specHistory.value = [];
  }
});
watch(isPaper, (paper) => {
  if (paper) centerTab.value = "pdf";
  paperSummary.value = null;
  paperSummaryError.value = "";
  paperCard.value = null;
  paperCardError.value = "";
  figureMode.value = false;
  formulaMode.value = false;
  lastFormulaCrop = null;
  formulas.clear();
  if (paper) void loadFormulas();
});
watch(() => courses.active?.id, () => {
  paperSummary.value = null;
  paperSummaryError.value = "";
  paperCard.value = null;
  paperCardError.value = "";
});
// Fullscreen chat hides the three panes and lets the Q&A area take the window.
const chatFullscreen = ref(false);
const CHAT_POSITION_KEY = "matrixstudy.course-chat.position";
const savedChatPosition = localStorage.getItem(CHAT_POSITION_KEY);
const chatPosition = ref(savedChatPosition === "left" || savedChatPosition === "right" ? savedChatPosition : "bottom");
watch(chatPosition, (position) => localStorage.setItem(CHAT_POSITION_KEY, position));
const CHAT_WIDTH_KEY = "matrixstudy.course-chat.width";
const chatWidth = ref(Number(localStorage.getItem(CHAT_WIDTH_KEY)) || 380);
watch(chatWidth, (width) => localStorage.setItem(CHAT_WIDTH_KEY, String(width)));
let chatResize: { pointer: number; x: number; width: number } | undefined;

function startChatResize(event: PointerEvent) {
  if (event.button !== 0) return;
  const handle = event.currentTarget as HTMLElement;
  chatResize = { pointer: event.pointerId, x: event.clientX, width: handle.parentElement!.offsetWidth };
  handle.setPointerCapture(event.pointerId);
  event.preventDefault();
}

function setChatWidth(width: number) {
  const workspaceWidth = workspaceRef.value?.clientWidth ?? window.innerWidth;
  chatWidth.value = Math.round(Math.min(Math.max(280, workspaceWidth * 0.55), Math.max(280, width)));
}

function moveChatResize(event: PointerEvent) {
  if (!chatResize || event.pointerId !== chatResize.pointer) return;
  const direction = chatPosition.value === "left" ? 1 : -1;
  setChatWidth(chatResize.width + direction * (event.clientX - chatResize.x));
}

function resizeChatWithKey(event: KeyboardEvent) {
  if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
  const handle = event.currentTarget as HTMLElement;
  const direction = chatPosition.value === "left" ? 1 : -1;
  setChatWidth(handle.parentElement!.offsetWidth + direction * (event.key === "ArrowRight" ? 24 : -24));
  event.preventDefault();
}


function toggleChatFullscreen() {
  chatFullscreen.value = !chatFullscreen.value;
}
const lastCapture = ref<{
  episodeId: string;
  videoTime: number;
  imageBase64: string;
} | null>(null);

async function analyzeCapturedFrame(
  episodeId: string,
  videoTime: number,
  imageBase64: string,
  options: { previousImageBase64?: string; cropped?: boolean } = {},
) {
  if (!episodeId) {
    centerTab.value = "derivations";
    derivations.setError("先播放一节再截帧，截图才对应得上讲义。");
    return;
  }
  lastCapture.value = { episodeId, videoTime, imageBase64 };
  centerTab.value = "derivations";
  const mode = [
    options.cropped ? "cropped" : "full",
    options.previousImageBase64 ? "merged" : "single",
  ].join("+");
  trace(`analyzing frame (${mode}): ${episodeId} @ ${videoTime.toFixed(1)}s`);
  const record = await derivations.analyze({
    courseId: courses.active?.id ?? "",
    episodeId,
    videoTime,
    imageBase64,
    previousImageBase64: options.previousImageBase64,
    cropped: options.cropped,
  });
  if (!record) {
    trace(`frame analysis failed: ${derivations.error}`);
    reportError("video", `frame analysis failed: ${derivations.error}`);
  }
}

function retryDerivation() {
  const capture = lastCapture.value;
  if (!capture) return;
  void analyzeCapturedFrame(capture.episodeId, capture.videoTime, capture.imageBase64);
}


// --- Blackboard crop + merged captures -------------------------------
// Only the blackboard/slide area is worth sending: the classroom around it
// costs tokens and invites hallucinated formulas.
const cropMode = ref(false);
const cropBoxRef = ref<HTMLElement | null>(null);
const cropStart = ref<{ x: number; y: number } | null>(null);
const cropEnd = ref<{ x: number; y: number } | null>(null);

const cropSelection = computed<CropRect | null>(() => {
  const start = cropStart.value;
  const end = cropEnd.value;
  if (!start || !end) return null;
  return {
    x: Math.min(start.x, end.x),
    y: Math.min(start.y, end.y),
    w: Math.abs(end.x - start.x),
    h: Math.abs(end.y - start.y),
  };
});

const cropRectStyle = computed(() => {
  const rect = cropSelection.value;
  if (!rect) return {};
  return {
    left: `${rect.x}px`,
    top: `${rect.y}px`,
    width: `${rect.w}px`,
    height: `${rect.h}px`,
  };
});

function toggleCropMode() {
  cropMode.value = !cropMode.value;
  cropStart.value = null;
  cropEnd.value = null;
}

function cropPoint(event: PointerEvent) {
  const box = cropBoxRef.value?.getBoundingClientRect();
  if (!box) return null;
  return { x: event.clientX - box.left, y: event.clientY - box.top };
}

function onCropPointerDown(event: PointerEvent) {
  const point = cropPoint(event);
  if (!point) return;
  cropStart.value = point;
  cropEnd.value = point;
  (event.currentTarget as HTMLElement).setPointerCapture?.(event.pointerId);
}

function onCropPointerMove(event: PointerEvent) {
  if (!cropStart.value) return;
  const point = cropPoint(event);
  if (point) cropEnd.value = point;
}

function onCropPointerUp() {
  const rect = cropSelection.value;
  if (!rect || rect.w < 24 || rect.h < 24) {
    cropStart.value = null;
    cropEnd.value = null;
    return;
  }
  cropStart.value = null;
  cropEnd.value = null;
  void captureCroppedBoard(rect);
}

async function captureCroppedBoard(rect: CropRect) {
  cropError.value = "";
  try {
    const video = videoPlayerRef.value?.getVideo();
    if (!video) throw new Error("视频未就绪");
    const blob = await cropVideoFrame(video, rect);
    const dataBase64 = await blobToBase64(blob);
    cropMode.value = false;
    chat.addPendingImage({ mediaType: "image/png", dataBase64 });
    trace("cropped board captured");
    void analyzeCapturedFrame(linkage.currentEpisodeId, linkage.currentTime, dataBase64, {
      cropped: true,
    });
  } catch (e) {
    cropError.value = `框选截图失败: ${e instanceof Error ? e.message : String(e)}`;
    reportError("video", cropError.value);
  }
}

/** Capture this moment and merge it with the previous capture of the same
 *  board — the later frame usually reveals steps that were erased. */
async function captureMergedFrame() {
  cropError.value = "";
  const previous = lastCapture.value;
  const episodeId = linkage.currentEpisodeId;
  if (!previous || !episodeId || previous.episodeId !== episodeId) {
    derivations.setError("先截一帧，再翻到后面几秒点「合并上一帧」。");
    return;
  }
  try {
    const player = videoPlayerRef.value;
    if (!player) throw new Error("视频未就绪");
    const blob = await player.captureFrame();
    const dataBase64 = await blobToBase64(blob);
    chat.addPendingImage({ mediaType: "image/png", dataBase64 });
    trace("second frame captured for merge");
    void analyzeCapturedFrame(episodeId, linkage.currentTime, dataBase64, {
      previousImageBase64: previous.imageBase64,
    });
  } catch (e) {
    cropError.value = `连拍截图失败: ${e instanceof Error ? e.message : String(e)}`;
    reportError("video", cropError.value);
  }
}

function onDerivationJump(videoTime: number, pdfPage: number | null) {
  const episodeId = linkage.currentEpisodeId;
  if (!episodeId) return;
  linkage.jumpTo(episodeId, videoTime, pdfPage ?? undefined);
}

function askAboutDerivation(derivation: Derivation) {
  const lines: string[] = [`关于这张截图里的推导「${derivation.title}」：`];
  if (derivation.steps.length > 0) {
    derivation.steps.forEach((step, index) => {
      const formula = step.latex ? ` $${step.latex}$` : "";
      lines.push(`${index + 1}. ${step.text}${formula}`);
    });
  }
  if (derivation.result) lines.push(`结论：$${derivation.result}$`);
  lines.push("", "请解释一下这一步为什么成立？");
  chat.setDraft(lines.join("\n"));
}

// Selecting text inside the PDF opens a small bar (解释/翻译/追问): we just
// prefill the chat input, so the user can edit before sending.
/** 精读 from the popover: studied in its own tab. */
function onPdfReading(payload: { text: string }) {
  void closeReadSelection(payload.text);
}

/**
 * A question typed into the selection popover: filed on the passage in its
 * colour, then answered in the chat with the passage quoted.
 */
async function onPdfAsk(payload: PickedPassage & { question: string; color: HighlightColor }) {
  const prompt = askPrompt(payload.text, Math.max(1, linkage.pdfPage), payload.question);
  if (!prompt) return;
  // Asking again about a passage that is already filed reuses its highlight:
  // the new question and colour replace the old ones instead of stacking a
  // twin on the same words.
  let record: Highlight | null = null;
  if (activeHighlight.value) {
    const existing = activeHighlight.value;
    await highlights.setColor(existing.id, payload.color);
    await highlights.attachAnnotation(
      existing.id,
      existing.translation ?? "",
      existing.explanation ?? "",
      payload.question,
    );
    await highlights.setAnswer(existing.id, payload.question, "");
    record = { ...existing, question: payload.question, answer: "", color: payload.color };
  } else {
    record = await saveSelectionHighlight(
      { text: payload.text, rect: payload.rect },
      "",
      payload.question,
      payload.color,
    );
  }
  // The chat drops a second question while an answer is still streaming:
  // then the question waits in the composer instead of vanishing.
  if (chat.streaming) {
    chat.setDraft(prompt);
    return;
  }
  const turn = chat.messages.length;
  pendingAnswerHighlight.value = record?.id ?? null;
  try {
    await chat.send(prompt);
    // The answer is filed on the passage it was asked about.
    const reply = chat.messages[turn + 1];
    if (record && reply?.role === "assistant" && reply.text.trim()) {
      void highlights.setAnswer(record.id, payload.question, reply.text.trim());
    }
  } finally {
    pendingAnswerHighlight.value = null;
  }
}

function toggleSelectionMode() {
  // Plain box-select: turning it on leaves formula/figure mode, turning it off
  // leaves every crop mode so the toolbar never ends up with a stuck active one.
  if (selectionMode.value) {
    exitCropModes();
    return;
  }
  figureMode.value = false;
  formulaMode.value = false;
  selectionMode.value = true;
  cropError.value = "";
}

/** Leave every crop mode (formula / figure / plain box-select) and hide the overlay. */
function exitCropModes() {
  noteCapture.value = false;
  formulaMode.value = false;
  figureMode.value = false;
  selectionMode.value = false;
  cropError.value = "";
}

// When a section is taught in several episodes, the tree click opens this
// picker instead of jumping straight to the first entry.
const pendingPicker = ref<{
  sectionNumber: string;
  sectionTitle: string;
  options: SectionLocation[]
} | null>(null);

const currentEpisode = computed(() =>
  linkage.currentEpisodeId
    ? indexStore.episode(linkage.currentEpisodeId)
    : undefined,
);

// 中文配音：把当前这一讲的英文讲稿翻成中文，用 DeepSeek TTS 合成音轨后
// 与视频合并。完成后直接把视频源切换成配音版。
const dubJob = ref<DubProgress | null>(null);
const currentDubJob = computed(() => {
  const job = dubJob.value;
  return job?.courseId === courses.active?.id && job?.episodeId === linkage.currentEpisodeId ? job : null;
});
/** 已经生成过配音的讲次；点开即用，绝不重新合成。 */
const dubbedEpisodes = ref<string[]>([]);
/** 当前是否播放配音版（用户可切回原声）。 */
const preferDub = ref(true);
const currentHasDub = computed(
  () => !!currentEpisode.value && dubbedEpisodes.value.includes(currentEpisode.value.id),
);
const playingDub = computed(() => preferDub.value && currentHasDub.value);
let stopDubProgress: (() => void) | undefined;
/// 课件补充：随课程保存的外部资料链接（index.json supplements）。
const supplements = ref<CourseSupplement[]>([]);
const supplementsOpen = ref(false);
const supplementDraft = ref({ name: "", url: "" });
async function addSupplement() {
  const course = courses.active;
  if (!course) return;
  const name = supplementDraft.value.name.trim() || "课件";
  const url = supplementDraft.value.url.trim();
  if (!url.startsWith("http")) return;
  supplements.value = await addCourseSupplement(course.id, name, url);
  supplementDraft.value = { name: "", url: "" };
}
async function removeSupplement(i: number) {
  const course = courses.active;
  if (!course) return;
  supplements.value = await removeCourseSupplement(course.id, i);
}
function openSupplement(url: string) {
  void openCourseSupplement(url).catch(() => {});
}

const dubLabel = computed(() => {
  const job = currentDubJob.value;
  if (!job || job.state === "failed") {
    return currentHasDub.value ? (playingDub.value ? "中文配音版" : "原声") : "中文配音";
  }
  if (job.state === "done") return "配音完成";
  return job.total ? `配音 ${job.done ?? 0}/${job.total}` : "配音准备中…";
});

async function dubCurrentEpisode(event?: MouseEvent) {
  const courseId = courses.active?.id;
  const episodeId = linkage.currentEpisodeId;
  if (!courseId || !episodeId || dubJob.value?.state === "running") return;
  const force = !!event?.shiftKey;
  const scope = { courseId, episodeId };
  const previousPreference = preferDub.value;
  dubJob.value = { ...scope, state: "running" };
  try {
    if (!force && dubbedEpisodes.value.includes(episodeId)) {
      const episode = currentEpisode.value;
      if (episode) {
        const file = previousPreference ? episode.videoFile : `dubbed/${episodeId}_zh.mp4`;
        const url = await resolveAsset("video", file);
        if (courses.active?.id !== courseId) return;
        if (linkage.currentEpisodeId === episodeId) {
          preferDub.value = !previousPreference;
          videoSrc.value = url;
          videoElKey.value++;
        }
      }
      dubJob.value = null;
      return;
    }
    const file = await dubEpisode(courseId, episodeId, undefined, force);
    if (courses.active?.id !== courseId) return;
    trace(`dubbed audio ready: ${file}`);
    if (!dubbedEpisodes.value.includes(episodeId)) {
      dubbedEpisodes.value = [...dubbedEpisodes.value, episodeId].sort();
    }
    if (linkage.currentEpisodeId === episodeId) {
      const url = await resolveAsset("video", file);
      if (courses.active?.id !== courseId) return;
      if (linkage.currentEpisodeId === episodeId) {
        videoSrc.value = url;
        videoElKey.value++;
        preferDub.value = true;
      }
    }
    handleDubProgress({ ...scope, state: "done" });
  } catch (e) {
    if (courses.active?.id !== courseId) return;
    preferDub.value = previousPreference;
    handleDubProgress({ ...scope, state: "failed", detail: e instanceof Error ? e.message : String(e) });
  }
}

function handleDubProgress(event: DubProgress) {
  if (event.courseId !== courses.active?.id || dubJob.value?.episodeId !== event.episodeId) return;
  dubJob.value = event;
  if (event.state === "done") {
    window.setTimeout(() => {
      if (dubJob.value === event) dubJob.value = null;
    }, 6000);
  }
}

watch(
  [() => linkage.currentEpisodeId, () => playingDub.value],
  async ([episodeId]) => {
    subtitleLines.value = [];
    if (!episodeId) return;
    try {
      // 播配音版时用中文字幕；字幕与英文原句同一时间轴。
      subtitleLines.value = await loadTranscriptLines(
        episodeId,
        playingDub.value ? "zh" : undefined,
      );
      trace(`subtitles: ${subtitleLines.value.length} lines for ${episodeId}`);
    } catch (e) {
      // A missing transcript must not break playback.
      trace(`subtitles unavailable for ${episodeId}: ${e}`);
    }
  },
  { immediate: true },
);


onMounted(async () => {
  // Observe both the workspace (height is constant during a chat-pane drag)
  // and the top row (width governs center-pane remainder). We push both
  // measurements into the layout composable; whichever entry fired most
  // recently decides each axis.
  resizeObserver = new ResizeObserver((entries) => {
    for (const entry of entries) {
      if (entry.target === panesRef.value && entry.contentRect.width > 0) {
        layout.setContainerSize(
          entry.contentRect.width,
          layout.containerHeight.value,
        );
      } else if (entry.target === workspaceRef.value && entry.contentRect.height > 0) {
        layout.setContainerSize(
          layout.containerWidth.value,
          entry.contentRect.height,
        );
      }
    }
  });
  if (workspaceRef.value) resizeObserver.observe(workspaceRef.value);
  if (panesRef.value) resizeObserver.observe(panesRef.value);

  stopChapterJob = await onAutoChapters(handleAutoChapters).catch(() => undefined);
  stopDubProgress = await onDubProgress(event => {
    if (event.state === "running") handleDubProgress(event);
  }).catch(() => undefined);
  await courses.load().catch((e) => {
    loadError.value = e instanceof Error ? e.message : String(e);
    reportError("app", `course library failed: ${loadError.value}`);
  });
  await loadCourseContent();
});

const textbooks = computed(() => textbookList(indexStore.index));
const currentTextbook = computed(() => textbooks.value[textbookIndex.value] ?? textbooks.value[0]);

function textbookReference(page: number) {
  const volume = encodeURIComponent(currentTextbook.value?.pdfFile ?? "");
  return `[教材 · 第 ${page} 页](#matrixstudy-pdf/${page}/${volume})`;
}

function videoNoteReference(episode: string, time: number) {
  const seconds = Math.floor(time);
  const timestamp = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  return `[视频 · ${timestamp}](#matrixstudy-video/${seconds}/${encodeURIComponent(episode)})`;
}

function insertChatIntoNotes(question: string, answer: string, citations: Citation[], truncated: boolean) {
  const notes = textbookNotes.value;
  if (!notes?.ready) return;
  const quotedQuestion = question.split(/\r?\n/).map(line => `> ${line}`).join("\n");
  const references = citations.flatMap((citation, index) => {
    const links: string[] = [];
    if (indexStore.episode(citation.episodeId)) {
      links.push(videoNoteReference(citation.episodeId, citation.tStart));
    }
    if (citation.pdfPage) {
      links.push(textbooks.value.length === 1
        ? textbookReference(citation.pdfPage)
        : `教材第 ${citation.pdfPage} 页`);
    }
    return links.length ? [`- [${index + 1}] ${links.join(" · ")}`] : [];
  });
  notes.appendMarkdown([
    "## 课程问答",
    question && `**问题**\n\n${quotedQuestion}`,
    `**AI 回答**\n\n${answer.trim()}`,
    truncated && "> 回答因达到输出长度上限而截断。",
    references.length && `**引用**\n\n${references.join("\n")}`,
  ].filter(Boolean).join("\n\n"));
  chatFullscreen.value = false;
  exitCropModes();
  centerTab.value = "textbook-notes";
}

function citeNoteVideo() {
  const episode = linkage.currentEpisodeId;
  if (episode) textbookNotes.value?.appendMarkdown(videoNoteReference(episode, linkage.currentTime));
}

async function captureVideoForNote() {
  const notes = textbookNotes.value;
  const episode = linkage.currentEpisodeId;
  const player = videoPlayerRef.value;
  if (!notes || !episode || !player) return;
  noteVideoError.value = "";
  const reference = videoNoteReference(episode, linkage.currentTime);
  try {
    const image = await blobToBase64(await player.captureFrame());
    if (textbookNotes.value === notes) {
      notes.appendMarkdown(`![课程视频截图](data:image/png;base64,${image})\n\n${reference}`);
    }
  } catch {
    if (textbookNotes.value === notes) noteVideoError.value = "视频截图失败，请确认视频已加载后重试。";
  }
}

const noteVideoError = ref("");

async function openNoteReference(reference: string) {
  const match = /^#matrixstudy-(pdf|video)\/(\d+)\/([^/]*)$/.exec(reference);
  if (!match) return;
  const [, kind, position, encoded] = match;
  const offset = Number(position);
  if (!Number.isSafeInteger(offset)) return;
  let id: string;
  try { id = decodeURIComponent(encoded); } catch { return; }
  if (kind === "pdf" && offset > 0) {
    const volume = textbooks.value.findIndex(book => book.pdfFile === id);
    if (volume < 0) return;
    const courseId = courses.active?.id;
    if (volume !== textbookIndex.value) await chooseTextbook(volume);
    if (courses.active?.id !== courseId) return;
    centerTab.value = "pdf";
    linkage.setPdfPage(offset);
  } else if (kind === "video" && indexStore.episode(id)) {
    await jumpToLocation({ episodeId: id, videoStart: offset, pdfPage: linkage.pdfPage });
  }
}

/** Resolves the PDF of the currently selected volume. */
async function loadTextbook() {
  const book = currentTextbook.value;
  pdfMissing.value = !book;
  if (!book) {
    pdfSrc.value = "";
    return;
  }
  trace(`resolving PDF asset: ${book.pdfFile}`);
  pdfSrc.value = await resolveAsset("pdf", book.pdfFile);
  trace(`PDF asset URL: ${pdfSrc.value}`);
}

/** Switches volume, remembering where each book was left. */
async function chooseTextbook(next: number) {
  const previous = currentTextbook.value;
  if (previous) textbookPages.set(previous.pdfFile, Math.max(1, linkage.pdfPage));
  textbookIndex.value = next;
  const book = currentTextbook.value;
  // Set the page before the source changes so the new document opens there.
  linkage.pdfPage = book ? Math.max(1, textbookPages.get(book.pdfFile) ?? 1) : 1;
  await loadTextbook();
}

/**
 * Sections generated per-PDF carry their owning volume in `pages`. When the
 * clicked section belongs to another PDF, switch to it first and return that
 * page; undefined means "no per-volume hint, keep the caller's fallbacks".
 */
async function pageWithVolume(sectionNumber: string): Promise<number | undefined> {
  const section = indexStore.sectionByNumber(sectionNumber);
  const book = currentTextbook.value;
  if (!section || !book) return undefined;
  const here = section.pages?.[book.pdfFile];
  if (here !== undefined && here > 0) return Math.max(1, here);
  const idx = textbooks.value.findIndex((b) => (section.pages?.[b.pdfFile] ?? 0) > 0);
  if (idx >= 0) {
    await chooseTextbook(idx);
    return Math.max(1, section.pages?.[textbooks.value[idx]?.pdfFile] ?? 1);
  }
  return undefined;
}

/**
 * Page to open for a section in the currently selected volume. The primary
 * textbook keeps using `pdfPage`; extra volumes use their entry in `pages`.
 */
function pageForSection(sectionNumber: string | undefined): number | undefined {
  if (!sectionNumber) return undefined;
  const section = indexStore.sectionByNumber(sectionNumber);
  const book = currentTextbook.value;
  if (!section || !book) return undefined;
  if (book.pdfFile === indexStore.index?.textbook.pdfFile) return Math.max(1, section.pdfPage || 1);
  return Math.max(1, section.pages?.[book.pdfFile] ?? 1);
}

/** Lets the user pick a downloaded PDF and attach it as the course textbook. */
async function loadLocalTextbook() {
  const courseId = courses.active?.id;
  if (!courseId) return;
  const picked = await openFileDialog({
    multiple: false,
    filters: [{ name: "PDF", extensions: ["pdf"] }],
  });
  if (typeof picked !== "string" || !picked) return;
  try {
    await attachTextbook(courseId, picked);
    await loadCourseContent();
  } catch (e) {
    loadError.value = e instanceof Error ? e.message : String(e);
  }
}

/** Loads everything that belongs to the active course package. */
async function loadCourseContent() {
  const courseId = courses.active?.id;
  loadError.value = "";
  videoSrc.value = "";
  pdfSrc.value = "";
  pdfMissing.value = false;
  paperSection.value = null;
  try {
    trace("loading course content...");
    const applied = await indexStore.load(() => loadIndex(courseId), courseId);
    if (!applied || courses.active?.id !== courseId) return;
    if (indexStore.index) {
      trace(`index loaded: ${indexStore.index.episodes.length} episodes`);
      linkage.bindIndex(indexStore.index);
      supplements.value = indexStore.index.supplements ?? [];
      textbookIndex.value = 0;
      await loadTextbook();
    }
  } catch (e) {
    if (courses.active?.id !== courseId) return;
    loadError.value = e instanceof Error ? e.message : String(e);
    reportError("app", `startup failed: ${loadError.value}`);
  }
  await derivations.load(courses.active?.id ?? "");
  await highlights.load(courses.active?.id ?? "");
  try {
    dubbedEpisodes.value = await listDubbed(courses.active?.id ?? "");
  } catch {
    dubbedEpisodes.value = [];
  }
}

/** Switching course: forget the previous course's conversation and content. */
async function onCourseSwitched() {
  emptyLibrary.value = undefined;
  exitCropModes();
  noteVideoError.value = "";
  dubJob.value = null;
  chat.clear();
  derivations.clear();
  lastCapture.value = null;
  cropMode.value = false;
  subtitleLines.value = [];
  centerTab.value = "pdf";
  await loadCourseContent();
  // Each course keeps its own conversation: bring back this course's last one.
  await chat.restore();
}

async function openNotebookSource(id: string, page?: number, section?: string) {
  emptyLibrary.value = undefined;
  if (courses.active?.id !== id) {
    try {
      await courses.switchTo(id);
      await onCourseSwitched();
    } catch {
      return;
    }
  }
  closePapers();
  centerTab.value = "pdf";
  if (isSpec.value && section) {
    await nextTick();
    goSpecClause(section);
  } else if (page) linkage.setPdfPage(page);
}

async function onCourseAdded(course: { id: string }) {
  courseDialogOpen.value = false;
  paperDialogOpen.value = false;
  specDialogOpen.value = false;
  try {
    await courses.switchTo(course.id);
  } catch {
    loadError.value = courses.error;
    return false;
  }
  await onCourseSwitched();
  return true;
}

// Keep the subtitle row sized to the actual video area (window resize, pane
// drags, subtitle toggle, episode change with a different aspect ratio).
watch([subtitlesOn, subtitleLines, videoAspect, videoSrc], refreshSubtitleRow);

/** The stage only exists once a video is loaded, so (re)attach lazily. */
function ensureStageObserver() {
  if (typeof ResizeObserver === "undefined") return;
  stageObserver ??= new ResizeObserver(() => refreshSubtitleRow());
  stageObserver.disconnect();
  if (videoStageRef.value) stageObserver.observe(videoStageRef.value);
}
watch(videoStageRef, ensureStageObserver, { flush: "post" });

onMounted(() => {
  window.addEventListener("resize", refreshSubtitleRow);
  window.addEventListener("keydown", onEscape);
});

function onEscape(event: KeyboardEvent) {
  if (event.key !== "Escape") return;
  if (selectionMode.value || formulaMode.value || figureMode.value) {
    exitCropModes();
    return;
  }
  if (chatFullscreen.value) {
    chatFullscreen.value = false;
  }
}

onBeforeUnmount(() => {
  stopChapterJob?.();
  stopDubProgress?.();
  resizeObserver?.disconnect();
  stageObserver?.disconnect();
  window.removeEventListener("resize", refreshSubtitleRow);
  window.removeEventListener("keydown", onEscape);
});

function onSelectPaperSection(section: Section) {
  centerTab.value = "pdf";
  const previous = paperSection.value;
  const same = previous?.pdfPage === section.pdfPage && previous.title === section.title && previous.number === section.number;
  if (!same) paperSectionPage = Math.max(1, section.pdfPage);
  paperSection.value = { ...section };
  linkage.setPdfPage(paperSectionPage);
}

function onPaperHeadingPage(page: number) {
  paperSectionPage = page;
  linkage.setPdfPage(page);
}

watch(() => linkage.pdfPage, (page) => {
  if (paperSection.value && paperSectionPage !== page) paperSection.value = null;
});

async function onSelectSection(sectionNumber: string) {
  const locs = indexStore.sectionLocations(sectionNumber);
  if (locs.length === 0) {
    // No direct video mapping. Try a same-chapter fallback so the user lands
    // on the closest related video (otherwise this chapter may have been
    // covered at the start of an episode and we have no later reference).
    const section = indexStore.sectionByNumber(sectionNumber);
    const fallback = indexStore.index
      ? nearestVideoLocation(indexStore.index.episodes, sectionNumber)
      : undefined;
    if (fallback) {
      trace(
        `section ${sectionNumber}: no direct video mapping, falling back to ${fallback.episodeId}@${fallback.videoStart}s (same chapter)`,
      );
      const page = (await pageWithVolume(sectionNumber)) ?? pageForSection(sectionNumber) ?? section?.pdfPage;
      if (page) linkage.setPdfPage(page);
      await jumpToLocation({ ...fallback, pdfPage: page ?? fallback.pdfPage });
    } else {
      // Entire chapter has no video mappings yet; just flip the PDF.
      trace(`section ${sectionNumber}: no video mapping in chapter, flipping PDF only`);
      const page = (await pageWithVolume(sectionNumber)) ?? pageForSection(sectionNumber) ?? section?.pdfPage;
      if (page) linkage.setPdfPage(page);
    }
    return;
  }
  if (locs.length > 1) {
    const section = indexStore.sectionByNumber(sectionNumber);
    pendingPicker.value = {
      sectionNumber,
      sectionTitle: section?.title ?? "",
      options: locs,
    };
    return;
  }
  const page = pageForSection(sectionNumber);
  await jumpToLocation(page ? { ...locs[0], pdfPage: page } : locs[0]);
}

/** 习题课/复习课: no section mapping, so jump to the episode start and keep the PDF. */
async function onSelectReviewEpisode(episodeId: string) {
  const ep = indexStore.episode(episodeId);
  if (!ep) return;
  trace(`-> review episode ${episodeId} @ 0s`);
  await jumpToLocation({ episodeId, videoStart: 0, pdfPage: linkage.pdfPage });
}

/** Multi-location picker: apply the current volume's page for that section. */
async function onChooseLocation(loc: SectionLocation) {
  const page = pageForSection(pendingPicker.value?.sectionNumber);
  await jumpToLocation(page ? { ...loc, pdfPage: page } : loc);
}

async function jumpToLocation(loc: SectionLocation) {
  pendingPicker.value = null;
  trace(
    `-> episode ${loc.episodeId} @ ${loc.videoStart}s, pdfPage ${loc.pdfPage}`,
  );
  if (!videoSrc.value || linkage.currentEpisodeId !== loc.episodeId) {
    const ep = indexStore.episode(loc.episodeId);
    if (ep) {
      // 有配音版且用户偏好在配音，就直接播配音版（持久化文件，不重新合成）。
      const useDub = preferDub.value && dubbedEpisodes.value.includes(ep.id);
      const file = useDub ? `dubbed/${ep.id}_zh.mp4` : ep.videoFile;
      videoSrc.value = await resolveAsset("video", file);
      trace(`video asset URL: ${videoSrc.value}`);
      videoElKey.value++;
    }
  }
  linkage.jumpTo(loc.episodeId, loc.videoStart, loc.pdfPage);
}

/** A citation chip was clicked: jump to the passage the answer quoted. */
async function onJumpCitation(citation: Citation) {
  trace(`citation -> ${citation.episodeId} @ ${citation.tStart}s`);
  await jumpToLocation({
    episodeId: citation.episodeId,
    videoStart: citation.tStart,
    pdfPage: citation.pdfPage ?? linkage.pdfPage,
  });
}

function cancelPicker() {
  pendingPicker.value = null;
}

/** Clicking a subtitle line seeks the video to that moment. */
function seekToSubtitle(t: number) {
  linkage.jumpTo(linkage.currentEpisodeId, t, linkage.pdfPage);
}

function onVideoMetadata(size: { width: number; height: number }) {
  if (size.width > 0 && size.height > 0) {
    videoAspect.value = size.width / size.height;
    refreshSubtitleRow();
  }
}

function onTimeUpdate(t: number) {
  linkage.updateTime(t);
}

// Prev/next buttons in the PdfViewer drive the linkage store, which suspends
// follow while the user manually pages.
function onPdfPageUpdate(page: number) {
  linkage.setPdfPage(page);
}

// Always-visible layout readout so we can see actual pane widths from the
// running app without opening devtools. Click to dump to the trace log.
const layoutReadout = computed(() =>
  `L ${layout.leftWidth.value} | C ${layout.centerWidth.value} | R ${layout.rightWidth.value} | B ${layout.bottomHeight.value}`,
);
function dumpLayout() {
  trace(`layout: ${layoutReadout.value}`);
}

// LLM config badge — surfaces the active ccSwitch provider's model + vision
// status. After the user switches providers in ccSwitch, they click the
// reload button to refresh this; if the new model supports vision, sending
// an image stops failing.
const llm = useLlmConfig();
onMounted(() => {
  void llm.load();
});
async function reloadLlm() {
  await llm.reload();
  trace(`llm reload: model=${llm.config.value?.model} vision=${llm.config.value?.vision}`);
}
</script>

<template>
  <div class="app">
   <SettingsPanel
     v-model:theme="colorTheme"
     :visible="settingsOpen"
     :current="llm.config.value"
     @close="settingsOpen = false"
   />
   <div class="shell">
    <SideRail
      :papers-page="onPapers"
      :discover-source="discoverSource"
      :library-open="libraryOpen"
      :library-focus="libraryFocus"
      :topic-library-open="onTopics"
      :research-open="onResearch"
      :diary-open="onDiary"
      :news-open="onNews"
      :ideas-open="onIdeas"
      @open-settings="settingsOpen = true"
      @library="toggleLibrary"
      @open-topic-library="mainView = 'topics'"
      @open-diary="mainView = 'diary'"
      @open-news="mainView = 'news'"
      @open-ideas="mainView = 'ideas'"
    />
    <LibraryPanel
      :open="libraryOpen && !onTopics && !onResearch && !onTeam && !onDiary && !onNews && !onIdeas"
      :focus="libraryFocus"
      @close="libraryOpen = false"
      @switched="onCourseSwitched"
      @add="openCourseDialog('course')"
      @add-paper="openCourseDialog('paper')"
      @add-spec="specDialogOpen = true"
      @discover="openPapers('arxiv')"
      @discover-bili="openPapers('bilibili')"
      @analyze-group="analyzePaperGroup"
    />
    <PaperNotebooks
      v-if="onTopics"
      :courses="courses.courses"
      :current-source="courses.active?.id"
      :current-page="Math.max(1, linkage.pdfPage)"
      :initial-notebook-id="selectedNotebookId"
      :import-update="notebookUpdate"
      :importing-notebooks="importingNotebooks"
      :import-errors="notebookImportErrors"
      @selected="selectedNotebookId = $event"
      @discover="discoverForNotebook"
      @notebook-queued="onNotebookQueued"
      @retry-import="runNotebookImports"
      @close="closePapers"
      @open-source="openNotebookSource"
      @research="openResearch"
      @remote-notebook="openNotebookLmNotebook"
      @team="openTeamRun"
    />
    <ResearchAssistant
      v-show="onResearch"
      ref="researchRef"
      :courses="courses.courses"
      :paper-groups="courses.paperGroups"
      @open-source="openNotebookSource"
      @open-topic="openResearchTopic"
    />
    <TeamPanel
      v-if="onTeam && teamNotebook"
      :notebook-id="teamNotebook.id"
      :notebook-title="teamNotebook.title"
      :source-ids="teamNotebook.sourceIds"
      :paper-titles="teamPaperTitles"
      :question="teamNotebook.question"
      @close="mainView = 'topics'"
    />

    <DiaryView
      v-if="onDiary"
      @close="mainView = 'reader'"
    />
    <NewsView
      v-if="onNews"
      @close="mainView = 'reader'"
      @imported="onNewsImported"
    />
    <IdeaView
      v-if="onIdeas"
      @close="mainView = 'reader'"
    />
    <div v-show="!onTopics && !onResearch && !onDiary && !onTeam && !onNews && !onIdeas" class="main">
    <header class="titlebar">
      <span class="app-title">{{ emptyLibrary ? "资料库" : courses.active?.title ?? "课程" }}</span>
      <button
        v-if="canAutoChapters && !chapterJob"
        class="chapter-auto-btn"
        title="按转写稿（或画面）自动生成章节目录"
        data-action="auto-chapters"
        @click="runAutoChapters"
      >自动分章</button>
      <span v-if="chapterJob" class="badge chapter-job" data-role="chapter-job">
        {{ chapterJobLabel }}
      </span>
      <ModelPicker />
      <button
        class="settings-btn"
        title="设置（外观与模型）"
        data-action="open-settings"
        @click="settingsOpen = true"
      >⚙</button>
      <span
        v-if="llm.config.value"
        class="llm-reload"
        title="在 ccSwitch 切换 provider 后,点此重读"
        data-action="reload-llm"
        @click="reloadLlm"
      >↻</span>
      <AddCourseDialog
        :visible="courseDialogOpen"
        @close="courseDialogOpen = false"
        @added="onCourseAdded"
      />
      <AddPaperDialog
        :visible="paperDialogOpen"
        @close="paperDialogOpen = false"
        @added="onCourseAdded"
      />
      <AddSpecDialog :visible="specDialogOpen" @close="specDialogOpen = false" @imported="onPaperImported" />
      <span
        class="layout-readout"
        title="点击把布局状态写入日志"
        @click="dumpLayout"
      >{{ layoutReadout }}</span>
    </header>

    <div v-if="loadError" class="fatal">{{ loadError }}</div>
    <div v-if="startupError" class="fatal">startup: {{ startupError }}</div>

    <div
      ref="workspaceRef"
      class="workspace"
      :class="[`chat-position-${chatPosition}`, { 'chat-fullscreen': chatFullscreen }]"
    >
      <DiscoverView
        :visible="onPapers"
        :source="discoverSource"
        :target-notebook-id="discoverNotebookId"
        @close="closeDiscovery"
        @notebook-queued="onNotebookQueued"
        @imported="onPaperImported"
      />

      <p v-if="!onPapers && emptyLibrary" class="library-empty" role="status">{{ emptyLibraryText[emptyLibrary] }}</p>
      <div
        ref="panesRef"
        v-show="!onPapers && !emptyLibrary"
        class="panes"
        :class="{ 'paper-mode': docMode }"
      >
        <aside
          class="pane left"
          :class="{ 'spec-directory': isSpec }"
          :style="{ width: layout.leftWidth.value + 'px' }"
        >
          <IndexTree
            v-if="indexStore.loaded && indexStore.courseId === courses.active?.id"
            :key="indexStore.courseId"
            :active-section="isSpec ? specAnchor ?? undefined : linkage.activeSection"
            :plain-numbers="docMode"
            :spec="isSpec"
            :paper="isPaper"
            :paper-section="paperSection"
            @select="onSelectSection"
            @select-spec="goSpecClause"
            @select-paper="onSelectPaperSection"
            @select-episode="onSelectReviewEpisode"
          />
        </aside>
        <Divider
          pane="left"
          :layout="layout"
          :container-size="layout.containerWidth.value"
        />

        <main
          class="pane center"
          :style="
            docMode
              ? { flex: '1 1 0%', width: 'auto' }
              : { width: layout.centerWidth.value + 'px' }
          "
        >
          <div class="pane-tabs" role="tablist">
            <button
              type="button"
              role="tab"
              data-tab="pdf"
              :class="{ active: centerTab === 'pdf' }"
              :aria-selected="centerTab === 'pdf'"
              @click="centerTab = 'pdf'"
            >
              {{ isPaper ? "论文" : isSpec ? "规范" : "教材" }}
            </button>
            <button
              v-if="isPaper"
              type="button"
              role="tab"
              data-tab="insights"
              :class="{ active: centerTab === 'insights' }"
              :aria-selected="centerTab === 'insights'"
              @click="openInsightsTab"
            >
              速览
            </button>
            <button
              v-if="isPaper"
              type="button"
              role="tab"
              data-tab="english"
              :class="{ active: centerTab === 'english' }"
              :aria-selected="centerTab === 'english'"
              @click="centerTab = 'english'"
            >
              学英语
            </button>
            <button
              v-if="isPaper"
              type="button"
              role="tab"
              data-tab="formulas"
              :class="{ active: centerTab === 'formulas' }"
              :aria-selected="centerTab === 'formulas'"
              @click="centerTab = 'formulas'"
            >
              公式
              <span v-if="formulas.items.length" class="tab-count">{{ formulas.items.length }}</span>
            </button>
            <button
              v-if="isDocument"
              type="button"
              role="tab"
              data-tab="notes"
              :class="{ active: centerTab === 'notes' }"
              :aria-selected="centerTab === 'notes'"
              @click="centerTab = 'notes'"
            >
              笔记
              <span v-if="highlights.items.length" class="tab-count">{{ highlights.items.length }}</span>
            </button>
            <button
              type="button"
              role="tab"
              data-tab="derivations"
              :class="{ active: centerTab === 'derivations' }"
              :aria-selected="centerTab === 'derivations'"
              @click="centerTab = 'derivations'"
            >
              {{ isPaper ? "解读" : "推导" }}
              <span v-if="derivations.items.length" class="tab-count">{{
                derivations.items.length
              }}</span>
            </button>
            <button
              v-if="isPaper"
              type="button"
              role="tab"
              data-tab="reading"
              :class="{ active: centerTab === 'reading' }"
              :aria-selected="centerTab === 'reading'"
              @click="centerTab = 'reading'"
            >
              精读
              <span v-if="readingPassage && selectionReading.status === 'ready'" class="tab-count">1</span>
            </button>
            <button
              v-if="isPaper"
              type="button"
              role="tab"
              data-tab="reader"
              :class="{ active: centerTab === 'reader' }"
              :aria-selected="centerTab === 'reader'"
              @click="centerTab = 'reader'"
            >
              对照读本
            </button>
            <button
              v-if="isPaper"
              type="button"
              role="tab"
              data-tab="knowledge"
              :class="{ active: centerTab === 'knowledge' }"
              :aria-selected="centerTab === 'knowledge'"
              @click="centerTab = 'knowledge'"
            >
              知识库
            </button>
            <button v-if="!isDocument && courses.active" type="button" role="tab"
              data-tab="textbook-notes" :class="{ active: centerTab === 'textbook-notes' }"
              :aria-selected="centerTab === 'textbook-notes'" @click="exitCropModes(); centerTab = 'textbook-notes'">
              手写笔记
            </button>
          </div>
          <div v-show="centerTab === 'pdf'" class="center-surface">
          <!-- 3GPP spec: the document is HTML (pandoc), read with its own tree-driven scrolling -->
          <div v-if="isSpec" class="spec-toolbar">
            <button
              type="button"
              data-action="spec-back"
              :disabled="!specCanGoBack"
              title="回到上一个条款"
              @click="specGoBack"
            >‹ 上一处</button>
            <span class="page-indicator">
              {{ specAnchor ? `§ ${specAnchor}` : "点击左侧章节跳转" }}
              <span v-if="specAnchorPage" class="dim">· 打印页 p.{{ specAnchorPage }}</span>
            </span>
            <span class="toolbar-spacer" />
            <button type="button" data-action="spec-top" @click="specGoTop">回到正文</button>
          </div>
          <SpecReader
            v-if="isSpec"
            ref="specReaderRef"
            :course-id="courses.active?.id ?? ''"
            :anchor="specAnchor"
            :page="specAnchorPage"
            @navigate="goSpecClause"
          />
          <div v-else class="pdf-toolbar">
            <select
              v-if="textbooks.length > 1"
              class="textbook-picker"
              data-role="textbook-picker"
              :value="textbookIndex"
              @change="chooseTextbook(Number(($event.target as HTMLSelectElement).value))"
            >
              <option
                v-for="(book, i) in textbooks"
                :key="book.pdfFile"
                :value="i"
                :title="book.title || book.pdfFile"
              >
                {{ textbookLabel(book) }}
              </option>
            </select>
            <button
              type="button"
              data-action="pdf-prev"
              :disabled="!pdfViewerRef || linkage.pdfPage <= 1"
              @click="pdfViewerRef?.goPrev()"
            >
              ‹ 上一页
            </button>
            <span class="page-indicator">
              第 {{ Math.max(1, linkage.pdfPage) }} 页
              <span v-if="pdfViewerRef">/ {{ pdfViewerRef.getNumPages() }}</span>
            </span>
            <button
              type="button"
              data-action="pdf-next"
              :disabled="!pdfViewerRef || linkage.pdfPage >= pdfViewerRef.getNumPages()"
              @click="pdfViewerRef?.goNext()"
            >
              下一页 ›
            </button>
            <button
              v-if="isPaper"
              type="button"
              data-action="toggle-pdf-translate"
              :class="{ active: pdfTranslated }"
              :aria-pressed="pdfTranslated"
              title="在原文旁打开双语阅读面板"
              @click="pdfTranslated = !pdfTranslated"
            >
              {{ pdfTranslated ? "关闭译文" : "逐段翻译" }}
            </button>
            <button
              type="button"
              class="fit-toggle"
              data-action="toggle-pdf-fit"
              :title="pdfFit === 'page' ? '整页显示：一页完整可见' : '适合宽度：填满栏宽，上下滚动'"
              @click="pdfFit = pdfFit === 'page' ? 'width' : 'page'"
            >
              {{ pdfFit === "page" ? "整页" : "适宽" }}
            </button>
            <span class="toolbar-spacer" />
            <button
              type="button"
              data-action="toggle-select"
              :class="{ active: selectionMode && !figureMode }"
              @click="toggleSelectionMode"
            >
              {{ selectionMode && !figureMode ? '取消框选' : '框选截图' }}
            </button>
            <button
              v-if="isPaper"
              type="button"
              data-action="toggle-formula-mode"
              :class="{ active: formulaMode }"
              @click="toggleFormulaMode"
            >
              {{ formulaMode ? '取消公式' : '解释公式' }}
            </button>
            <button
              type="button"
              data-action="toggle-figure-mode"
              :class="{ active: figureMode && !formulaMode }"
              :disabled="formulaMode"
              @click="toggleFigureMode"
            >
              {{ figureMode ? '取消解读' : '解读图表' }}
            </button>
            <span v-if="noteCapture" role="status">框选后插入手写笔记</span>
            <span v-if="cropError" class="crop-error">{{ cropError }}</span>
          </div>
          <PdfViewer
            v-if="!isSpec && pdfSrc"
            ref="pdfViewerRef"
            :src="pdfSrc"
            :page="Math.max(1, linkage.pdfPage)"
            :fit="pdfFit"
            :selection-mode="selectionMode"
            @update:page="onPdfPageUpdate"
            @section-page="onPaperHeadingPage"
            @select="onPdfSelect"
            @select-cancel="onPdfSelectCancel"
            @reading="onPdfReading"
            @ask="onPdfAsk"
            @text-select="onPdfTextSelect"
            :highlights="pageHighlights"
            :annotation="selectionAnnotation"
            :note="selectionNote"
            :annotation-text="activeSelection?.text ?? ''"
            :question="selectionQuestion"
            :answer="selectionAnswer"
            :answering="selectionAnswering"
            :highlight-color="selectionColor"
            @highlight-open="onHighlightOpen"
            @color="onHighlightColor"
            :paper="isPaper"
            :translated="isPaper && pdfTranslated"
            :section-target="paperSection"
            @note="onPdfNote"
          />
          <div v-else-if="!isSpec" class="placeholder">
            {{ pdfMissing ? "该课程没有 PDF 教材" : "PDF 加载中…" }}
            <button v-if="pdfMissing" type="button" class="tool-btn" data-role="load-textbook" @click="loadLocalTextbook">
              📂 加载本地课件
            </button>
          </div>
          </div>
          <TextbookNotes v-if="!isDocument && courses.active" v-show="centerTab === 'textbook-notes'"
            :key="courses.active.id" ref="textbookNotes" :course-id="courses.active.id" :can-capture="!!pdfSrc"
            :can-capture-video="!!videoSrc && !!currentEpisode" :video-error="noteVideoError"
            @capture="exitCropModes(); centerTab = 'pdf'; noteCapture = true; selectionMode = true"
            @capture-video="captureVideoForNote"
            @cite-page="textbookNotes?.appendMarkdown(textbookReference(Math.max(1, linkage.pdfPage)))"
            @cite-video="citeNoteVideo" @open-reference="openNoteReference" />
          <DerivationPanel
            v-show="centerTab === 'derivations'"
            @jump="onDerivationJump"
            @ask="askAboutDerivation"
            @retry="retryDerivation"
            @cancel="() => derivations.cancel()"
          />
          <ReaderPanel
            v-if="isPaper"
            v-show="centerTab === 'reader'"
            :course-id="courses.active?.id ?? ''"
            @jump="(page) => onHighlightJump(page)"
          />
          <ReadingPanel
            v-if="isPaper"
            v-show="centerTab === 'reading'"
            :sentence="readingPassage?.sentence ?? ''"
            :context="readingPassage?.context ?? ''"
            :page="readingPassage?.page ?? 0"
            :state="selectionReading"
            :filed="selectionReading.status === 'ready'"
            @cancel="closeSelectionReading"
            @retry="readingPassage && closeReadSelection(readingPassage.sentence)"
            @back="centerTab = 'pdf'"
            @open-library="centerTab = 'knowledge'"
          />
          <KnowledgeBase
            v-if="isPaper"
            v-show="centerTab === 'knowledge'"
            :paper-id="courses.active?.id ?? ''"
            @jump="openNotebookSource"
          />
          <FormulaPanel
            v-if="isPaper"
            v-show="centerTab === 'formulas'"
            :current="formulas.current"
            :items="formulas.items"
            :pending="formulas.pending"
            :error="formulas.error"
            :loading="formulas.loading"
            @level="onFormulaLevel"
            @ask="onFormulaAsk"
            @save-note="onFormulaSaveNote"
            @jump="(page) => { centerTab = 'pdf'; linkage.setPdfPage(page); }"
            @delete="(id) => formulas.remove(id)"
            @select="(f) => (formulas.current = f)"
            @retry="() => lastFormulaCrop && explainPdfFormula(lastFormulaCrop.imageBase64)"
            @cancel="() => formulas.cancel()"
          />
          <NotesPanel v-if="isDocument" v-show="centerTab === 'notes'" @jump="(page, section) => onHighlightJump(page, section)" />
          <PaperInsightsPanel
            v-if="isPaper"
            v-show="centerTab === 'insights'"
            :summary="paperSummary"
            :loading="paperSummaryLoading"
            :error="paperSummaryError"
            :card="paperCard"
            :card-loading="paperCardLoading"
            :card-error="paperCardError"
            @generate="loadPaperSummary"
            @generate-card="loadPaperCard"
            @deep-read="deepReadActivePaper"
          />
          <EnglishMiningPanel
            v-if="isPaper"
            v-show="centerTab === 'english'"
            :course-id="courses.active?.id ?? ''"
            @jump="(page) => { centerTab = 'pdf'; linkage.setPdfPage(page); }"
          />
        </main>

        <Divider
          v-if="!docMode"
          pane="right"
          :layout="layout"
          :container-size="layout.containerWidth.value"
        />
        <section
          v-if="!docMode"
          class="pane right"
          :style="{ width: layout.rightWidth.value + 'px' }"
        >
          <!-- 与左侧一致的两行布局：tab 行 + 工具行。 -->
          <div class="video-tabs" role="tablist" aria-label="视频区">
            <span class="video-tab" role="tab" aria-selected="true">视频</span>
          </div>
          <div class="video-toolbar">
            <button
              type="button"
              data-action="dub-episode"
              :class="{ on: playingDub }"
              :disabled="!currentEpisode || dubJob?.state === 'running'"
              :title="currentHasDub ? '这一讲已有中文配音：点击在原声 / 配音版之间切换（Shift+点击重新生成）' : '把这一讲翻成中文并用 DeepSeek TTS 生成中文配音（生成后保存到课程目录，不会重复计费）'"
              @click="dubCurrentEpisode"
            >
              🗣 {{ dubLabel }}{{ currentHasDub && currentDubJob?.state !== "running" ? "（切换）" : "" }}
            </button>
            <span class="toolbar-spacer" />
            <div class="supplement-wrap">
              <button
                type="button"
                data-action="toggle-supplements"
                :class="{ on: supplementsOpen }"
                :title="supplements.length ? '课件补充（点击查看/打开）' : '添加课件资料链接（网盘/文档）'"
                @click="supplementsOpen = !supplementsOpen"
              >
                📎 课件{{ supplements.length ? ` ${supplements.length}` : "" }}
              </button>
              <div v-if="supplementsOpen" class="supplement-pop" data-role="supplement-pop">
                <div v-for="(item, i) in supplements" :key="item.url + i" class="supplement-row" data-role="supplement-row" @click="openSupplement(item.url)">
                  <span class="supplement-link">{{ item.name || "课件" }}</span>
                  <button type="button" class="supplement-del" title="删除这条课件链接" @click.stop="removeSupplement(i)">✕</button>
                </div>
                <div class="supplement-add">
                  <input v-model="supplementDraft.name" type="text" placeholder="名称（如 课件PPT）" aria-label="课件名称" />
                  <input v-model="supplementDraft.url" type="text" placeholder="https://pan.baidu.com/s/... 提取码写在链接里" aria-label="课件链接" @keydown.enter="addSupplement" />
                  <button type="button" data-action="supplement-add" @click="addSupplement">添加</button>
                </div>
              </div>
            </div>
            <button
              type="button"
              class="subtitle-toggle"
              :class="{ on: subtitlesOn }"
              data-action="toggle-subtitles"
              :disabled="!videoSrc"
              title="在视频上显示转写字幕"
              @click="toggleSubtitles"
            >
              字幕{{ subtitlesOn ? "开" : "关" }}
            </button>
            <button
              type="button"
              data-action="capture-video-frame"
              :disabled="!videoSrc"
              title="截取当前视频画面作为问题附图"
              @click="captureVideoFrame"
            >
              📷 截取当前帧
            </button>
            <button
              type="button"
              data-action="toggle-crop-mode"
              :class="{ on: cropMode }"
              :disabled="!videoSrc"
              title="只截黑板/投影区域：先框选再识别，公式更清楚"
              @click="toggleCropMode"
            >
              ✂ 框选板书
            </button>
            <button
              type="button"
              data-action="capture-merged-frame"
              :disabled="
                !videoSrc ||
                !lastCapture ||
                lastCapture.episodeId !== currentEpisode?.id
              "
              title="把这帧和上一帧一起送模型，补全被擦掉的步骤"
              @click="captureMergedFrame"
            >
              ⧉ 合并上一帧
            </button>
          </div>
          <p v-if="currentDubJob?.state === 'failed'" class="crop-error" role="alert">
            中文配音失败。{{ currentDubJob.detail || "请重试。" }}
          </p>
          <div v-if="videoSrc" ref="videoStageRef" class="video-stage">
            <div class="video-frame">
              <VideoPlayer
                ref="videoPlayerRef"
                :key="videoElKey"
                :src="videoSrc"
                :current-time="linkage.currentTime"
                :playing="false"
                @timeupdate="onTimeUpdate"
                @metadata="onVideoMetadata"
              />
              <div
                v-if="cropMode"
                ref="cropBoxRef"
                class="crop-overlay"
                data-role="crop-overlay"
                @pointerdown="onCropPointerDown"
                @pointermove="onCropPointerMove"
                @pointerup="onCropPointerUp"
              >
                <div v-if="cropSelection" class="crop-rect" :style="cropRectStyle" />
                <span class="crop-hint">拖动框选黑板/投影区域，松手即识别</span>
              </div>
            </div>
            <div
              v-if="subtitlesOn"
              class="subtitle-resize-handle"
              role="separator"
              aria-label="调整字幕区高度"
              aria-orientation="horizontal"
              :aria-valuenow="subtitleRowPx"
              tabindex="0"
              title="拖动调整字幕区高度；双击恢复自动"
              data-role="subtitle-resize-handle"
              @pointerdown="startSubtitleResize"
              @pointermove="moveSubtitleResize"
              @lostpointercapture="endSubtitleResize"
              @dblclick="resetSubtitleRow"
              @keydown="resizeSubtitleWithKey"
            />
            <SubtitlePanel
              :style="subtitleRowStyle"
              :lines="subtitleLines"
              :time="linkage.currentTime"
              :visible="subtitlesOn"
              @seek="seekToSubtitle"
            />
          </div>
          <div v-else class="placeholder">
            点击左侧章节开始播放视频。
          </div>
          <div v-if="currentEpisode" class="episode-label">
            {{ currentEpisode.title }}
          </div>
        </section>

        <!-- Floating restore strip, visible only when center is collapsed.
             docMode (paper/spec/textbook) has no right pane and the center
             pane is flex-filled, so the layout composable's center-collapse
             state does not apply here — rendering the strip would put a
             phantom "PDF" seam button in the middle of the page. -->
        <Divider
          v-if="!docMode"
          pane="center"
          :layout="layout"
          :container-size="layout.containerWidth.value"
        />
      </div>

      <Divider
        pane="bottom"
        :layout="layout"
        :container-size="layout.containerHeight.value"
      />
      <footer
        class="chat-wrap"
        :style="{ '--chat-bottom-height': layout.bottomHeight.value + 'px', '--chat-side-width': chatWidth + 'px' }"
      >
        <div
          v-if="chatPosition !== 'bottom' && !chatFullscreen"
          class="chat-resize-handle"
          role="separator"
          aria-label="调整课程问答区宽度"
          aria-orientation="vertical"
          :aria-valuenow="chatWidth"
          tabindex="0"
          @pointerdown="startChatResize"
          @pointermove="moveChatResize"
          @lostpointercapture="chatResize = undefined"
          @keydown="resizeChatWithKey"
        />
        <ChatPanel
          :fullscreen="chatFullscreen"
          :paper="isPaper"
          :spec="isSpec"
          :course-id="courses.active?.id"
          :course-title="courses.active?.title"
          :can-insert-note="!isDocument && !!textbookNotes?.ready"
          @insert-note="insertChatIntoNotes"
          @toggle-fullscreen="toggleChatFullscreen"
          @jump="onJumpCitation"
        >
          <template #header-actions>
            <select v-model="chatPosition" aria-label="问答区位置" title="问答区位置">
              <option value="bottom">底部</option>
              <option value="left">左侧</option>
              <option value="right">右侧</option>
            </select>
          </template>
        </ChatPanel>
      </footer>
    </div>
    </div>
    </div>

    <EpisodePicker
      v-if="pendingPicker && indexStore.index"
      :section-number="pendingPicker.sectionNumber"
      :section-title="pendingPicker.sectionTitle"
      :index="indexStore.index"
      :options="pendingPicker.options"
      @choose="onChooseLocation"
      @cancel="cancelPicker"
    />
  </div>
</template>

<style>
:root {
  --chat-bottom-height: 240px;
  --chat-side-width: 380px;
  color-scheme: light;
  --bg: #fff;
  --panel: var(--bg);
  --bg-elev: #f4f6f8;
  --bg-hover: #eef3f8;
  --bg-active: #e4effa;
  --border: #d5dce4;
  --line: var(--border);
  --hover: var(--bg-hover);
  --text: #20242a;
  --fg: var(--text);
  --fg-dim: #4a5560;
  --muted: var(--fg-dim);
  --accent: #245a90;
  /* Bold text inside chat answers; overridden per panel by the header color picker. */
  --md-strong-color: #1a6fd4;
  --accent-soft: #edf4fb;
  --on-accent: #fff;
  --warning: #80530f;
  --danger-soft: #fff0f0;
  --warning-soft: #fff5dc;
  --success: #176944;
  /* pdf.js text layer: overwritten per page with the real viewport scale. */
  --scale-factor: 1;
  --total-scale-factor: 1;
  --scale-round-x: 1px;
  --scale-round-y: 1px;
  --font-height: 1px;
  --danger: #a12636;
}
:root[data-theme="warm"],
.theme-swatch[data-theme="warm"] {
  --bg: #fbf7ef;
  --bg-elev: #f3ecde;
  --bg-hover: #eee4d3;
  --bg-active: #e8ddc8;
  --border: #d9cdb9;
  --text: #302821;
  --fg-dim: #66594a;
  --accent: #77522d;
  --accent-soft: #efe3cf;
  --warning: #81500f;
  --danger-soft: #f9e8e3;
  --warning-soft: #f6e9cd;
  --success: #286044;
  --danger: #982e35;
}
:root[data-theme="dark"],
.theme-swatch[data-theme="dark"] {
  color-scheme: dark;
  --bg: #191c21;
  --bg-elev: #232831;
  --bg-hover: #2c3440;
  --bg-active: #333e4d;
  --border: #3f4a5a;
  --text: #edf0f4;
  --fg-dim: #b4bfcc;
  --accent: #93c5fd;
  --accent-soft: #24364b;
  --on-accent: #132238;
  --warning: #ffd183;
  --danger-soft: #44272e;
  --warning-soft: #423622;
  --success: #8ee0b4;
  --danger: #ffabb2;
}
body { accent-color: var(--accent); }

/* While a pane divider is under drag the pointer sweeps across the PDF text
 * layer and the video toolbar — without this rule WebKit paints a live text
 * selection over everything the pointer passes ("like text got selected").
 * The class+!important form is the only one WebKit honours: a plain inline
 * user-select:none on <body> was measured still selecting across panes. */
html.pane-dragging,
html.pane-dragging * {
  user-select: none !important;
  -webkit-user-select: none !important;
}

* {
  box-sizing: border-box;
}
html,
body,
#app {
  margin: 0;
  height: 100%;
  background: var(--bg);
  color: var(--text);
  font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Helvetica Neue",
    sans-serif;
}
.app {
  display: flex;
  flex-direction: column;
  height: 100%;
}
.shell {
  flex: 1;
  display: flex;
  min-height: 0;
  min-width: 0;
}
.main {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
}
.titlebar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 14px;
  background: var(--panel);
  border-bottom: 1px solid var(--border);
  -webkit-app-region: drag;
}
.app-title {
  font-weight: 600;
  font-size: 14px;
}
.chapter-auto-btn {
  background: transparent;
  color: var(--fg-dim);
  border: 1px solid var(--line);
  border-radius: 999px;
  padding: 1px 10px;
  font-size: 11px;
  cursor: pointer;
}

.chapter-auto-btn:hover {
  color: var(--fg);
  border-color: var(--accent);
}

.chapter-job {
  color: var(--fg-dim);
  border: 1px solid var(--line);
  border-radius: 999px;
  padding: 1px 8px;
  font-size: 11px;
}

.badge {
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 10px;
}
.layout-readout {
  font-size: 10px;
  color: var(--muted);
  font-variant-numeric: tabular-nums;
  cursor: pointer;
  padding: 2px 8px;
  border-radius: 10px;
  background: var(--bg-elev);
  -webkit-app-region: no-drag;
}
.layout-readout:hover {
  background: var(--bg-hover);
  color: var(--text);
}
.llm-badge {
  font-size: 11px;
  font-family: ui-monospace, SFMono-Regular, "SF Mono", Menlo, monospace;
  padding: 2px 8px;
  border-radius: 10px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.llm-badge.loading {
  color: var(--muted);
  background: var(--bg-elev);
}
.llm-badge.vision-on {
  background: rgba(106, 166, 255, 0.18);
  color: var(--accent);
}
.llm-badge.vision-off {
  background: rgba(255, 160, 60, 0.16);
  color: var(--warning);
}
.llm-badge .vision-pill {
  font-size: 9px;
  padding: 1px 5px;
  border-radius: 6px;
  background: rgba(0, 0, 0, 0.25);
}
.llm-reload {
  font-size: 13px;
  cursor: pointer;
  padding: 2px 6px;
  border-radius: 6px;
  color: var(--muted);
  background: var(--bg-elev);
  -webkit-app-region: no-drag;
}
.llm-reload:hover {
  background: rgba(255, 255, 255, 0.12);
  color: var(--text);
}
/* Fullscreen Q&A: the three panes and their splitters step aside; the chat
   widget keeps its own scroll container. */
.workspace.chat-fullscreen > .panes,
.workspace.chat-fullscreen > .divider {
  display: none;
}

.library-empty {
  margin: auto;
  padding: 24px;
  color: var(--muted);
  text-align: center;
}
.workspace {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
  position: relative; /* anchor for the floating center-restore strip */
}.panes {
  position: relative;
  flex: 1;
  display: flex;
  min-height: 0;
  min-width: 0;
}
.pane {
  min-height: 0;
  min-width: 0;
  overflow: hidden;
  background: var(--panel);
}
.pane.spec-directory {
  background: var(--panel);
  color: var(--fg);
}
.pane.center {
  flex-shrink: 0;
}
.pane.right {
  display: flex;
  flex-direction: column;
  border-inline-end: 1px solid var(--line);
}
.pane.center {
  display: flex;
  flex-direction: column;
}
.pane-tabs {
  overflow-x: auto;
  scrollbar-width: none;
  display: flex;
  gap: 2px;
  padding: 4px 8px 0;
  border-bottom: 1px solid var(--line);
  background: var(--bg);
}

.pane-tabs button {
  white-space: nowrap;
  font-size: 12px;
  padding: 4px 10px;
  border: 1px solid transparent;
  border-bottom: none;
  border-radius: 6px 6px 0 0;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}

.pane-tabs button.active {
  background: var(--panel);
  border-color: var(--line);
  color: var(--fg);
}

.pane-tabs button:hover:not(.active) {
  color: var(--fg);
}

.tab-count {
  margin-left: 4px;
  font-size: 10px;
  padding: 0 5px;
  border-radius: 8px;
  background: var(--accent-soft);
  color: var(--fg);
  font-variant-numeric: tabular-nums;
}

.center-surface {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.pdf-toolbar,
.spec-toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  background: var(--panel);
  color: var(--fg);
  border-bottom: 1px solid var(--line);
  flex-shrink: 0;
  /* Wrap to a second row instead of squeezing buttons below their text
     width — CJK buttons would otherwise collapse to one character per line
     and render as vertical strips over the page. */
  flex-wrap: wrap;
  row-gap: 4px;
}
.textbook-picker,
.pdf-toolbar button,
.spec-toolbar button {
  background: var(--bg-elev);
  color: var(--fg);
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 4px 10px;
  cursor: pointer;
  font-size: 12px;
  white-space: nowrap;
  flex-shrink: 0;
}
.textbook-picker { max-width: 220px; }
.pdf-toolbar button:hover:not(:disabled),
.spec-toolbar button:hover:not(:disabled) {
  background: var(--bg-hover);
}
.pdf-toolbar button:disabled,
.spec-toolbar button:disabled {
  opacity: 0.4;
  cursor: default;
}
.pdf-toolbar button.active {
  background: var(--accent-soft);
  color: var(--accent);
}
.pdf-toolbar .toolbar-spacer,
.spec-toolbar .toolbar-spacer {
  flex: 1;
}
.pdf-toolbar .page-indicator,
.spec-toolbar .page-indicator {
  font-variant-numeric: tabular-nums;
  font-size: 13px;
  white-space: nowrap;
  flex-shrink: 0;
}
.spec-toolbar .dim {
  color: var(--fg-dim);
}
.crop-error {
  font-size: 12px;
  color: var(--danger);
}
.video-stage {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: #000;
}
/* Video keeps the whole area it can get; the subtitle panel below is a sibling,
   so it never covers the picture. */
.crop-overlay {
  position: absolute;
  inset: 0;
  cursor: crosshair;
  background: rgba(0, 0, 0, 0.18);
  touch-action: none;
}

.crop-rect {
  position: absolute;
  border: 1px dashed #6aa6ff;
  background: rgba(106, 166, 255, 0.16);
  pointer-events: none;
}

.crop-hint {
  position: absolute;
  left: 50%;
  top: 12px;
  transform: translateX(-50%);
  padding: 3px 10px;
  border-radius: 999px;
  background: rgba(0, 0, 0, 0.6);
  color: #dbe7ff;
  font-size: 12px;
  pointer-events: none;
}

.video-toolbar button.on {
  border: 1px solid #6aa6ff;
  color: var(--accent);
}

.video-frame {
  position: relative;
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  /* stretch, not center: centering leaves the player's height auto, so
     video{height:100%} falls back to the intrinsic aspect size and the
     element overflows the frame onto the subtitle row (covering the current
     line, while past rows with opacity<1 composite above the video and the
     native controls swallow the play clicks). object-fit:contain already
     centers the picture inside the element, so stretching the box is safe. */
  align-items: stretch;
  overflow: hidden;
  justify-content: center;
  background: #000;
}
.video-frame :deep(.video-player) {
  flex: 1 1 auto;
  min-height: 0;
}
.subtitle-toggle.on {
  border-color: #2563eb;
  color: var(--accent);
}
.subtitle-resize-handle {
  flex: 0 0 auto;
  height: 10px;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--panel);
  cursor: row-resize;
  touch-action: none;
  user-select: none;
}
.subtitle-resize-handle::after {
  content: "";
  width: 44px;
  height: 3px;
  border-radius: 2px;
  background: var(--border);
}
.subtitle-resize-handle:hover::after,
.subtitle-resize-handle:focus-visible::after {
  background: var(--accent);
}
.supplement-wrap {
  position: relative;
}
.supplement-pop {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 30;
  width: 340px;
  padding: 10px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  background: var(--panel, #fff);
  border: 1px solid var(--border, #ddd);
  border-radius: 10px;
  box-shadow: 0 8px 24px rgb(0 0 0 / 12%);
}
.supplement-row {
  display: flex;
  align-items: center;
  gap: 6px;
}
.supplement-link {
  flex: 1;
  min-width: 0;
  text-align: left;
  font-size: 13px;
  color: var(--fg, #4a3d2c);
  cursor: pointer;
}
.supplement-row {
  cursor: pointer;
}
.supplement-del {
  flex: none;
  opacity: 0.6;
}
.supplement-add {
  display: flex;
  gap: 6px;
  margin-top: 4px;
}
.supplement-add input {
  flex: 1;
  min-width: 0;
  font-size: 12px;
}
.supplement-add input:first-child {
  flex: 0 0 96px;
}
/* tab 行：与左侧 .pane-tabs 同款（背景、底边线、内边距一致，两区顶边对齐）。 */
.video-tabs {
  display: flex;
  gap: 2px;
  padding: 4px 8px 0;
  border-bottom: 1px solid var(--line);
  background: var(--bg);
  flex-shrink: 0;
  overflow-x: auto;
  scrollbar-width: none;
}
/* 与左侧「教材」tab 同款的静态标签：视频区永远只有这一页。 */
.video-tab {
  display: inline-flex;
  align-items: center;
  padding: 4px 10px;
  font-size: 12px;
  white-space: nowrap;
  border: 1px solid var(--line);
  border-bottom: none;
  border-radius: 6px 6px 0 0;
  background: var(--panel);
  color: var(--fg);
  margin-bottom: -1px;
}
.video-toolbar {
  flex-wrap: wrap;
  row-gap: 4px;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  background: var(--panel);
  color: var(--fg);
  border-bottom: 1px solid var(--line);
  flex-shrink: 0;
}
.video-toolbar button {
  background: var(--bg-elev);
  color: var(--fg);
  border: none;
  border-radius: 4px;
  padding: 4px 10px;
  cursor: pointer;
  font-size: 12px;
}
.video-toolbar button:disabled {
  opacity: 0.4;
  cursor: default;
}
.video-toolbar .toolbar-spacer {
  flex: 1;
}
.placeholder {
  display: flex;
  flex-direction: column;
  gap: 10px;
  align-items: center;
  justify-content: center;
  height: 100%;
  padding: 20px;
  text-align: center;
  color: var(--muted);
  font-size: 13px;
}
.placeholder .tool-btn {
  background: var(--bg-elev);
  color: var(--fg);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 6px 14px;
  font-size: 13px;
  cursor: pointer;
}
.placeholder .tool-btn:hover {
  background: var(--bg-hover);
}
.episode-label {
  padding: 6px 10px;
  font-size: 11px;
  color: var(--muted);
  border-top: 1px solid var(--border);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.chat-wrap {
  height: var(--chat-bottom-height);
  flex-shrink: 0;
  min-height: 0;
  overflow: hidden;
}
.chat-resize-handle {
  display: none;
}
@media (min-width: 900px) {
  .workspace:is(.chat-position-left, .chat-position-right):not(.chat-fullscreen) {
    flex-direction: row;
  }
  .workspace:is(.chat-position-left, .chat-position-right) > .divider {
    display: none;
  }
  .workspace:is(.chat-position-left, .chat-position-right):not(.chat-fullscreen) > .chat-wrap {
    position: relative;
    width: clamp(280px, var(--chat-side-width), 55%);
    height: auto;
  }
  .chat-position-left:not(.chat-fullscreen) > .chat-wrap {
    order: -1;
    border-inline-end: 1px solid var(--border);
  }
  .chat-position-right:not(.chat-fullscreen) > .chat-wrap {
    border-inline-start: 1px solid var(--border);
  }
}
@media (min-width: 900px) {
  .chat-resize-handle {
    display: block;
    position: absolute;
    inset-block: 0;
    inset-inline-start: 0;
    width: 7px;
    z-index: 1;
    cursor: col-resize;
    touch-action: none;
  }
  .chat-position-left .chat-resize-handle {
    inset-inline-start: auto;
    inset-inline-end: 0;
  }
  .chat-resize-handle:is(:hover, :active, :focus-visible) {
    background: var(--accent);
  }
}
.workspace.chat-fullscreen > .chat-wrap {
  height: 100%;
}
.fatal {
  padding: 10px 14px;
  background: var(--danger-soft);
  color: var(--danger);
}
</style>
