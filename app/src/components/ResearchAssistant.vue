<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, onUnmounted, ref, watch } from "vue";
import { feedbackKey, loadFeedback, saveFeedback, toggleFeedback, type FeedbackMap, type FeedbackValue } from "../lib/researchFeedback";
import {
  askResearch, cancelResearch, createNotebookLmSlideDeck, deleteAgentMemory, deleteStudioArtifact, deleteStudioTask, downloadNotebookLmStudioItem, exportStudioArtifact, getNotebookLmStudioItem, getUserPreferences, listAgentMemories, listNotebookLmNotebooks, listNotebookLmSources, listNotebookLmStudio, listStudioArtifacts, listStudioTasks, saveAgentMemory, setCandidateExtractionEnabled, setCrossSessionRecall,
  reviseStudioArtifact, setAgentMemoryPinned, setAgentMemoryState, toAssetUrl,
  loadPaperNotebooks, loadResearchHistory, onResearchProgress, openStudioArtifactPage, renameStudioArtifact, saveGeneratedImage, saveResearchNote,
  saveStudioArtifact,
  type AgentMemory, type AgentStep, type ChatImage, type Course, type NotebookLmStudioDownload, type NotebookLmStudioItem, type PaperNotebook, type ResearchConversation, type ResearchMode,
  type ResearchProgress, type ResearchRequest, type ResearchTurn, type StudioArtifact, type StudioArtifactKind, type StudioTask,
} from "../api";
import { pasteImagesInto } from "../lib/imagePaste";
import { blobToBase64 } from "../lib/diary";
import { renderMarkdown, renderMathText, stripCitationMarkers } from "../lib/renderMarkdown";
import { notebookMindMapMarkdown, remoteStudioItemMeta, remoteStudioMeta, toNotebookLmSlideDeck } from "../lib/notebookStudio";
import { buildDeckOutlinePrompt, buildDeckPrompt, buildFlashcardsPrompt, buildMindmapPrompt, buildQuizPrompt, buildReportPrompt, DEFAULT_REPORT_TEMPLATE, deriveArtifactTitle, isCompleteHtmlDocument, KIND_ICONS, KIND_LABELS, looksLikeHtmlDocument, STUDIO_CARDS, type DeckFormat, type ReportFormat } from "../lib/studio";
import DeckDialog from "./DeckDialog.vue";
import DeckOutlineDialog from "./DeckOutlineDialog.vue";
import FlashcardDialog from "./FlashcardDialog.vue";
import QuizDialog from "./QuizDialog.vue";
import MindMapDialog from "./MindMapDialog.vue";
import ModelPicker from "./ModelPicker.vue";
import NoteReader from "./NoteReader.vue";
import ReportDialog from "./ReportDialog.vue";
import SkillPicker from "./SkillPicker.vue";

const props = defineProps<{ courses: Course[]; paperGroups?: { id: string; name: string; paperIds: string[]; emoji?: string }[] }>();
const emit = defineEmits<{
  "open-source": [id: string, page?: number, section?: string];
  "open-topic": [notebookId: string];
}>();
const key = "matrixstudy.research-history.v1";
const history = ref<ResearchConversation[]>([]);
const selected = ref("");
const sourceIds = ref<string[]>([]);
const question = ref("");
/** Screenshots attached to the next question (vision models only). */
const pendingImages = ref<ChatImage[]>([]);
const imageInput = ref<HTMLInputElement | null>(null);
const busy = ref(false);
/**
 * Engine auto-routing: a topic with a complete NotebookLM binding answers
 * through NotebookLM; everything else uses the local MatrixStudy engine.
 * The selector is gone — the only manual control is the 扩展分析 override.
 */
const engineOverride = ref<"matrixstudy" | null>(null);
const engine = computed<"matrixstudy" | "notebooklm">({
  get: () => engineOverride.value ?? (bindingValid.value ? "notebooklm" : "matrixstudy"),
  set: (value: "matrixstudy" | "notebooklm") => {
    engineOverride.value = value === "notebooklm" ? null : "matrixstudy";
  },
});
const remoteNotebooks = ref<{ id: string; title: string }[]>([]);
const listing = ref(false);
const listed = ref(false);
async function refreshNotebooks() {
  if (listing.value) return;
  listing.value = true;
  try {
    remoteNotebooks.value = await listNotebookLmNotebooks();
    listed.value = true;
  } catch {
    if (!listed.value) remoteNotebooks.value = [];
  } finally {
    listing.value = false;
  }
}

function associateNotebook(id: string) {
  if (id === remoteNotebook.value) return;
  remoteNotebook.value = id;
  remoteSources.value = {};
  remoteSelected.value = [];
  remoteSourceItems.value = [];
  try {
    localStorage.setItem(bindingKey.value, JSON.stringify({
      notebookId: id, sources: {},
    }));
  } catch { /* 无法写入 localStorage 时只在当前窗口有效。 */ }
}
const remoteNotebook = ref("");
const remoteSources = ref<Record<string, string>>({});
// 独立笔记本（专题文献库 → NotebookLM 标签打开）：来源栏展示该笔记本自己的
// 远端来源，而不是本地文献库；缺省全选，可取消勾选以限定问答范围。
const remoteSourceItems = ref<{ id: string; title: string }[]>([]);
const remoteSelected = ref<string[]>([]);
const remoteSourcesLoading = ref(false);
const remoteSourcesError = ref("");
async function loadRemoteSources(id = remoteNotebook.value.trim()) {
  if (!id) return;
  remoteSourcesLoading.value = true;
  remoteSourcesError.value = "";
  try {
    const items = await listNotebookLmSources(id);
    if (id !== remoteNotebook.value.trim()) return;
    const known = new Set(items.map(item => item.id));
    const saved = remoteSelected.value.filter(sourceId => known.has(sourceId));
    remoteSourceItems.value = items;
    remoteSelected.value = saved.length ? saved : items.map(item => item.id);
  } catch (cause) {
    if (id === remoteNotebook.value.trim()) {
      remoteSourceItems.value = [];
      remoteSourcesError.value = String(cause);
    }
  } finally {
    if (id === remoteNotebook.value.trim()) remoteSourcesLoading.value = false;
  }
}
// Standalone notebook binding (topic library → NotebookLM tab): valid with
// no local sources at all — the notebook's own sources answer questions.
const standaloneBinding = computed(() => sourceIds.value.length === 0 && !!remoteNotebook.value.trim());
const bindingValid = computed(() => !!remoteNotebook.value.trim()
  && (standaloneBinding.value
    || (sourceIds.value.length > 0 && sourceIds.value.every(id => remoteSources.value[id]?.trim()))));
watch(engine, value => {
  if (value === "notebooklm" && !listed.value) void refreshNotebooks();
});
function restoreBinding() {
  remoteNotebook.value = "";
  remoteSources.value = {};
  try {
    const saved = JSON.parse(localStorage.getItem(bindingKey.value) ?? "null");
    if (saved) {
      remoteNotebook.value = saved.notebookId;
      remoteSources.value = saved.sources;
      remoteSelected.value = Array.isArray(saved.sourceIds)
        ? saved.sourceIds.filter((id: unknown) => typeof id === "string")
        : [];
    }
  } catch { /* An unreadable binding can be entered again. */ }
}
const mode = ref<ResearchMode>("general");
const skill = ref<string | null>(null);
const modeLabels: Record<ResearchMode, string> = {
  general: "普通问答",
  closeReading: "文献精读",
  compare: "跨文献比较",
  claimCheck: "结论核验",
  reproduction: "复现检查",
  researchGap: "研究缺口",
};
const minimumSources = computed(() => mode.value === "compare" ? 2 : mode.value === "closeReading" ? 1 : 0);
const error = ref("");
const storageError = ref("");
const historyReady = ref(false);
const notebookId = ref<string | null>(null);
const bindingKey = computed(() => `matrixstudy.notebooklm.${notebookId.value ?? "standalone"}`);
const artifacts = ref<StudioArtifact[]>([]);
const noteDraft = ref<{ conversationId: string; turnId: string; notebookId: string; title: string; text: string }>();
const notebookChoices = ref<{ id: string; title: string }[]>([]);
const noteBusy = ref(false);
const savedNote = ref("");
/** 面板折叠标记：缺省展开（只认显式存的 "0"）。 */
function readPanelFlag(key: string): boolean {
  try { return localStorage.getItem(key) !== "0"; } catch { return true; }
}
let pending: ResearchRequest | undefined;
const scopeNotice = ref("");
let draftVersion = 0;
const memoriesOpen = ref(false);
const memories = ref<AgentMemory[]>([]);
/** 手动新增记忆（记忆面板）：scope/title/content/kind。 */
const memoryDraft = ref({ scope: "global", title: "", content: "", kind: "learning" });
const savingMemory = ref(false);
/** NotebookLM 单次确认：把本地记忆附到本次提问（发送后复位）。 */
const attachMemoryOnce = ref(false);
const pendingMemories = computed(() => memories.value.filter(memory => memory.state === "pending"));
const activeMemories = computed(() => memories.value.filter(memory => (memory.state ?? "active") === "active"));
const pausedMemories = computed(() => memories.value.filter(memory => memory.state === "paused"));
const invalidatedMemories = computed(() => memories.value.filter(memory => memory.state === 'invalidated'));
/** pending 置顶展示：候选必须先经用户确认才会生效（§7.2）。 */
const memoryGroups = computed(() => ({ pending: pendingMemories.value, active: activeMemories.value, paused: pausedMemories.value, invalidated: invalidatedMemories.value }));
const groupLabels: Record<"pending" | "active" | "paused" | "invalidated", string> = {
  pending: "待审核",
  active: "生效中",
  paused: "已暂停",
  invalidated: "已失效",
};
const memoryFormOpen = computed(() => memoriesOpen.value && memoryTab.value === "list");
/// 手动新增作用域选项：全局 / 当前专题库 / 当前论文（召回优先级 global 高于 notebook/paper）。
const memoryScopeOptions = computed(() => {
  const options: { value: string; label: string }[] = [{ value: "global", label: "全局（所有问答生效）" }];
  if (notebookId.value) options.push({ value: `notebook:${notebookId.value}`, label: "当前专题库" });
  if (sourceIds.value.length === 1) options.push({ value: `paper:${sourceIds.value[0]}`, label: "当前论文" });
  return options;
});
const memoryTab = ref<"list" | "settings">("list");
const memoryError = ref("");
const memoryLoading = ref(false);
const stepLabels: Record<string, string> = { skill: "技能", tool: "工具", context: "上下文" };
const liveSteps = ref<AgentStep[]>([]);
const running = ref<ResearchRequest>();
let unlistenProgress: (() => void) | undefined;
const activeGroupId = ref("");
const activeGroup = computed(() => props.paperGroups?.find(({ id }) => id === activeGroupId.value));
const remoteMode = computed(() => activeGroupId.value.startsWith("notebooklm:"));
/// Knowledge-base scope for Studio: a paper library by its id, or a remote
/// NotebookLM notebook by its `notebooklm:<id>` key. Falls back to the local
/// notebook id when no group is open.
const studioScope = computed(() => activeGroupId.value || notebookId.value || "");
watch([remoteNotebook, activeGroupId], ([id, groupId]) => {
  if (!groupId.startsWith("notebooklm:")) {
    remoteSourceItems.value = [];
    return;
  }
  void loadRemoteSources(id.trim());
});
watch(() => props.paperGroups, (groups) => {
  // notebooklm:<id> sentinel groups belong to standalone NotebookLM threads,
  // not paper libraries — leave them alone.
  if (activeGroupId.value.startsWith("notebooklm:")) return;
  if (groups?.length && !groups.some(({ id }) => id === activeGroupId.value)) {
    activeGroupId.value = groups[0].id;
  }
}, { immediate: true });
/// NotebookLM model: opening a library opens its single accumulating
/// conversation directly — there is no thread picker.
function autoSelectThread(): void {
  const current = history.value.find(({ id }) => id === selected.value);
  if (current && (current.groupId ?? null) === (activeGroupId.value || null)) return;
  const thread = history.value.find(conversation =>
    (conversation.groupId ?? null) === (activeGroupId.value || null),
  );
  if (thread) switchTo(thread);
}

watch(activeGroupId, (groupId) => {
  const conversation = history.value.find(({ id }) => id === selected.value);
  if (conversation && conversation.groupId && conversation.groupId !== groupId) {
    switchTo();
  }
  autoSelectThread();
  // Scope the checklist to the open library: selections belonging to other
  // libraries must not linger invisibly (NotebookLM-style per-notebook scope).
  const group = props.paperGroups?.find(({ id }) => id === groupId);
  if (group) {
    const ids = new Set(group.paperIds);
    sourceIds.value = sourceIds.value.filter(id => ids.has(id));
  }
});
const notebooks = ref<PaperNotebook[]>([]);
const studioOpen = ref(true);
/// 侧栏「来源」和「Studio」面板可折叠；折叠状态记在 localStorage，重开应用保持。
const sourcesPanelOpen = ref(readPanelFlag("research.sourcesPanel"));
const studioPanelOpen = ref(readPanelFlag("research.studioPanel"));
function toggleSourcesPanel() {
  sourcesPanelOpen.value = !sourcesPanelOpen.value;
  try { localStorage.setItem("research.sourcesPanel", sourcesPanelOpen.value ? "1" : "0"); } catch { /* 隐私模式忽略 */ }
}
function toggleStudioPanel() {
  studioPanelOpen.value = !studioPanelOpen.value;
  try { localStorage.setItem("research.studioPanel", studioPanelOpen.value ? "1" : "0"); } catch { /* 隐私模式忽略 */ }
}
const feedback = ref<FeedbackMap>(loadFeedback());
const copiedId = ref("");
const optionsOpen = ref(true);
const showJump = ref(false);
const conversationEl = ref<HTMLElement>();
let copyTimer: number | undefined;

// ── Generated-image lightbox (same UX as ChatPanel) ───────────────────────
// Clicking a generated image in an answer opens the original full size, with
// a save action that shells to the native save dialog. The asset URL
// percent-encodes the absolute path; decoding it recovers the local file.
const lightbox = ref<{ src: string; path: string } | null>(null);
const savingImage = ref(false);
const imageTip = ref("");

function escapeAttr(v: unknown): string {
  return String(v).replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
}

/**
 * 渲染回答正文：markdown 后把 [S2 §V-C p.6] 式来源标记转成来源名角标。
 * 角标直接显示文章标题（过长省略），悬停显示节/页出处，点击直达原文；
 * 多个来源（[S1, S2]）拆成相邻的多个角标。持久化文本不变。
 */
function renderAnswer(turn: ResearchTurn): string {
  const lookup = new Map(turn.citations.map(c => [c.label, c]));
  const escapeText = (v: unknown): string =>
    String(v).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  return renderMarkdown(turn.text).replace(/\[(S\d+)([^\[\]]*)\]/g, (_full, label: string, rest: string) => {
    const labels = [label, ...Array.from(rest.matchAll(/S\d+/g)).map(m => m[0])];
    const detail = rest.trim();
    return [...new Set(labels)].map(l => {
      const c = lookup.get(l);
      const tip = c
        ? `${l} · ${c.section || detail}${c.page ? ` · 第 ${c.page} 页` : ""}`
        : `${l}${detail ? ` · ${detail}` : ""}`;
      const name = c?.title || l;
      return `<sup class="cite" data-source="${escapeAttr(c?.sourceId ?? "")}"` +
        ` data-page="${escapeAttr(c?.page ?? "")}" data-section="${escapeAttr(c?.section ?? "")}"` +
        ` title="${escapeAttr(tip)}">${escapeText(name)}</sup>`;
    }).join("");
  });
}

function onAnswerClick(e: MouseEvent) {
  const sup = (e.target as HTMLElement).closest?.("sup.cite") as HTMLElement | null;
  if (sup?.dataset.source) {
    emit("open-source", sup.dataset.source,
      sup.dataset.page ? Number(sup.dataset.page) : undefined,
      sup.dataset.section || undefined);
    return;
  }
  const target = e.target as HTMLElement;
  if (target.tagName !== "IMG") return;
  const src = target.getAttribute("src") ?? "";
  const prefix = "asset://localhost/";
  if (!src.startsWith(prefix)) return;
  try {
    lightbox.value = { src, path: decodeURIComponent(src.slice(prefix.length)) };
    imageTip.value = "";
  } catch {
    // Malformed percent-encoding: ignore the click rather than crash.
  }
}

function closeLightbox() {
  lightbox.value = null;
  imageTip.value = "";
}

async function saveOriginal() {
  if (!lightbox.value || savingImage.value) return;
  savingImage.value = true;
  imageTip.value = "";
  try {
    const dest = await saveGeneratedImage(lightbox.value.path);
    imageTip.value = `已保存：${dest}`;
  } catch (err) {
    const msg = String(err);
    imageTip.value = msg.includes("已取消") ? "已取消保存" : `保存失败：${msg}`;
  } finally {
    savingImage.value = false;
  }
}

function feedbackOf(turn: ResearchTurn): FeedbackValue | undefined {
  const conversation = active.value;
  if (!conversation) return undefined;
  return feedback.value[feedbackKey(conversation.id, turn.id)];
}

function markFeedback(turn: ResearchTurn, value: FeedbackValue) {
  const conversation = active.value;
  if (!conversation) return;
  feedback.value = toggleFeedback(feedback.value, conversation.id, turn.id, value);
  saveFeedback(feedback.value);
}

async function copyTurn(turn: ResearchTurn) {
  try {
    await navigator.clipboard.writeText(stripCitationMarkers(turn.text) || turn.question);
    copiedId.value = turn.id;
    window.clearTimeout(copyTimer);
    copyTimer = window.setTimeout(() => { copiedId.value = ""; }, 1600);
  } catch {
    // Clipboard unavailable in this webview — leave the label unchanged.
  }
}

function onConversationScroll() {
  const el = conversationEl.value;
  if (!el) return;
  showJump.value = el.scrollHeight - el.scrollTop - el.clientHeight > 240;
}

function jumpLatest() {
  lastTurn.value?.scrollIntoView({ block: "start" });
  showJump.value = false;
}

function statusOf(turn: ResearchTurn) {
  return turn.status ?? "completed";
}

async function stop() {
  if (!running.value) return;
  try {
    await cancelResearch();
  } catch (cause) {
    error.value = String(cause);
  }
}
async function toggleMemories() {
  memoriesOpen.value = !memoriesOpen.value;
  if (!memoriesOpen.value) return;
  memoryLoading.value = true;
  memoryError.value = "";
  try {
    memories.value = await listAgentMemories();
    const prefs = await getUserPreferences();
    crossSessionRecall.value = prefs.crossSessionRecall;
    candidateExtraction.value = prefs.candidateExtractionEnabled;
  } catch (cause) {
    memoryError.value = String(cause);
  } finally {
    memoryLoading.value = false;
  }
}
/// 跨会话回忆开关（默认关）：开启后其它会话的记忆可进入召回池，
/// 仍受来源授权过滤——引用未加载论文的旧记忆不会漏进来。
const crossSessionRecall = ref(false);
const recallToggling = ref(false);
async function toggleCrossSessionRecall() {
  if (recallToggling.value) return;
  recallToggling.value = true;
  const next = !crossSessionRecall.value;
  try {
    crossSessionRecall.value = (await setCrossSessionRecall(next)).crossSessionRecall;
  } catch (cause) {
    memoryError.value = String(cause);
  } finally {
    recallToggling.value = false;
  }
}
/// PR6 候选自动提取试点开关（默认关）：开启后完成的问答轮次会进入
/// 后台抽取队列；候选以 pending 状态进入「待审核」，确认后才生效。
const candidateExtraction = ref(false);
const candidateToggling = ref(false);
async function toggleCandidateExtraction() {
  if (candidateToggling.value) return;
  candidateToggling.value = true;
  const next = !candidateExtraction.value;
  try {
    candidateExtraction.value = (await setCandidateExtractionEnabled(next)).candidateExtractionEnabled;
    memories.value = await listAgentMemories();
  } catch (cause) {
    memoryError.value = String(cause);
  } finally {
    candidateToggling.value = false;
  }
}
function isPending(memory: AgentMemory): boolean {
  return memory.state === "pending";
}
/// 候选确认 → active；拒绝 → 删除（pending 不进召回，直接删最干净）。
async function confirmCandidate(memory: AgentMemory) {
  await updateMemoryState(memory, "active", "");
}
async function rejectCandidate(memory: AgentMemory) {
  await removeMemory(memory);
}
async function createMemory() {
  const draft = memoryDraft.value;
  if (!draft.scope.trim() || !draft.title.trim() || !draft.content.trim() || savingMemory.value) return;
  savingMemory.value = true;
  memoryError.value = "";
  try {
    const created = await saveAgentMemory({
      scope: draft.scope.trim(),
      title: draft.title.trim(),
      content: draft.content.trim(),
      kind: draft.kind,
    });
    memories.value = [...memories.value, created];
    memoryDraft.value = { scope: "global", title: "", content: "", kind: draft.kind };
  } catch (cause) {
    memoryError.value = `保存记忆失败：${String(cause)}`;
  } finally {
    savingMemory.value = false;
  }
}

/// 记忆生命周期：置顶、暂停/恢复、标记失效（带原因，保留纠正历史）。
const MEMORY_KIND_LABELS: Record<string, string> = {
  preference: "用户偏好", learning: "学习记录", hypothesis: "研究假设", verified: "已核实结论",
};
const invalidatingId = ref<string | null>(null);
const invalidateReason = ref("");

const originLabels: Record<string, string> = {
  user_explicit: "用户明确",
  user_correction: "用户纠正",
  quiz_result: "测验",
  model_candidate: "候选",
};

function originLabel(origin: string): string {
  return originLabels[origin] ?? origin;
}

function kindLabel(memory: AgentMemory): string {
  return MEMORY_KIND_LABELS[memory.kind ?? "learning"] ?? "学习记录";
}

function isActive(memory: AgentMemory): boolean {
  return (memory.state ?? "active") === "active";
}

function replaceMemory(updated: AgentMemory): void {
  memories.value = memories.value.map(item => (item.id === updated.id ? updated : item));
}

async function updateMemoryState(memory: AgentMemory, newState: "active" | "paused" | "invalidated", reason = "") {
  memoryError.value = "";
  try {
    replaceMemory(await setAgentMemoryState(memory.id, newState, reason));
  } catch (cause) {
    memoryError.value = `更新记忆状态失败：${String(cause)}`;
  }
}

async function togglePinned(memory: AgentMemory) {
  memoryError.value = "";
  try {
    replaceMemory(await setAgentMemoryPinned(memory.id, !(memory.pinned ?? false)));
  } catch (cause) {
    memoryError.value = `更新置顶失败：${String(cause)}`;
  }
}

function beginInvalidate(memory: AgentMemory): void {
  invalidatingId.value = memory.id;
  invalidateReason.value = "";
}

function confirmInvalidate(memory: AgentMemory): void {
  const reason = invalidateReason.value.trim() || "用户标记失效";
  invalidatingId.value = null;
  invalidateReason.value = "";
  void updateMemoryState(memory, "invalidated", reason);
}

async function removeMemory(memory: AgentMemory) {
  memoryError.value = "";
  try {
    if (await deleteAgentMemory(memory.id)) {
      memories.value = memories.value.filter(item => item.id !== memory.id);
    }
  } catch (cause) {
    memoryError.value = String(cause);
  }
}
const composer = ref<HTMLTextAreaElement>();
const lastTurn = ref<HTMLElement>();
const documents = computed(() => props.courses.filter(({ kind }) => kind === "paper" || kind === "spec"));
/// NotebookLM-style source panel: one library (paper group) open at a time.
const libraryDocs = computed(() => {
  const group = props.paperGroups?.find(({ id }) => id === activeGroupId.value);
  if (!group) return documents.value;
  const ids = new Set(group.paperIds);
  return documents.value.filter(({ id }) => ids.has(id));
});
const active = computed(() => history.value.find(({ id }) => id === selected.value));
/// 来源栏实际展示的条目：独立 NotebookLM 笔记本用远端来源，其余用本地文献。
const displaySources = computed(() => remoteMode.value
  ? remoteSourceItems.value.map(({ id, title }) => ({ id, title, kind: "remote" }))
  : libraryDocs.value);
const checkedSourceIds = computed(() => remoteMode.value ? remoteSelected.value : sourceIds.value);
const allSourcesChecked = computed(() => displaySources.value.length > 0
  && displaySources.value.every(item => checkedSourceIds.value.includes(item.id)));
const selectedSourceCount = computed(() => checkedSourceIds.value.length);

async function restoreHistory() {
  storageError.value = "";
  try {
    const legacy = JSON.parse(localStorage.getItem(key) ?? "[]");
    history.value = await loadResearchHistory(legacy);
    historyReady.value = true;
    autoSelectThread();
    if (legacy.length) localStorage.removeItem(key);
  } catch (cause) {
    storageError.value = `无法恢复研究对话：${String(cause)}`;
  }
}
async function loadNotebooks() {
  try {
    notebooks.value = await loadPaperNotebooks<PaperNotebook>();
  } catch {
    // Studio notes are best-effort; the save flow reports real errors.
  }
}
async function loadArtifacts() {
  try {
    artifacts.value = await listStudioArtifacts(studioScope.value || undefined);
  } catch {
    // Studio artifacts are best-effort; generation errors are reported.
  }
  await loadStudioTasks();
}

// ---- Studio 生成任务检查点（重启恢复） ----
const studioTasks = ref<StudioTask[]>([]);
const retryingTask = ref(false);

async function loadStudioTasks() {
  try {
    studioTasks.value = await listStudioTasks();
  } catch {
    // 检查点读取失败不阻塞主界面
  }
}

// ---- NotebookLM 端已生成的 Studio 产出物（只读镜像） ----
const remoteStudioItems = ref<NotebookLmStudioItem[]>([]);
const remoteStudioLoading = ref(false);
const remoteStudioError = ref("");
const remoteStudioNotebookUrl = ref("");
let remoteStudioToken = 0;

async function loadRemoteStudio(): Promise<void> {
  const token = ++remoteStudioToken;
  const id = remoteNotebook.value.trim();
  if (!id) {
    remoteStudioItems.value = [];
    remoteStudioNotebookUrl.value = "";
    remoteStudioError.value = "";
    remoteStudioLoading.value = false;
    return;
  }
  remoteStudioLoading.value = true;
  remoteStudioError.value = "";
  try {
    const listing = await listNotebookLmStudio(id);
    if (token !== remoteStudioToken) return;
    remoteStudioItems.value = listing.items;
    remoteStudioNotebookUrl.value = listing.notebookUrl ?? "";
  } catch (cause) {
    if (token !== remoteStudioToken) return;
    remoteStudioItems.value = [];
    remoteStudioNotebookUrl.value = "";
    remoteStudioError.value = String(cause);
  } finally {
    if (token === remoteStudioToken) remoteStudioLoading.value = false;
  }
}

const remoteStudioOpening = ref("");

interface RemoteReaderNote {
  title: string;
  meta: string;
  markdown: string;
  notebookId: string;
  kind: StudioArtifactKind | "markdown";
  artifactId?: string;
  media?: { type: "pdf" | "image" | "audio" | "video"; src: string } | null;
  label?: string;
}

function remoteReaderNote(item: NotebookLmStudioItem, download: NotebookLmStudioDownload): RemoteReaderNote {
  const metaInfo = remoteStudioMeta(item.kind);
  const meta = remoteStudioItemMeta(item);
  const base = {
    title: item.title || metaInfo.label,
    meta,
    notebookId: "",
    label: metaInfo.label,
  };
  const text = download.text ?? "";
  const asset = toAssetUrl(download.path);
  switch (download.preview) {
    case "pdf":
      return { ...base, markdown: "", kind: "markdown", media: { type: "pdf", src: asset } };
    case "image":
      return { ...base, markdown: "", kind: "markdown", media: { type: "image", src: asset } };
    case "audio":
      return { ...base, markdown: "", kind: "markdown", media: { type: "audio", src: asset } };
    case "video":
      return { ...base, markdown: "", kind: "markdown", media: { type: "video", src: asset } };
    case "mindmap":
      return { ...base, markdown: notebookMindMapMarkdown(text), kind: "mindmap" };
    case "html":
      return { ...base, markdown: text, kind: "html" };
    case "code":
      return { ...base, markdown: `\`\`\`text\n${text}\n\`\`\``, kind: "markdown" };
    case "markdown":
      if (download.kind === "flashcards") return { ...base, markdown: text, kind: "flashcards" };
      return {
        ...base,
        markdown: text,
        kind: download.kind === "interactive_report" ? "report" : "markdown",
        label: download.kind === "interactive_report" ? "交互式报告" : download.kind === "quiz" ? "测验" : base.label,
      };
    default:
      return {
        ...base,
        markdown: `该文件类型暂不支持应用内预览。\n\n本地文件：\`${download.path}\``,
        kind: "markdown",
      };
  }
}

async function openRemoteStudioItem(item: NotebookLmStudioItem): Promise<void> {
  if (remoteStudioOpening.value) return;
  const notebookId = remoteNotebook.value.trim();
  if (!notebookId) return;
  remoteStudioOpening.value = item.id;
  error.value = "";
  try {
    const download = await downloadNotebookLmStudioItem(notebookId, item.id, item.kind);
    if (remoteNotebook.value.trim() !== notebookId) return;
    studioOpen.value = true;
    readerFullscreen.value = false;
    readerNote.value = remoteReaderNote(item, download);
  } catch (cause) {
    if (remoteNotebook.value.trim() === notebookId) {
      error.value = `无法读取 NotebookLM 产出物：${String(cause)}`;
    }
  } finally {
    if (remoteStudioOpening.value === item.id) remoteStudioOpening.value = "";
  }
}

/// 远程演示文稿：提交给 NotebookLM 后轮询单项状态，完成后替换列表里的占位项。
const REMOTE_DECK_POLL_MS = 8000;
const REMOTE_DECK_MAX_POLLS = 225;
const remoteDeckBusy = ref(false);
const remoteDeckError = ref("");
let remoteDeckToken = 0;

function sleep(ms: number): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, ms));
}

/// 远端生成演示文稿要用的 NotebookLM 来源 ID：独立笔记本取来源栏勾选，
/// 绑定本地文献的专题把本地文献映射成远端来源 ID。映射缺失时返回 null。
function notebookLmDeckSources(): string[] | null {
  if (sourceIds.value.length > 0) {
    const mapped = sourceIds.value.map(id => remoteSources.value[id]?.trim() ?? "");
    if (mapped.some(id => !id)) return null;
    return mapped;
  }
  return remoteSelected.value.filter(Boolean);
}

function upsertRemoteStudioItem(item: NotebookLmStudioItem): void {
  remoteStudioItems.value = [item, ...remoteStudioItems.value.filter(existing => existing.id !== item.id)];
}

async function waitForRemoteDeck(notebookId: string, artifactId: string, token: number): Promise<void> {
  for (let attempt = 0; attempt < REMOTE_DECK_MAX_POLLS; attempt += 1) {
    if (attempt > 0) await sleep(REMOTE_DECK_POLL_MS);
    if (token !== remoteDeckToken || notebookId !== remoteNotebook.value.trim()) return;
    try {
      const item = await getNotebookLmStudioItem(notebookId, artifactId);
      if (token !== remoteDeckToken || notebookId !== remoteNotebook.value.trim()) return;
      upsertRemoteStudioItem(item);
      if (item.status === "completed") {
        remoteDeckBusy.value = false;
        actionNotice.value = `演示文稿已生成：${item.title}`;
        return;
      }
      if (item.status === "failed") {
        remoteDeckBusy.value = false;
        remoteDeckError.value = `NotebookLM 演示文稿生成失败：${item.errorReason || "未知原因"}`;
        return;
      }
    } catch (cause) {
      if (token !== remoteDeckToken || notebookId !== remoteNotebook.value.trim()) return;
      remoteDeckBusy.value = false;
      remoteDeckError.value = `读取 NotebookLM 演示文稿状态失败：${String(cause)}`;
      return;
    }
  }
  if (token !== remoteDeckToken) return;
  remoteDeckBusy.value = false;
  remoteDeckError.value = "等待 NotebookLM 生成演示文稿超时，请稍后点击「刷新」查看结果。";
}

async function confirmRemoteDeck(
  notebookId: string,
  options: Parameters<typeof toNotebookLmSlideDeck>[0],
): Promise<void> {
  const deckSources = notebookLmDeckSources();
  if (!deckSources) {
    remoteDeckError.value = "部分已选文献没有绑定 NotebookLM 来源，无法提交演示文稿。";
    return;
  }
  const token = ++remoteDeckToken;
  remoteDeckBusy.value = true;
  remoteDeckError.value = "";
  try {
    const creation = await createNotebookLmSlideDeck({
      notebookId,
      sourceIds: deckSources,
      ...toNotebookLmSlideDeck(options),
    });
    if (token !== remoteDeckToken || notebookId !== remoteNotebook.value.trim()) return;
    // 先把排队中的任务放进列表（Completed 后会被轮询结果替换）。
    upsertRemoteStudioItem({
      id: creation.artifactId,
      kind: "slide_deck",
      title: "正在生成演示文稿…",
      status: creation.status || "in_progress",
      createdAt: new Date().toISOString(),
      sourceCount: deckSources.length,
      errorReason: null,
      artifactUrl: null,
    });
    await waitForRemoteDeck(notebookId, creation.artifactId, token);
  } catch (cause) {
    if (token !== remoteDeckToken) return;
    remoteDeckBusy.value = false;
    remoteDeckError.value = `提交 NotebookLM 演示文稿失败：${String(cause)}`;
  }
}

const STUDIO_TASK_STATUS_LABELS: Record<string, string> = {
  running: "上次退出时被打断",
  failed: "上次生成失败",
};

async function retryStudioTask(task: StudioTask) {
  if (busy.value || retryingTask.value) return;
  const request: ResearchRequest = {
    conversationId: crypto.randomUUID(),
    requestId: task.id,
    notebookId: task.notebookId || null,
    question: task.question,
    sourceIds: task.sourceIds,
    mode: task.mode as ResearchMode,
    agent: true,
    studio: true,
    artifactKind: task.kind,
  };
  const version = draftVersion;
  busy.value = true;
  retryingTask.value = true;
  error.value = "";
  liveSteps.value = [];
  running.value = request;
  try {
    const conversation = await askResearch(request);
    const answerTurn = conversation.turns.find(({ id }) => id === task.id)
      ?? conversation.turns[conversation.turns.length - 1];
    if (version === draftVersion && answerTurn?.text) {
      await saveArtifact(task.kind as StudioArtifactKind, answerTurn, request, version);
    }
    await loadStudioTasks();
  } catch (cause) {
    if (version === draftVersion) error.value = String(cause);
    await loadStudioTasks();
  } finally {
    busy.value = false;
    retryingTask.value = false;
    running.value = undefined;
    liveSteps.value = [];
  }
}

async function dismissStudioTask(task: StudioTask) {
  try { await deleteStudioTask(task.id); } catch { /* 忽略失败不提示 */ }
  studioTasks.value = studioTasks.value.filter(({ id }) => id !== task.id);
}

onMounted(async () => {
  restoreBinding();
  void restoreHistory();
  void loadNotebooks();
  void loadArtifacts();
  void loadRemoteStudio();
  unlistenProgress = await onResearchProgress((progress: ResearchProgress) => {
    const current = running.value;
    if (!current || progress.conversationId !== current.conversationId || progress.requestId !== current.requestId) return;
    liveSteps.value.push(progress.step);
  });
});
onUnmounted(() => {
  remoteDeckToken += 1;
  unlistenProgress?.();
  window.clearTimeout(copyTimer);
});

function onWindowKeydown(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  if (lightbox.value) { closeLightbox(); return; }
  if (artifactInfo.value) { artifactInfo.value = null; return; }
  if (openArtifactMenu.value) { openArtifactMenu.value = null; return; }
  if (renamingId.value) cancelRename();
}
onMounted(() => window.addEventListener("keydown", onWindowKeydown));
onUnmounted(() => window.removeEventListener("keydown", onWindowKeydown));
onMounted(() => window.addEventListener("pointerdown", closeArtifactMenuOnOutside));
onUnmounted(() => window.removeEventListener("pointerdown", closeArtifactMenuOnOutside));

function switchTo(conversation?: ResearchConversation) {
  draftVersion += 1;
  pending = undefined;
  noteDraft.value = undefined;
  savedNote.value = "";
  scopeNotice.value = "";
  selected.value = conversation?.id ?? "";
  notebookId.value = conversation?.notebookId ?? null;
  restoreBinding();
  // Continue an extended-analysis thread on MatrixStudy; otherwise let the
  // binding decide (NotebookLM when complete, MatrixStudy otherwise). A turn
  // recorded with provider null ran on MatrixStudy (the local default).
  const lastProvider = conversation?.turns[conversation.turns.length - 1]?.provider;
  engineOverride.value = bindingValid.value && lastProvider !== "notebooklm" ? "matrixstudy" : null;
  sourceIds.value = [...(conversation?.sourceIds ?? [])];
  mode.value = conversation?.turns[conversation.turns.length - 1]?.mode ?? "general";
  skill.value = conversation?.turns[conversation.turns.length - 1]?.skill ?? null;
  question.value = "";
  error.value = "";
  void nextTick(() => composer.value?.focus());
}

function setSources(ids: string[], topicId?: string, initialQuestion?: string, initialMode?: ResearchMode) {
  // NotebookLM behaviour: a library owns ONE accumulating conversation.
  // Picking sources inside the open library continues that thread instead
  // of spawning a fresh one every time (fresh thread only when none exists).
  // 专题/知识库就是论文分组（同一个 id）：从知识库跳转过来时直接用 topicId
  // 定位所属库，避免按 sourceIds 反向推断命中别的分组。
  const owner = props.paperGroups?.find(group => ids.every(id => group.paperIds.includes(id)));
  const groupId = topicId ?? owner?.id;
  const ownerThread = history.value.find(conversation =>
    (conversation.groupId ?? null) === (groupId ?? null),
  );
  switchTo(ownerThread);
  notebookId.value = topicId ?? null;
  restoreBinding();
  if (topicId) activeGroupId.value = topicId;
  else if (owner) activeGroupId.value = owner.id;
  sourceIds.value = [...new Set(ids)];
  if (initialMode) mode.value = initialMode;
  if (initialQuestion?.trim()) {
    question.value = initialQuestion.trim();
    if (!initialMode) mode.value = "closeReading";
  }
  // 专题进入时自动加载 NotebookLM 笔记本：无绑定则按专题标题匹配远端笔记本。
  void autoBindTopic(groupId);
}

/// 自动加载：读取远端笔记本列表，标题与专题相同的笔记本自动关联。
/// 未登录或列表读取失败时静默，该专题留在 MatrixStudy 引擎。
async function autoBindTopic(topicId?: string | null) {
  if (!topicId || remoteNotebook.value) return;
  const topicTitle = props.paperGroups?.find(group => group.id === topicId)?.name?.trim();
  try {
    if (!listed.value && !listing.value) await refreshNotebooks();
    const match = topicTitle
      ? remoteNotebooks.value.find(item => (item.title ?? "").trim() === topicTitle)
      : undefined;
    if (match) associateNotebook(match.id);
  } catch { /* 未登录等：留在 MatrixStudy */ }
}

defineExpose({ setSources, openNotebookLmNotebook });

/**
 * Open the research assistant directly on a NotebookLM notebook chosen from
 * the topic library's NotebookLM tab — a standalone binding (no local topic
 * id), one accumulating conversation keyed by the notebook id itself.
 */
async function openNotebookLmNotebook(id: string, title?: string) {
  const ownerThread = history.value.find(conversation =>
    conversation.groupId === `notebooklm:${id}`);
  switchTo(ownerThread);
  notebookId.value = null;
  restoreBinding();
  // Sentinel group: keeps the paperGroups watcher from snapping back to the
  // first library, and keys the accumulating conversation per notebook.
  activeGroupId.value = `notebooklm:${id}`;
  sourceIds.value = [];
  associateNotebook(id);
  if (title) lastRemoteTitle.value = title;
  if (!listed.value && !listing.value) void refreshNotebooks();
  // Jumped from the library listing: engine is decided by the binding alone.
  // Runs after the pending watcher flush so a stale switchTo() cannot flip it.
  void nextTick(() => {
    engineOverride.value = null;
    void composer.value?.focus();
  });
}

const lastRemoteTitle = ref("");

async function editNote(conversation: ResearchConversation, turn: ResearchTurn) {
  noteDraft.value = undefined;
  savedNote.value = "";
  error.value = "";
  noteBusy.value = true;
  const version = draftVersion;
  try {
    const choices = await loadPaperNotebooks<{ id: string; title: string }>();
    if (version !== draftVersion) return;
    notebookChoices.value = choices;
    noteDraft.value = {
      conversationId: conversation.id,
      turnId: turn.id,
      notebookId: choices.some(({ id }) => id === conversation.notebookId)
        ? conversation.notebookId ?? "" : choices[0]?.id ?? "",
      title: turn.question,
      text: turn.text,
    };
  } catch (cause) {
    if (version === draftVersion) error.value = String(cause);
  } finally {
    noteBusy.value = false;
    void loadNotebooks();
  }
}

async function submitNote() {
  const note = noteDraft.value;
  if (!note || noteBusy.value) return;
  noteBusy.value = true;
  error.value = "";
  try {
    await saveResearchNote({ ...note });
    if (noteDraft.value === note) {
      noteDraft.value = undefined;
      savedNote.value = note.turnId;
    }
  } catch (cause) {
    if (noteDraft.value === note) error.value = String(cause);
  } finally {
    noteBusy.value = false;
    void loadNotebooks();
  }
}

function toggleSource(id: string) {
  if (remoteMode.value) {
    remoteSelected.value = remoteSelected.value.includes(id)
      ? remoteSelected.value.filter((source) => source !== id)
      : [...remoteSelected.value, id];
  } else {
    sourceIds.value = sourceIds.value.includes(id)
      ? sourceIds.value.filter((source) => source !== id)
      : [...sourceIds.value, id];
  }
  scopeNotice.value = "";
}

/// 全选 fills the scope with this library's documents (no cap: the research
/// harness searches broadly and reads selectively).
function toggleAllSources() {
  const next = allSourcesChecked.value ? [] : displaySources.value.map(({ id }) => id);
  if (remoteMode.value) remoteSelected.value = next;
  else sourceIds.value = next;
  scopeNotice.value = "";
}

function onQuestionInput() {
  const el = composer.value;
  if (el) {
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
  }
}

/** Screenshot questions need a vision-capable local engine — never NotebookLM. */
function preferLocalForImages() {
  if (engine.value === "notebooklm") engineOverride.value = "matrixstudy";
}

async function onComposerPaste(event: ClipboardEvent) {
  const before = pendingImages.value.length;
  await pasteImagesInto(event, (image) => pendingImages.value.push(image));
  if (pendingImages.value.length !== before) preferLocalForImages();
}

function addImageFiles(files: FileList | File[]) {
  for (const file of Array.from(files)) {
    if (!file.type.startsWith("image/")) continue;
    void blobToBase64(file).then((dataBase64) => {
      pendingImages.value.push({ mediaType: file.type, dataBase64 });
      preferLocalForImages();
    });
  }
}

function onImagePick(event: Event) {
  const input = event.target as HTMLInputElement;
  if (input.files?.length) addImageFiles(input.files);
  input.value = "";
}

async function send(options?: { artifact?: StudioArtifactKind; outlineStep?: boolean; prompt: string; mode: ResearchMode }) {
  const studio = Boolean(options);
  const prompt = (options?.prompt ?? question.value).trim();
  const requestMode = options?.mode ?? mode.value;
  const requiredSources = requestMode === "compare" ? 2 : requestMode === "closeReading" ? 1 : 0;
  const images = studio ? [] : pendingImages.value.slice();
  if (!prompt || busy.value || !historyReady.value || selectedSourceCount.value < requiredSources) return;
  if (engine.value === "notebooklm" && (!bindingValid.value || images.length)) return;
  const remote = engine.value === "notebooklm" ? {
    notebookId: remoteNotebook.value.trim(),
    sources: Object.fromEntries(Object.entries(remoteSources.value).map(([id, remoteId]) => [id, remoteId.trim()])),
    ...(remoteMode.value ? { sourceIds: [...remoteSelected.value] } : {}),
  } : undefined;
  const version = draftVersion;
  const scope = [...sourceIds.value];
  const chosenSkill = skill.value;
  let outgoing = studio ? undefined : pending;
  if (!outgoing || outgoing.question !== prompt || outgoing.mode !== requestMode || (outgoing.skill ?? null) !== chosenSkill || JSON.stringify(outgoing.notebooklm) !== JSON.stringify(remote) || JSON.stringify(outgoing.sourceIds) !== JSON.stringify(scope) || JSON.stringify(outgoing.images ?? []) !== JSON.stringify(images)) {
    // No thread selected yet: keep accumulating inside the open library's
    // existing conversation (NotebookLM-style one thread per notebook).
    const libraryThread = history.value.find(conversation =>
      (conversation.groupId ?? null) === (activeGroupId.value || null),
    );
    outgoing = {
      conversationId: selected.value || libraryThread?.id || crypto.randomUUID(),
      requestId: crypto.randomUUID(),
      notebookId: notebookId.value,
      question: prompt,
      ...(images.length ? { images } : {}),
      sourceIds: scope,
      mode: requestMode,
      notebooklm: remote,
      skill: chosenSkill,
      agent: true,
      ...(studio ? { studio: true, artifactKind: options?.artifact } : {}),
      groupId: activeGroupId.value || null,
      ...(remote ? { attachMemory: attachMemoryOnce.value } : {}),
    };
  }
  if (remote) attachMemoryOnce.value = false;
  const sentRequest = outgoing;
  if (!studio) pending = sentRequest;
  busy.value = true;
  error.value = "";
  liveSteps.value = [];
  running.value = sentRequest;
  try {
    const conversation = await askResearch(sentRequest);
    // Defensive: the thread lookup relies on groupId — stamp it if an older
    // backend response omitted it.
    if (!conversation.groupId) conversation.groupId = outgoing.groupId;
    if (version === draftVersion) {
      if (remote) {
        try { localStorage.setItem(bindingKey.value, JSON.stringify(remote)); } catch { /* The answer is already saved. */ }
      }
      if (!studio) {
        pending = undefined;
        selected.value = conversation.id;
        question.value = "";
        pendingImages.value = [];
        if (composer.value) composer.value.style.height = "auto";
      }
    }
    if (!studio) history.value = [conversation, ...history.value.filter(({ id }) => id !== conversation.id)];
    const answerTurn = conversation.turns.find(({ id }) => id === sentRequest.requestId)
      ?? conversation.turns[conversation.turns.length - 1];
    if (version === draftVersion && answerTurn?.text && options?.outlineStep) {
      deckOutline.value = answerTurn.text.trim();
      deckOutlineOpen.value = true;
    }
    if (options?.artifact && answerTurn?.text) {
      await saveArtifact(options.artifact, answerTurn, sentRequest, version);
    }
    if (studio) await loadStudioTasks();
    await nextTick();
    if (!studio && version === draftVersion) lastTurn.value?.scrollIntoView?.({ block: "start" });
  } catch (cause) {
    if (version === draftVersion) error.value = String(cause);
  } finally {
    busy.value = false;
    running.value = undefined;
    liveSteps.value = [];
  }
}

/// Re-runs a failed or interrupted turn with the same request id (backend replaces it).
async function retryTurn(turn: ResearchTurn) {
  const conversation = active.value;
  if (busy.value || !conversation) return;
  const request: ResearchRequest = {
    conversationId: conversation.id,
    requestId: turn.id,
    notebookId: conversation.notebookId,
    question: turn.question,
    sourceIds: turn.sourceIds ?? conversation.sourceIds,
    mode: turn.mode ?? "general",
    skill: turn.skill ?? null,
    agent: turn.agent ?? true,
    groupId: conversation.groupId ?? null,
  };
  busy.value = true;
  error.value = "";
  liveSteps.value = [];
  running.value = request;
  try {
    const updated = await askResearch(request);
    history.value = [updated, ...history.value.filter(({ id }) => id !== updated.id)];
    selected.value = updated.id;
    await nextTick();
    lastTurn.value?.scrollIntoView?.({ block: "start" });
  } catch (cause) {
    error.value = String(cause);
  } finally {
    busy.value = false;
    running.value = undefined;
    liveSteps.value = [];
  }
}

const prompts: { label: string; text: string; mode: ResearchMode }[] = [
  { label: "梳理研究方法", mode: "closeReading", text: "这项研究解决了什么问题？请梳理方法、实验依据和主要局限。" },
  { label: "核验一个结论", mode: "claimCheck", text: "文献中的主要结论分别有何直接证据？指出反例、适用条件和证据不足之处。" },
  { label: "检查复现条件", mode: "reproduction", text: "要复现这项研究，哪些数据、代码、参数和评估条件已经公开？还缺哪些信息？" },
  { label: "提出后续问题", mode: "researchGap", text: "从文献的局限与分歧出发，提出可检验的后续问题，说明所需证据和可用的对照。" },
  { label: "比较相关文献", mode: "compare", text: "比较所选文献的研究问题、方法、结果和局限，指出可以直接比较的证据。" },
];

const specOverview = { label: "概览这份规范", mode: "closeReading" as const,
  text: "请概述这份规范：适用范围、总体架构和主要功能分工是什么？" };
const availablePrompts = computed(() => {
  const id = sourceIds.value[0];
  if (sourceIds.value.length === 1 && documents.value.some(item => item.id === id && item.kind === "spec")) {
    return [specOverview, ...prompts.slice(1)];
  }
  return prompts;
});

const studioCards = STUDIO_CARDS;

const visibleArtifacts = computed(() => {
  const scope = studioScope.value;
  return scope ? artifacts.value.filter(artifact => artifact.notebookId === scope) : artifacts.value;
});

const visibleStudioTasks = computed(() => {
  const scope = studioScope.value;
  return scope ? studioTasks.value.filter(task => task.notebookId === scope) : studioTasks.value;
});

const studioNotes = computed(() => notebooks.value
  .filter(notebook => !studioScope.value || notebook.id === studioScope.value)
  .flatMap(notebook => notebook.notes.map(note => ({ notebook, note })))
  .slice(-8)
  .reverse());

/// NotebookLM-style reading view: clicking a saved note opens the note
/// itself (rendered markdown) instead of jumping to the notebook.
const readerNote = ref<RemoteReaderNote | null>(null);

function openStudioNote(notebook: { id: string; title: string; sources: string[] }, note: { title: string; text: string }): void {
  studioOpen.value = true;
  readerFullscreen.value = false;
  readerNote.value = {
    title: note.title || "未命名笔记",
    meta: `${notebook.sources.length} 个来源 · ${notebook.title}`,
    markdown: note.text,
    notebookId: notebook.id,
    kind: "markdown",
  };
}

function notebookTitleFor(id: string): string {
  return notebooks.value.find((notebook) => notebook.id === id)?.title ?? "";
}

/** Same shape as a saved note's sub-line: "N 个来源 · 专题名". The artifact
 * kind is a format, not a 专题, so it does not belong in that slot. */
function artifactMeta(artifact: StudioArtifact): string {
  const count = `${artifact.sourceIds.length} 个来源`;
  const title = notebookTitleFor(artifact.notebookId);
  return title ? `${count} · ${title}` : count;
}

function openArtifact(artifact: StudioArtifact): void {
  studioOpen.value = true;
  readerFullscreen.value = false;
  readerNote.value = {
    title: artifact.title || "未命名产出物",
    meta: artifactMeta(artifact),
    markdown: artifact.content,
    notebookId: artifact.notebookId,
    kind: artifact.kind,
    artifactId: artifact.id,
  };
}

/// AI 修订：只改写指定小节，原版保留，修订版作为新产物打开。
async function reviseReaderArtifact(payload: { instruction: string; section: string }): Promise<void> {
  const id = readerNote.value?.artifactId;
  if (!id) return;
  try {
    const revised = await reviseStudioArtifact(id, payload.instruction, payload.section || undefined);
    artifacts.value = [revised, ...artifacts.value];
    openArtifact(revised);
    actionNotice.value = "已生成修订版，原版保留。";
  } catch (cause) {
    error.value = `修订 Studio 产出失败：${String(cause)}`;
  }
}

const readerFullscreen = ref(false);
const studioReaderWidth = ref<number | null>(null);
const researchPage = ref<HTMLElement | null>(null);
const resizingStudio = ref(false);
let resizeStartX = 0;
let resizeStartWidth = 0;

function closeReader(): void {
  readerNote.value = null;
  readerFullscreen.value = false;
}

function toggleReaderFullscreen(): void {
  readerFullscreen.value = !readerFullscreen.value;
}

/// Per-artifact context menu (NotebookLM-style): rename, slideshow, export,
/// prompt & sources, open in browser, delete.
const openArtifactMenu = ref<string | null>(null);
const renamingId = ref<string | null>(null);
const renameValue = ref("");
const exportingArtifact = ref<string | null>(null);
const actionNotice = ref("");
const artifactInfo = ref<StudioArtifact | null>(null);

function toggleArtifactMenu(id: string): void {
  openArtifactMenu.value = openArtifactMenu.value === id ? null : id;
}

function closeArtifactMenuOnOutside(event: Event): void {
  if (!openArtifactMenu.value) return;
  const target = event.target as HTMLElement | null;
  if (target?.closest(".artifact-menu, [data-action='artifact-menu']")) return;
  openArtifactMenu.value = null;
}

function beginRename(artifact: StudioArtifact): void {
  openArtifactMenu.value = null;
  renamingId.value = artifact.id;
  renameValue.value = artifact.title;
}

function cancelRename(): void {
  renamingId.value = null;
  renameValue.value = "";
}

// Studio follows the open knowledge base: reload when the library/notebook
// changes, and drop any reader opened for the previous library.
watch(studioScope, () => {
  closeReader();
  openArtifactMenu.value = null;
  cancelRename();
  void loadArtifacts();
});

// NotebookLM 笔记本（独立或绑定）切换时，刷新远端生成的 Studio 产出物。
watch(remoteNotebook, () => {
  remoteDeckToken += 1;
  remoteDeckBusy.value = false;
  remoteDeckError.value = "";
  void loadRemoteStudio();
});

async function commitRename(id: string): Promise<void> {
  const title = renameValue.value.trim();
  if (!title) {
    error.value = "标题不能为空。";
    return;
  }
  try {
    const saved = await renameStudioArtifact(id, title);
    artifacts.value = artifacts.value.map((artifact) =>
      artifact.id === id ? { ...artifact, title: saved } : artifact);
    if (readerNote.value?.artifactId === id) {
      readerNote.value = { ...readerNote.value, title: saved };
    }
    renamingId.value = null;
    renameValue.value = "";
  } catch (cause) {
    error.value = `重命名 Studio 产出失败：${String(cause)}`;
  }
}

function startSlideshow(artifact: StudioArtifact): void {
  openArtifactMenu.value = null;
  openArtifact(artifact);
  readerFullscreen.value = true;
}

async function downloadArtifact(artifact: StudioArtifact, format: "pdf" | "pptx"): Promise<void> {
  openArtifactMenu.value = null;
  if (exportingArtifact.value) return;
  exportingArtifact.value = artifact.id;
  actionNotice.value = "";
  try {
    const message = await exportStudioArtifact(artifact.id, format);
    actionNotice.value = String(message);
  } catch (cause) {
    const reason = String(cause);
    if (!reason.includes("已取消保存")) error.value = `导出 Studio 产出失败：${reason}`;
  } finally {
    exportingArtifact.value = null;
  }
}

async function openArtifactInTab(artifact: StudioArtifact): Promise<void> {
  openArtifactMenu.value = null;
  try {
    await openStudioArtifactPage(artifact.id);
  } catch (cause) {
    error.value = `打开产出物页面失败：${String(cause)}`;
  }
}

function showArtifactInfo(artifact: StudioArtifact): void {
  openArtifactMenu.value = null;
  artifactInfo.value = artifact;
}

function artifactSourceTitle(id: string): string {
  return props.courses.find((course) => course.id === id)?.title ?? id;
}

function onStudioResizeMove(event: PointerEvent): void {
  if (!resizingStudio.value) return;
  const total = researchPage.value?.getBoundingClientRect().width || window.innerWidth;
  const next = Math.min(Math.max(resizeStartWidth - (event.clientX - resizeStartX), 320), total - 360);
  studioReaderWidth.value = Math.round(next);
}

function endStudioResize(): void {
  if (!resizingStudio.value) return;
  resizingStudio.value = false;
  document.body.style.cursor = "";
  window.removeEventListener("pointermove", onStudioResizeMove);
  window.removeEventListener("pointerup", endStudioResize);
  window.removeEventListener("pointercancel", endStudioResize);
  window.removeEventListener("blur", endStudioResize);
}

function startStudioResize(event: PointerEvent): void {
  if (event.button !== 0) return;
  const aside = (event.currentTarget as HTMLElement | null)?.closest(".studio");
  resizingStudio.value = true;
  resizeStartX = event.clientX;
  resizeStartWidth = aside?.getBoundingClientRect().width || 420;
  document.body.style.cursor = "col-resize";
  window.addEventListener("pointermove", onStudioResizeMove);
  window.addEventListener("pointerup", endStudioResize);
  window.addEventListener("pointercancel", endStudioResize);
  window.addEventListener("blur", endStudioResize);
  event.preventDefault();
}

onBeforeUnmount(endStudioResize);

/** A plain turn whose answer IS a self-contained HTML page (as produced by the
 * "演示文稿" Studio card) reads as raw markup in chat; show a slim launcher
 * instead so it opens in the HTML viewer. */
function isHtmlArtifactTurn(turn: ResearchTurn): boolean {
  const text = stripCitationMarkers(turn.text).trim();
  return /^<!DOCTYPE html>/i.test(text) || /^<html[\s>]/i.test(text);
}

function htmlArtifactTitle(turn: ResearchTurn): string {
  return deriveArtifactTitle("html", stripCitationMarkers(turn.text), "演示文稿");
}

function openTurnArtifact(turn: ResearchTurn): void {
  studioOpen.value = true;
  readerFullscreen.value = false;
  const content = stripCitationMarkers(turn.text).trim();
  const saved = artifacts.value.find((artifact) =>
    artifact.kind === "html" && artifact.content.trim() === content);
  if (saved) {
    openArtifact(saved);
    return;
  }
  const ownerId = notebookId.value ?? activeGroupId.value ?? "";
  const count = `${(turn.sourceIds ?? []).length} 个来源`;
  const owner = notebookTitleFor(ownerId);
  readerNote.value = {
    title: deriveArtifactTitle("html", content, "演示文稿"),
    meta: owner ? `${count} · ${owner}` : count,
    markdown: content,
    notebookId: ownerId,
    kind: "html",
  };
}

function openReaderTopic(): void {
  if (!readerNote.value?.notebookId) return;
  const notebookId = readerNote.value.notebookId;
  closeReader();
  emit("open-topic", notebookId);
}

/// Persist the isolated generation result as a Studio artifact;
/// the artifact is the NotebookLM-style output pinned in the Studio panel and
/// opened immediately so the result is visible without extra clicks.
async function saveArtifact(
  kind: StudioArtifactKind,
  turn: ResearchTurn,
  request: ResearchRequest,
  version: number,
): Promise<void> {
  const content = stripCitationMarkers(turn.text).trim();
  if (!content) return;
  if ((kind === "html" || looksLikeHtmlDocument(content)) && !isCompleteHtmlDocument(content)) {
    throw new Error("模型输出的 HTML 不完整（可能达到输出长度上限），未保存。请重试。");
  }
  let saved: StudioArtifact;
  try {
    saved = await saveStudioArtifact({
      notebookId: request.notebookId ?? request.groupId ?? "",
      kind,
      title: deriveArtifactTitle(kind, content, KIND_LABELS[kind] ?? kind),
      content,
      sourceIds: turn.sourceIds ?? request.sourceIds,
      prompt: turn.question,
    });
  } catch (cause) {
    throw new Error(`保存 Studio 产出失败：${String(cause)}`);
  }
  artifacts.value = [saved, ...artifacts.value.filter(({ id }) => id !== saved.id)];
  if (version === draftVersion) openArtifact(saved);
}

async function removeArtifact(id: string): Promise<void> {
  try {
    await deleteStudioArtifact(id);
    artifacts.value = artifacts.value.filter((artifact) => artifact.id !== id);
    if (readerNote.value?.artifactId === id) readerNote.value = null;
  } catch (cause) {
    error.value = `删除 Studio 产出失败：${String(cause)}`;
  }
}

async function removeReaderArtifact(): Promise<void> {
  const id = readerNote.value?.artifactId;
  if (id) await removeArtifact(id);
}

function choosePrompt(prompt: typeof prompts[number]) {
  mode.value = prompt.mode;
  if (!question.value.trim()) question.value = prompt.text;
  composer.value?.focus();
}

const reportDialogOpen = ref(false);
const reportFormat = ref<ReportFormat>("interactive");
const reportTemplate = ref(DEFAULT_REPORT_TEMPLATE.name);
const reportTemplateDescription = ref(DEFAULT_REPORT_TEMPLATE.description);
const mindmapDialogOpen = ref(false);
const mindmapLanguage = ref("zh");
const mindmapTopic = ref("");
const flashcardDialogOpen = ref(false);
const flashcardCount = ref("standard");
const flashcardDifficulty = ref("medium");
const flashcardImages = ref("include");
const flashcardLanguage = ref("zh");
const flashcardTopic = ref("");
const quizDialogOpen = ref(false);
const quizCount = ref("standard");
const quizDifficulty = ref("medium");
const quizImages = ref("include");
const quizTypes = ref<string[]>(["single", "multiple"]);
const quizLanguage = ref("zh");
const quizTopic = ref("");
const deckDialogOpen = ref(false);
const deckFormat = ref<DeckFormat>("detailed");
const deckLanguage = ref("zh");
const deckDuration = ref("default");
const deckDescription = ref("");
const deckOutlineFirst = ref(false);
const deckOutlineOpen = ref(false);
const deckOutline = ref("");

function generateArtifact(card: (typeof STUDIO_CARDS)[number]) {
  if (busy.value || remoteDeckBusy.value) return;
  if (card.kind === "report") {
    reportDialogOpen.value = true;
    return;
  }
  if (card.kind === "mindmap") {
    mindmapDialogOpen.value = true;
    return;
  }
  if (card.kind === "flashcards") {
    flashcardDialogOpen.value = true;
    return;
  }
  if (card.kind === "quiz") {
    quizDialogOpen.value = true;
    return;
  }
  if (card.kind === "html") {
    deckDialogOpen.value = true;
    return;
  }
  void send({ artifact: card.kind, prompt: card.text, mode: card.mode });
}

/** Confirm the deck dialog: send either the outline-first step or the full
 *  HTML deck prompt, saving the answer as an html artifact in Studio. */
function confirmDeck(): void {
  if (busy.value || remoteDeckBusy.value) return;
  const card = STUDIO_CARDS.find(item => item.kind === "html");
  if (!card) return;
  const options = {
    format: deckFormat.value,
    language: deckLanguage.value,
    duration: deckDuration.value,
    description: deckDescription.value,
  };
  deckDialogOpen.value = false;
  const remoteNotebookId = remoteNotebook.value.trim();
  if (remoteNotebookId) {
    void confirmRemoteDeck(remoteNotebookId, options);
    return;
  }
  if (deckOutlineFirst.value) {
    void send({ outlineStep: true, prompt: buildDeckOutlinePrompt(options), mode: card.mode });
    return;
  }
  void send({ artifact: "html", mode: card.mode, prompt: buildDeckPrompt(options) });
}

/** Generate the deck from the reviewed/edited outline. */
function confirmDeckOutline(): void {
  if (busy.value) return;
  const card = STUDIO_CARDS.find(item => item.kind === "html");
  if (!card) return;
  deckOutlineOpen.value = false;
  void send({ artifact: "html", mode: card.mode, prompt: buildDeckPrompt({
    format: deckFormat.value,
    language: deckLanguage.value,
    duration: deckDuration.value,
    description: deckDescription.value,
    outline: deckOutline.value,
  }) });
}

/** Confirm the report dialog: build the prompt and generate in Studio. */
function confirmReport(): void {
  if (busy.value) return;
  const card = STUDIO_CARDS.find(item => item.kind === "report");
  if (!card) return;
  reportDialogOpen.value = false;
  void send({ artifact: "report", mode: card.mode, prompt: buildReportPrompt({
    format: reportFormat.value,
    template: reportTemplate.value,
    templateDescription: reportTemplateDescription.value,
  }) });
}

/** Confirm the mind-map dialog: build the prompt and generate in Studio. */
function confirmMindmap(): void {
  if (busy.value) return;
  const card = STUDIO_CARDS.find(item => item.kind === "mindmap");
  if (!card) return;
  mindmapDialogOpen.value = false;
  void send({ artifact: "mindmap", mode: card.mode, prompt: buildMindmapPrompt(mindmapTopic.value, mindmapLanguage.value) });
}

/** Confirm the flashcards dialog: build the prompt and generate in Studio. */
function confirmFlashcards(): void {
  if (busy.value) return;
  const card = STUDIO_CARDS.find(item => item.kind === "flashcards");
  if (!card) return;
  flashcardDialogOpen.value = false;
  void send({ artifact: "flashcards", mode: card.mode, prompt: buildFlashcardsPrompt({
    count: flashcardCount.value,
    difficulty: flashcardDifficulty.value,
    images: flashcardImages.value,
    language: flashcardLanguage.value,
    topic: flashcardTopic.value,
  }) });
}

/** Confirm the quiz dialog: build the prompt and generate in Studio. */
function confirmQuiz(): void {
  if (busy.value) return;
  const card = STUDIO_CARDS.find(item => item.kind === "quiz");
  if (!card) return;
  quizDialogOpen.value = false;
  void send({ artifact: "quiz", mode: card.mode, prompt: buildQuizPrompt({
    count: quizCount.value,
    difficulty: quizDifficulty.value,
    images: quizImages.value,
    types: quizTypes.value,
    language: quizLanguage.value,
    topic: quizTopic.value,
  }) });
}

/** 点击回答下方的推荐问题：保持当前模式，直接发出追问。 */
function sendSuggestion(questionText: string) {
  if (busy.value) return;
  question.value = questionText;
  void send();
}
</script>

<template>
  <main ref="researchPage" class="research-page" :class="{ 'sources-folded': !sourcesPanelOpen, 'studio-folded': !studioPanelOpen && !readerNote, 'studio-reading': Boolean(readerNote), 'studio-resizing': resizingStudio }" :style="readerNote && studioReaderWidth ? { gridTemplateColumns: `${sourcesPanelOpen ? 'minmax(200px, 250px)' : '44px'} minmax(0, 1fr) ${studioReaderWidth}px` } : undefined" aria-labelledby="research-title">
    <aside class="history sources-panel" aria-label="来源与对话">
      <button type="button" class="panel-head" :aria-expanded="sourcesPanelOpen"
        data-role="sources-collapse" @click="toggleSourcesPanel">
        <span class="panel-title">来源</span>
        <span v-if="!sourcesPanelOpen" class="panel-hint">{{ displaySources.length }} 篇</span>
        <span class="fold-chevron" :class="{ open: sourcesPanelOpen }" aria-hidden="true">▾</span>
      </button>
      <template v-if="sourcesPanelOpen">
      <p v-if="activeGroup" class="library-name" data-role="library-name">{{ activeGroup.emoji ? `${activeGroup.emoji} ` : "" }}{{ activeGroup.name }}</p>
      <div class="sources-actions">
        <label class="source-all" data-role="source-all">
          <input type="checkbox" :checked="allSourcesChecked"
            :disabled="busy"
            @change="toggleAllSources" /> 全选
        </label>
      </div>
      <p v-if="remoteMode && remoteSourcesLoading" class="scope" data-role="remote-sources-loading">正在读取笔记本文献…</p>
      <p v-else-if="remoteMode && remoteSourcesError" class="scope" data-role="remote-sources-error">{{ remoteSourcesError }}</p>
      <ul class="source-list" data-role="source-list">
        <li v-for="item in displaySources" :key="item.id">
          <label :title="item.title">
            <input type="checkbox" :checked="checkedSourceIds.includes(item.id)"
              :data-source-check="item.id"
              :disabled="busy"
              @change="toggleSource(item.id)" />
            <span class="source-glyph" aria-hidden="true">{{ item.kind === "spec" ? "📘" : "📄" }}</span>
            <span class="source-name">{{ item.title }}</span>
          </label>
        </li>
      </ul>
      <p v-if="!displaySources.length && !(remoteMode && (remoteSourcesLoading || remoteSourcesError))" class="scope">{{ remoteMode ? "这个 NotebookLM 笔记本还没有来源。" : "这个库还没有文献。去论文页导入。" }}</p>
      </template>
    </aside>
    <section class="research-content">
      <header class="top">
        <h1 id="research-title" class="sr-only">研究助手</h1>
        <div class="top-actions">
          <button type="button" :aria-expanded="memoriesOpen" data-role="memory-toggle" @click="toggleMemories">长期记忆</button>
          <button type="button" :aria-expanded="studioOpen" data-role="studio-toggle" @click="studioOpen = !studioOpen">Studio</button>
          <ModelPicker />
        </div>
      </header>
      <div ref="conversationEl" class="conversation" @scroll.passive="onConversationScroll">
        <div v-if="busy && running && !running.studio" class="running-block thoughts" data-role="research-running">
          <p class="running-title">
            <span class="thoughts-dot pulse" aria-hidden="true" />
            思考中…
            <button type="button" data-action="research-stop" @click="stop">停止</button>
          </p>
          <ol v-if="liveSteps.length" data-role="live-steps">
            <li v-for="(step, i) in liveSteps" :key="i">
              <span class="step-kind">{{ stepLabels[step.kind] ?? step.kind }}</span>
              <code>{{ step.name }}</code>
              <span v-if="step.input" class="step-input">{{ step.input }}</span>
              <span class="step-summary">{{ step.summary }}</span>
            </li>
          </ol>
        </div>
        <div v-if="!active?.turns.length" class="intro">
          <h2>你想研究什么？</h2>
          <p>添加已导入的论文或协议，围绕文献证据提问。</p>
        </div>
        <template v-for="(turn, index) in active?.turns" :key="turn.id">
          <article :ref="el => { if (el && index === active!.turns.length - 1) lastTurn = el as HTMLElement; }">
            <p class="question" v-html="renderMathText(turn.question)" />
            <div v-if="turn.images?.length" class="turn-images" data-role="turn-images">
              <img v-for="(img, i) in turn.images" :key="i" :src="img.assetUrl ?? ''" :alt="`提问截图 ${i + 1}`" />
            </div>
            <p v-if="statusOf(turn) !== 'completed'" class="turn-status" :data-status="statusOf(turn)">
              <template v-if="statusOf(turn) === 'failed'">回答失败<span v-if="turn.error">：{{ turn.error }}</span></template>
              <template v-else-if="statusOf(turn) === 'interrupted'">已停止</template>
              <template v-else>运行中…</template>
              <button v-if="statusOf(turn) === 'failed' || statusOf(turn) === 'interrupted'" type="button"
                :disabled="busy" data-action="research-retry" @click="retryTurn(turn)">重试</button>
            </p>
            <details v-if="turn.steps?.length" class="agent-steps thoughts" data-role="agent-steps">
              <summary><span class="thoughts-dot" aria-hidden="true" />思考过程 · {{ turn.steps.length }} 步</summary>
              <ol>
                <li v-for="(step, i) in turn.steps" :key="i">
                  <span class="step-head">
                    <span class="thoughts-dot" aria-hidden="true" />
                    <span class="step-kind">{{ stepLabels[step.kind] ?? step.kind }}</span>
                    <code>{{ step.name }}</code>
                  </span>
                  <span v-if="step.input" class="step-input">{{ step.input }}</span>
                  <span class="step-summary">{{ step.summary }}</span>
                </li>
              </ol>
            </details>
            <div v-if="isHtmlArtifactTurn(turn)" class="answer artifact-answer">
              <button type="button" class="artifact-link" data-role="artifact-link" @click="openTurnArtifact(turn)">
                📊 已生成演示文稿：{{ htmlArtifactTitle(turn) }} · 点击查看
              </button>
            </div>
            <div v-else class="answer" v-html="renderAnswer(turn)" @click="onAnswerClick" />
            <div class="answer-actions">
              <button type="button" class="action-text" :disabled="noteBusy" data-action="save-note" @click="editNote(active!, turn)">
                <svg viewBox="0 0 24 24" width="15" height="15" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>
                保存到专题
              </button>
              <button type="button" class="action-icon" data-action="copy-answer"
                :aria-label="copiedId === turn.id ? '已复制' : '复制回答'" :title="copiedId === turn.id ? '已复制' : '复制回答'"
                @click="copyTurn(turn)">
                <svg v-if="copiedId === turn.id" viewBox="0 0 16 16" width="15" height="15" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 8.5l3.2 3.2L13 4.8"/></svg>
                <svg v-else viewBox="0 0 16 16" width="15" height="15" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.4"><rect x="5" y="5" width="8" height="9" rx="1.5"/><path d="M3 10.5V3.5A1.5 1.5 0 014.5 2h6" stroke-linecap="round"/></svg>
              </button>
              <button type="button" class="action-icon" data-action="feedback-up" title="有帮助" aria-label="有帮助"
                :aria-pressed="feedbackOf(turn) === 'up'" @click="markFeedback(turn, 'up')">
                <svg viewBox="0 0 16 16" width="15" height="15" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M5.5 7.5V13M5.5 7.5l2.5-4.8a1.2 1.2 0 012.2.9L9.4 6h3a1.4 1.4 0 011.4 1.7l-.8 4.2a1.8 1.8 0 01-1.8 1.4H5.5m0-6H3a.5.5 0 00-.5.5v5a.5.5 0 00.5.5h2.5"/></svg>
              </button>
              <button type="button" class="action-icon" data-action="feedback-down" title="没帮助" aria-label="没帮助"
                :aria-pressed="feedbackOf(turn) === 'down'" @click="markFeedback(turn, 'down')">
                <svg viewBox="0 0 16 16" width="15" height="15" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M10.5 8.5V3M10.5 8.5l-2.5 4.8a1.2 1.2 0 01-2.2-.9L6.6 10H3.6a1.4 1.4 0 01-1.4-1.7l.8-4.2a1.8 1.8 0 011.8-1.4h5.7m0 5.8H13a.5.5 0 00.5-.5v-5a.5.5 0 00-.5-.5h-2.5"/></svg>
              </button>
              <span v-if="savedNote === turn.id" role="status">已保存到专题</span>
            </div>
            <!-- NotebookLM 式推荐问题：回答完成后由模型推测的 3 个后续问题。 -->
            <div v-if="turn.suggestedQuestions?.length" class="suggestions" data-role="suggestions">
              <button v-for="q in turn.suggestedQuestions" :key="q" type="button" data-role="suggestion"
                @click="sendSuggestion(q)">
                <span class="q" v-html="renderMathText(q)" />
                <span class="enter" aria-hidden="true">↵</span>
              </button>
            </div>
            <form v-if="noteDraft?.turnId === turn.id" class="save-note" @submit.prevent="submitNote">
              <p v-if="!notebookChoices.length">请先在专题文献库创建专题。</p>
              <template v-else>
                <label>保存到
                  <select v-model="noteDraft.notebookId" :disabled="noteBusy" required>
                    <option v-for="item in notebookChoices" :key="item.id" :value="item.id">{{ item.title }}</option>
                  </select>
                </label>
                <label>笔记标题<input v-model="noteDraft.title" :disabled="noteBusy" required /></label>
                <label>笔记正文<textarea v-model="noteDraft.text" :disabled="noteBusy" rows="4" required /></label>
                <button :disabled="noteBusy">保存证据笔记</button>
              </template>
              <button type="button" :disabled="noteBusy" @click="noteDraft = undefined">取消</button>
            </form>
          </article>
        </template>
        <div class="jump-row">
          <button v-if="showJump" type="button" class="jump-latest" data-action="jump-latest"
            aria-label="回到最新回答" @click="jumpLatest">↓</button>
        </div>
        <p v-if="scopeNotice" class="notice" role="status">{{ scopeNotice }}</p>
        <p v-if="storageError" class="notice" role="status">
          {{ storageError }} <button v-if="!historyReady" type="button" @click="restoreHistory">重试</button>
        </p>
        <p v-if="error" class="notice" role="alert">{{ error }}</p>
        <form class="composer" @submit.prevent="send()">
          <div v-if="pendingImages.length" class="pending-images" data-role="pending-images">
            <div v-for="(img, i) in pendingImages" :key="i" class="pending-image">
              <img :src="`data:${img.mediaType};base64,${img.dataBase64}`" :alt="`截图 ${i + 1}`" />
              <button type="button" :title="`删除截图 ${i + 1}`" data-action="remove-research-image"
                @click="pendingImages.splice(i, 1)">×</button>
            </div>
            <span class="pending-images-hint">随问题发送</span>
          </div>
          <div class="composer-pill">
            <button type="button" class="tune" aria-label="研究选项" :aria-expanded="optionsOpen"
              data-action="research-options" @click="optionsOpen = !optionsOpen">⚙</button>
            <button type="button" class="tune" aria-label="添加截图" title="粘贴或选择截图"
              data-action="research-image" @click="imageInput?.click()">🖼</button>
            <input ref="imageInput" type="file" accept="image/*" multiple hidden
              data-role="research-image-input" @change="onImagePick" />
            <textarea ref="composer" v-model="question" aria-label="研究问题" maxlength="4000" rows="1"
              placeholder="提问或创作内容" @input="onQuestionInput" @paste="onComposerPaste" />
            <button class="send circle" type="submit" aria-label="发送问题"
              :disabled="busy || !historyReady || selectedSourceCount < minimumSources || (engine === 'notebooklm' && (!bindingValid || pendingImages.length > 0)) || !question.trim()">
              {{ busy ? "…" : "↑" }}
            </button>
          </div>
          <p v-if="engine === 'notebooklm' && pendingImages.length" class="notice">
            截图提问需使用 MatrixStudy 扩展分析，请点击下方按钮切换或移除截图。
          </p>
          <p v-if="selectedSourceCount < minimumSources" class="notice">此模式至少需要选择 {{ minimumSources }} 篇文献。</p>
          <label v-if="engine === 'notebooklm' && activeMemories.length" class="memory-recall-toggle" data-role="attach-memory-toggle">
            <input type="checkbox" v-model="attachMemoryOnce" />
            把本地长期记忆附到本次提问（{{ activeMemories.length }} 条可用，将发送至 NotebookLM）
          </label>
          <div v-if="optionsOpen" class="options">
            <select v-model="mode" aria-label="研究模式" :disabled="busy">
              <option v-for="(label, id) in modeLabels" :key="id" :value="id">{{ label }}</option>
            </select>
            <SkillPicker v-if="engine === 'matrixstudy'" v-model="skill" />
            <!-- 引擎自动路由：绑定完整的专题走 NotebookLM；唯一的开关是扩展分析。 -->
            <div class="engine-row" data-role="engine-row">
              <span class="engine-chip" data-role="engine-chip" :data-engine="engine">{{
                engine === "notebooklm" ? "NotebookLM" : "MatrixStudy" }}</span>
              <button v-if="engine === 'notebooklm'" type="button" class="engine-toggle"
                data-action="engine-extend" :disabled="busy"
                @click="engineOverride = 'matrixstudy'">用 MatrixStudy 扩展分析</button>
              <button v-else-if="bindingValid" type="button" class="engine-toggle"
                data-action="engine-auto" :disabled="busy"
                @click="engineOverride = null">返回 NotebookLM 分析</button>
            </div>
          </div>
        </form>
        <p class="disclaimer">研究助手可能会出错，请核查引用与原文。</p>
        <div v-if="!active?.turns.length && !busy" class="prompts">
          <button v-for="prompt in availablePrompts" :key="prompt.label" type="button"
            @click="choosePrompt(prompt)">{{ prompt.label }}</button>
        </div>
      </div>
    </section>
    <aside v-if="studioOpen" class="studio" :class="{ 'studio--reading': Boolean(readerNote) }" data-role="studio" aria-label="Studio 产出">
      <p v-if="actionNotice" class="notice" role="status" data-role="artifact-notice">{{ actionNotice }}</p>
      <div v-if="readerNote && !readerFullscreen" class="studio-resizer" data-role="studio-resizer"
        role="separator" aria-orientation="vertical" aria-label="调整 Studio 宽度"
        @pointerdown="startStudioResize"></div>
      <NoteReader v-if="readerNote" inline :fullscreen="readerFullscreen" :title="readerNote.title" :meta="readerNote.meta"
        :markdown="readerNote.markdown" :kind="readerNote.kind" :media="readerNote.media ?? null" :label="readerNote.label"
        :show-topic="Boolean(readerNote.notebookId)"
        :deletable="Boolean(readerNote.artifactId)"
        :revisable="Boolean(readerNote.artifactId) && readerNote.kind !== 'html'"
        @close="closeReader" @open-topic="openReaderTopic" @delete="removeReaderArtifact"
        @toggle-fullscreen="toggleReaderFullscreen" @revise="reviseReaderArtifact" />
      <template v-else>
      <div v-if="studioPanelOpen && visibleStudioTasks.length" class="studio-tasks" data-role="studio-tasks">
        <p v-for="task in visibleStudioTasks" :key="task.id" class="studio-task" data-role="studio-task">
          <span class="studio-task-label">{{ STUDIO_TASK_STATUS_LABELS[task.status] ?? task.status }}：{{ KIND_LABELS[task.kind as StudioArtifactKind] ?? task.kind }}</span>
          <span class="studio-task-actions">
            <button type="button" data-role="studio-task-retry" :disabled="busy" @click="retryStudioTask(task)">重试</button>
            <button type="button" data-role="studio-task-dismiss" @click="dismissStudioTask(task)">忽略</button>
          </span>
        </p>
      </div>
      <button type="button" class="panel-head" :aria-expanded="studioPanelOpen"
        data-role="studio-collapse" @click="toggleStudioPanel">
        <span class="panel-title">Studio</span>
        <span v-if="!studioPanelOpen" class="panel-hint">{{ visibleArtifacts.length + studioNotes.length + (remoteNotebook ? remoteStudioItems.length : 0) }} 项</span>
        <span class="fold-chevron" :class="{ open: studioPanelOpen }" aria-hidden="true">▾</span>
      </button>
      <template v-if="studioPanelOpen">
      <p v-if="busy && running?.studio" role="status" data-role="studio-running">
        正在生成 Studio 产出… <button type="button" data-action="studio-stop" @click="stop">停止</button>
      </p>
      <div class="studio-cards">
        <button v-for="card in studioCards" :key="card.label" type="button" data-role="studio-card"
          :title="card.text" :disabled="busy || remoteDeckBusy" @click="generateArtifact(card)">
          <span class="card-icon" aria-hidden="true">{{ card.icon }}</span>{{ card.label }}
        </button>
      </div>
      <p class="panel-title">产出物</p>
      <ul class="studio-notes" data-role="studio-artifacts">
        <li v-for="artifact in visibleArtifacts" :key="artifact.id" data-role="studio-artifact"
          :data-kind="artifact.kind">
          <form v-if="renamingId === artifact.id" class="artifact-rename" data-role="artifact-rename"
            @submit.prevent="commitRename(artifact.id)" @click.stop>
            <input v-model="renameValue" data-role="rename-input" maxlength="80"
              :aria-label="`重命名 ${artifact.title || '产出物'}`" />
            <button type="submit" data-role="rename-save">保存</button>
            <button type="button" data-action="cancel-rename" @click="cancelRename">取消</button>
          </form>
          <button v-else type="button" :title="artifact.content" @click="openArtifact(artifact)">
            <span class="artifact-icon" data-role="artifact-icon" :data-kind="artifact.kind"
              :title="KIND_LABELS[artifact.kind]" aria-hidden="true">{{ KIND_ICONS[artifact.kind] ?? "📄" }}</span>
            <span class="artifact-text">
              <strong>{{ artifact.title || "未命名产出物" }}</strong>
              <span class="scope">{{ artifactMeta(artifact) }}</span>
            </span>
          </button>
          <button v-if="renamingId !== artifact.id" type="button" class="artifact-menu-toggle"
            data-action="artifact-menu" :aria-expanded="openArtifactMenu === artifact.id"
            :aria-label="`${artifact.title || '产出物'} 更多操作`" title="更多操作"
            @click.stop="toggleArtifactMenu(artifact.id)">⋯</button>
          <div v-if="openArtifactMenu === artifact.id" class="artifact-menu" data-role="artifact-menu"
            role="menu" @click.stop>
            <button v-if="artifact.kind === 'html'" type="button" role="menuitem" data-action="start-slideshow"
              @click="startSlideshow(artifact)">▶ 开始播放幻灯片</button>
            <button type="button" role="menuitem" data-action="rename-artifact"
              @click="beginRename(artifact)">✎ 重命名</button>
            <template v-if="artifact.kind === 'html'">
              <button type="button" role="menuitem" data-action="export-pdf"
                :disabled="exportingArtifact === artifact.id" @click="downloadArtifact(artifact, 'pdf')">下载 PDF 文档 (.pdf)</button>
              <button type="button" role="menuitem" data-action="export-pptx"
                :disabled="exportingArtifact === artifact.id" @click="downloadArtifact(artifact, 'pptx')">下载 PowerPoint (.pptx)</button>
            </template>
            <button type="button" role="menuitem" data-action="artifact-info"
              @click="showArtifactInfo(artifact)">查看提示和来源</button>
            <button v-if="artifact.kind === 'html'" type="button" role="menuitem" data-action="open-artifact-tab"
              @click="openArtifactInTab(artifact)">在新标签页中打开</button>
            <button type="button" role="menuitem" data-action="delete-artifact"
              @click="removeArtifact(artifact.id)">删除</button>
          </div>
        </li>
      </ul>
      <p v-if="!visibleArtifacts.length" class="scope">还没有产出物。点击上面的卡片生成。</p>
      <template v-if="remoteNotebook">
      <div class="remote-studio-head">
        <p class="panel-title">NotebookLM 产出物</p>
        <button type="button" class="remote-studio-refresh" data-role="remote-studio-refresh"
          :disabled="remoteStudioLoading" @click="loadRemoteStudio">
          {{ remoteStudioLoading ? "读取中…" : "刷新" }}
        </button>
      </div>
      <p v-if="remoteDeckBusy" class="scope" role="status" data-role="remote-deck-status">
        正在 NotebookLM 生成演示文稿…完成后会自动显示在下面。
      </p>
      <p v-if="remoteDeckError" class="scope" role="alert" data-role="remote-deck-error">{{ remoteDeckError }}</p>
      <ul class="studio-notes" data-role="remote-studio">
        <li v-for="item in remoteStudioItems" :key="item.id" data-role="remote-studio-item"
          :data-kind="item.kind" :data-status="item.status">
          <button type="button" :title="item.title" :disabled="Boolean(remoteStudioOpening)"
            @click="openRemoteStudioItem(item)">
            <span class="artifact-icon" data-role="artifact-icon" :data-kind="item.kind"
              :title="remoteStudioMeta(item.kind).label" aria-hidden="true">{{ remoteStudioMeta(item.kind).icon }}</span>
            <span class="artifact-text">
              <strong>{{ item.title }}</strong>
              <span class="scope">{{ remoteStudioOpening === item.id ? "读取中…" : remoteStudioItemMeta(item) }}</span>
              <span v-if="item.errorReason" class="scope">{{ item.errorReason }}</span>
            </span>
          </button>
        </li>
      </ul>
      <p v-if="remoteStudioError" class="scope" role="alert" data-role="remote-studio-error">{{ remoteStudioError }}</p>
      <p v-else-if="!remoteStudioItems.length && !remoteStudioLoading" class="scope" data-role="remote-studio-empty">这个笔记本还没有生成内容。</p>
      </template>
      <p class="panel-title">已保存的笔记</p>
      <ul class="studio-notes" data-role="studio-notes">
        <li v-for="{ notebook, note } in studioNotes" :key="note.id" data-role="studio-note">
          <button type="button" :title="note.text" @click="openStudioNote(notebook, note)">
            <span class="artifact-icon" data-role="artifact-icon" data-kind="note" title="已保存的笔记"
              aria-hidden="true">📝</span>
            <span class="artifact-text">
              <strong>{{ note.title || "未命名笔记" }}</strong>
              <span class="scope">{{ notebook.sources.length }} 个来源 · {{ notebook.title }}</span>
            </span>
          </button>
        </li>
      </ul>
      <p v-if="!studioNotes.length" class="scope">还没有笔记。回答下方的「保存到专题」会出现在这里。</p>
      </template>
      </template>
    </aside>
    <!-- Generated-image lightbox: click an answer image to view the original
         full size and save it anywhere via the native dialog. -->
    <ReportDialog v-if="reportDialogOpen" v-model:format="reportFormat"
      v-model:template="reportTemplate" v-model:template-description="reportTemplateDescription"
      :busy="busy" @close="reportDialogOpen = false" @generate="confirmReport" />
    <MindMapDialog v-if="mindmapDialogOpen" v-model:language="mindmapLanguage" v-model:topic="mindmapTopic"
      :sources-label="`${sourceIds.length} 个来源`" :busy="busy"
      @close="mindmapDialogOpen = false" @generate="confirmMindmap" />
    <FlashcardDialog v-if="flashcardDialogOpen" v-model:count="flashcardCount"
      v-model:difficulty="flashcardDifficulty" v-model:images="flashcardImages"
      v-model:language="flashcardLanguage" v-model:topic="flashcardTopic"
      :sources-label="`${sourceIds.length} 个来源`" :busy="busy"
      @close="flashcardDialogOpen = false" @generate="confirmFlashcards" />
    <QuizDialog v-if="quizDialogOpen" v-model:count="quizCount"
      v-model:difficulty="quizDifficulty" v-model:images="quizImages"
      v-model:types="quizTypes" v-model:language="quizLanguage" v-model:topic="quizTopic"
      :sources-label="`${sourceIds.length} 个来源`" :busy="busy"
      @close="quizDialogOpen = false" @generate="confirmQuiz" />
    <DeckDialog v-if="deckDialogOpen" v-model:format="deckFormat" v-model:language="deckLanguage"
      v-model:duration="deckDuration" v-model:description="deckDescription" v-model:outline-first="deckOutlineFirst"
      :sources-label="`${checkedSourceIds.length} 个来源`" :busy="busy || remoteDeckBusy"
      :outline-supported="!remoteNotebook"
      @close="deckDialogOpen = false" @generate="confirmDeck" />
    <DeckOutlineDialog v-if="deckOutlineOpen" v-model:outline="deckOutline" :busy="busy"
      @close="deckOutlineOpen = false" @generate="confirmDeckOutline" />
    <div v-if="memoriesOpen" class="memory-overlay" data-role="memory-panel" role="dialog"
      aria-modal="true" aria-label="长期记忆" @click.self="memoriesOpen = false">
      <section class="memory-dialog">
        <header class="memory-dialog-head">
          <div class="memory-tabs" data-role="memory-tabs" role="tablist">
            <button type="button" :class="{ active: memoryTab === 'list' }" data-role="memory-tab-list"
              :aria-selected="memoryTab === 'list'" @click="memoryTab = 'list'">记忆</button>
            <button type="button" :class="{ active: memoryTab === 'settings' }" data-role="memory-tab-settings"
              :aria-selected="memoryTab === 'settings'" @click="memoryTab = 'settings'">设置</button>
          </div>
          <button type="button" data-action="close-memory" aria-label="关闭" @click="memoriesOpen = false">✕</button>
        </header>
        <template v-if="memoryTab === 'settings'">
          <label class="memory-recall-toggle" data-role="cross-session-toggle">
            <input type="checkbox" :checked="crossSessionRecall" :disabled="recallToggling" @change="toggleCrossSessionRecall" />
            跨会话回忆
            <span class="scope">开启后其它会话的记忆可进入召回（引用未加载论文的仍被排除）</span>
          </label>
          <label class="memory-recall-toggle" data-role="candidate-extraction-toggle">
            <input type="checkbox" :checked="candidateExtraction" :disabled="candidateToggling" @change="toggleCandidateExtraction" />
            自动提取候选
            <span class="scope">开启后系统从完成的问答里发现可能的偏好/结论，先进入「待审核」，确认后才生效</span>
          </label>
        </template>
        <template v-else>
          <p v-if="memoryLoading">读取中…</p>
          <p v-else-if="memoryError" role="alert">{{ memoryError }}</p>
          <template v-else>
          <form v-if="memoryFormOpen" class="memory-create" data-role="memory-create" @submit.prevent="createMemory">
            <select v-model="memoryDraft.scope" data-role="memory-new-scope" aria-label="记忆作用域">
              <option v-for="option in memoryScopeOptions" :key="option.value" :value="option.value">{{ option.label }}</option>
            </select>
            <input v-model="memoryDraft.title" data-role="memory-new-title" type="text" placeholder="标题" aria-label="记忆标题" />
            <textarea v-model="memoryDraft.content" data-role="memory-new-content" rows="2" placeholder="内容（不超过 1200 字）" aria-label="记忆内容" />
            <select v-model="memoryDraft.kind" data-role="memory-new-kind" aria-label="记忆类型">
              <option value="learning">学习记录</option>
              <option value="preference">偏好</option>
              <option value="hypothesis">待验证假设</option>
              <option value="verified">已核实结论</option>
            </select>
            <button type="submit" data-action="save-memory" :disabled="savingMemory">保存</button>
          </form>
          <p v-if="!memories.length" class="scope">还没有长期记忆。研究过程中让助手「记住」的笔记会出现在这里。</p>
          <template v-for="(group, key) in memoryGroups" :key="key">
            <p v-if="group.length" class="memory-group-title" :data-role="`memory-group-${key}`">{{ groupLabels[key] }}（{{ group.length }}）</p>
            <ul v-if="group.length">
              <li v-for="memory in group" :key="memory.id" data-role="memory-item"
                :class="{ 'memory-item--dim': !isPending(memory) && !isActive(memory) }">
            <div>
              <strong>{{ memory.title || "未命名记忆" }}</strong>
              <span class="scope">{{ memory.scope }}</span>
              <span data-role="memory-kind" class="memory-kind">{{ kindLabel(memory) }}</span>
              <span v-if="memory.origin" data-role="memory-origin" class="memory-kind">{{ originLabel(memory.origin) }}</span>
              <span v-if="memory.pinned" class="memory-kind">📌 置顶</span>
              <p>{{ memory.content }}</p>
              <p v-if="isPending(memory)" data-role="memory-evidence" class="scope">证据：{{ memory.evidenceQuote || "（无摘录）" }}</p>
              <p v-if="!isPending(memory) && !isActive(memory)" data-role="memory-state-reason" class="scope">
                {{ (memory.state ?? "active") === "paused" ? "已暂停" : "已失效" }}{{ memory.stateReason ? `：${memory.stateReason}` : "" }}
              </p>
              <form v-if="invalidatingId === memory.id" class="memory-invalidate" @submit.prevent="confirmInvalidate(memory)">
                <input v-model="invalidateReason" data-role="memory-invalidate-reason" type="text"
                  placeholder="失效原因（如：结论被新论文推翻）" aria-label="失效原因" />
                <button type="submit" data-action="confirm-invalidate">确认失效</button>
              </form>
            </div>
            <div class="memory-actions">
              <template v-if="isPending(memory)">
                <button type="button" data-action="confirm-candidate" @click="confirmCandidate(memory)">确认</button>
                <button type="button" data-action="reject-candidate" @click="rejectCandidate(memory)">拒绝</button>
              </template>
              <template v-else-if="isActive(memory)">
                <button type="button" data-action="pause-memory" @click="updateMemoryState(memory, 'paused')">暂停</button>
                <button type="button" data-action="invalidate-memory" @click="beginInvalidate(memory)">标记失效</button>
                <button type="button" data-action="pin-memory" @click="togglePinned(memory)">{{ memory.pinned ? "取消置顶" : "置顶" }}</button>
              </template>
              <button v-else-if="(memory.state ?? 'active') === 'paused'" type="button"
                data-action="resume-memory" @click="updateMemoryState(memory, 'active')">恢复</button>
              <button type="button" data-action="delete-memory" @click="removeMemory(memory)">删除</button>
            </div>
          </li>
            </ul>
          </template>
          </template>
        </template>
      </section>
    </div>
    <div v-if="artifactInfo" class="artifact-info-overlay" data-role="artifact-info" role="dialog"
      aria-modal="true" aria-label="查看提示和来源" @click.self="artifactInfo = null">
      <section class="artifact-info-panel">
        <header class="artifact-info-head">
          <h2>查看提示和来源</h2>
          <button type="button" data-action="close-info" aria-label="关闭" @click="artifactInfo = null">✕</button>
        </header>
        <h3>{{ artifactInfo.title || "未命名产出物" }}</h3>
        <p class="panel-title">提示词</p>
        <p class="artifact-info-prompt" data-role="artifact-prompt">{{ artifactInfo.prompt || "（这条产出物没有记录提示词）" }}</p>
        <p class="panel-title">来源（{{ artifactInfo.sourceIds.length }}）</p>
        <ul v-if="artifactInfo.sourceIds.length" class="artifact-info-sources" data-role="artifact-sources">
          <li v-for="sourceId in artifactInfo.sourceIds" :key="sourceId">{{ artifactSourceTitle(sourceId) }}</li>
        </ul>
        <p v-else class="scope">没有记录来源。</p>
      </section>
    </div>
    <div v-if="lightbox" class="img-lightbox" data-role="img-lightbox" @click.self="closeLightbox">
      <img :src="lightbox.src" alt="生成图片原图" />
      <div class="lightbox-bar">
        <button type="button" data-action="save-original" :disabled="savingImage" @click="saveOriginal">
          {{ savingImage ? "保存中…" : "保存原图" }}
        </button>
        <button type="button" data-action="close-lightbox" @click="closeLightbox">关闭</button>
        <span v-if="imageTip" class="save-tip" data-role="save-tip">{{ imageTip }}</span>
      </div>
    </div>
  </main>
</template>

<style scoped>
.research-page { display: grid; grid-template-columns: minmax(200px, 250px) minmax(0, 1fr) minmax(215px, 265px); flex: 1; min-width: 0; min-height: 0; background: var(--panel); color: var(--fg); transition: grid-template-columns 0.18s ease; }
/* 折叠侧栏时收起整列，把空间让给中间对话区：只剩一条 44px 窄轨放展开箭头。 */
.research-page.sources-folded { grid-template-columns: 44px minmax(0, 1fr) minmax(215px, 265px); }
.research-page.studio-folded { grid-template-columns: minmax(200px, 250px) minmax(0, 1fr) 44px; }
.research-page.sources-folded.studio-folded { grid-template-columns: 44px minmax(0, 1fr) 44px; }
/* Studio 打开内容时就地展开这一列，而不是另开弹层（参考 NotebookLM）。
   宽度可拖拽（--studio-read-width 由拖动写入）。 */
.research-page.studio-reading { grid-template-columns: minmax(200px, 250px) minmax(0, 1fr) minmax(420px, 46vw); }
.research-page.sources-folded.studio-reading { grid-template-columns: 44px minmax(0, 1fr) minmax(420px, 46vw); }
.research-page.studio-resizing { transition: none; }
.sources-folded .history, .studio-folded .studio { padding: 12px 4px; }
.sources-folded .panel-head .panel-title, .sources-folded .panel-head .panel-hint,
.studio-folded .panel-head .panel-title, .studio-folded .panel-head .panel-hint { display: none; }
.sources-folded .panel-head, .studio-folded .panel-head { justify-content: center; }
.sources-folded .fold-chevron, .studio-folded .fold-chevron { margin-left: 0; }
.history { padding: 18px 12px; overflow: auto; background: var(--panel); border-right: 1px solid var(--line); display: flex; flex-direction: column; }
.panel-title { font-size: 12px; font-weight: 600; color: var(--fg-dim); margin: 4px 0 8px; text-transform: none; }
.panel-head { display: flex; align-items: center; gap: 6px; width: 100%; background: none; border: none; padding: 4px 0; margin: 0 0 4px; cursor: pointer; text-align: left; color: inherit; }
.panel-head .panel-title { margin: 0; }
.panel-head:hover .panel-title { color: var(--fg); }
.panel-hint { font-size: 11px; color: var(--fg-dim); opacity: 0.8; }
.fold-chevron { margin-left: auto; font-size: 10px; color: var(--fg-dim); transition: transform 0.15s ease; transform: rotate(-90deg); }
.fold-chevron.open { transform: rotate(0deg); }
.library-name { margin: 0 0 8px; font-size: 13px; font-weight: 600; color: var(--fg-dim); }
.sources-actions { display: flex; gap: 8px; align-items: center; justify-content: space-between; margin-bottom: 8px; }
.sources-actions button { flex: 1; }
.source-all { display: flex; gap: 4px; align-items: center; font-size: 13px; color: var(--fg-dim); white-space: nowrap; }
.source-list { list-style: none; margin: 0 0 14px; padding: 0; display: flex; flex-direction: column; gap: 2px; flex: 1; min-height: 120px; overflow: auto; }
.source-list label { display: flex; gap: 6px; align-items: center; padding: 5px 6px; border-radius: 8px; cursor: pointer; font-size: 13px; }
.source-list label:hover { background: var(--bg-elev); }
.source-glyph { flex: none; }
.source-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.history nav { display: grid; gap: 6px; margin-top: 16px; }
.history nav button { text-align: left; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.history nav [aria-current], .new { background: var(--accent-soft); border-color: var(--line); font-weight: 600; }
.research-content { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
.top { display: flex; justify-content: space-between; align-items: center; padding: 12px 22px; border-bottom: 1px solid var(--line); gap: 12px; }
.sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
.top-actions { display: flex; align-items: center; gap: 8px; }
.memory-overlay { position: fixed; inset: 0; z-index: 60; display: grid; place-items: center; padding: 24px; background: rgba(15, 20, 30, 0.35); }
.memory-dialog { width: min(680px, 100%); max-height: 78vh; overflow: auto; padding: 18px 22px 20px; border-radius: 16px; background: var(--panel); box-shadow: 0 18px 50px rgba(0, 0, 0, 0.25); }
.memory-dialog-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 12px; }
.memory-dialog-head > button { border: 0; background: transparent; font-size: 16px; cursor: pointer; color: var(--fg-dim); }
.memory-tabs { display: flex; gap: 4px; margin-bottom: 10px; }
.memory-tabs button { padding: 3px 14px; font-size: 12px; border: 1px solid var(--line); border-radius: 999px; background: transparent; color: var(--fg-dim); cursor: pointer; }
.memory-tabs button.active { background: var(--bg-elev); color: var(--text); font-weight: 600; }
.memory-recall-toggle { display: flex; align-items: center; gap: 6px; margin-bottom: 10px; font-size: 12px; }
.memory-dialog ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 10px; }
.memory-dialog li { display: flex; justify-content: space-between; gap: 12px; align-items: flex-start; }
.memory-dialog li.memory-item--dim { opacity: 0.6; }
.memory-kind { display: inline-block; margin-left: 8px; padding: 0 6px; border-radius: 8px; font-size: 11px; background: var(--bg-elev); }
.memory-actions { display: flex; flex-direction: row; flex-wrap: wrap; justify-content: flex-end; gap: 4px; align-items: center; }
.memory-invalidate { display: flex; gap: 6px; margin-top: 6px; }
.memory-invalidate input { flex: 1; min-width: 0; }
.memory-dialog p { margin: 4px 0 0; white-space: pre-wrap; }
h1 { margin: 0; font-size: 18px; }
.conversation { flex: 1; min-height: 0; overflow: auto; padding: 20px clamp(14px, 5vw, 60px) 32px; }
.conversation > * { width: min(100%, 1040px); margin-inline: auto; box-sizing: border-box; }
.intro { padding-top: clamp(22px, 10vh, 85px); margin-bottom: 24px; }
h2 { font-size: clamp(26px, 4vw, 40px); margin: 0 0 10px; }
.intro p, .notice { color: var(--fg-dim); }
.studio-tasks { display: grid; gap: 6px; margin: 0 0 10px; }
.studio-task { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin: 0; padding: 7px 12px; border: 1px solid var(--line); border-radius: 10px; font-size: 13px; }
.studio-task-actions { display: flex; gap: 6px; flex-shrink: 0; }
.studio-task-actions button { border: 1px solid var(--line); border-radius: 8px; background: var(--bg-elev); padding: 3px 10px; font-size: 12px; }
.composer { border: 1px solid var(--line); border-radius: 24px; padding: 6px 10px; width: min(100%, 1040px); margin-inline: auto; box-sizing: border-box; }
.composer-pill { display: flex; align-items: flex-end; gap: 8px; }
.composer-pill textarea { flex: 1; min-height: 36px; max-height: 160px; padding: 8px 4px; resize: none; border: 0; background: transparent; }
.tune { border: 0; background: transparent; font-size: 16px; padding: 6px; color: var(--fg-dim); }
.tune[aria-expanded="true"] { color: var(--accent); }
.chip { border-radius: 999px; background: var(--bg-elev); white-space: nowrap; }
.send.circle { border-radius: 999px; width: 36px; height: 36px; min-width: 36px; padding: 0; font-size: 16px; }
.options { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin-top: 8px; padding-top: 8px; border-top: 1px solid var(--line); }
.engine-row { display: flex; gap: 8px; align-items: center; }
.engine-chip { padding: 3px 10px; border: 1px solid var(--line); border-radius: 999px; color: var(--fg-dim); font-size: 12px; white-space: nowrap; }
.engine-chip[data-engine="notebooklm"] { border-color: var(--accent); color: var(--accent); }
.engine-toggle { border: 0; background: none; padding: 3px 4px; color: var(--accent); font-size: 12px; cursor: pointer; }
.engine-toggle:disabled { cursor: default; opacity: .6; }
.disclaimer { text-align: center; color: var(--fg-dim); font-size: 12px; margin-top: 10px; }
textarea, button, input, select { font: inherit; color: inherit; }
textarea { display: block; box-sizing: border-box; width: 100%; padding: 8px; border: 0; resize: vertical; background: var(--panel); }
button { cursor: pointer; background: var(--panel); border: 1px solid var(--line); padding: 6px 10px; border-radius: 7px; }
select { padding: 6px 8px; border: 1px solid var(--line); border-radius: 7px; background: var(--panel); }
button:disabled { opacity: .55; cursor: default; }
button:focus-visible, textarea:focus-visible, input:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
.actions, .sources, .prompts { display: flex; gap: 8px; flex-wrap: wrap; }
.actions { align-items: center; margin-top: 8px; }
.scope { color: var(--fg-dim); font-size: 13px; margin-right: auto; }
.send { background: var(--accent); color: var(--on-accent); border-color: var(--accent); }
.prompts { margin-top: 14px; }
.prompts button { flex: 1; text-align: left; padding: 12px; }
article { margin-bottom: 24px; overflow-wrap: anywhere; }
/* 对话只保留「问题 + 思考过程 + 回答 + 操作」：问题靠右成气泡，样式对齐 DSH。 */
.turn-images { display: flex; flex-wrap: wrap; gap: 6px; justify-content: flex-end; margin: 0 0 10px; }
.turn-images img { max-width: 220px; max-height: 140px; border-radius: 8px; border: 1px solid var(--line); }
.pending-images { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 4px 0 8px; }
.pending-image { position: relative; width: 56px; height: 56px; border: 1px solid var(--line); border-radius: 6px; overflow: hidden; background: var(--bg-elev); }
.pending-image img { width: 100%; height: 100%; object-fit: contain; }
.pending-image button { position: absolute; top: 1px; right: 1px; width: 18px; height: 18px; border-radius: 9px; border: 0; background: rgba(0, 0, 0, .7); color: #fff; font-size: 13px; line-height: 1; padding: 0; }
.pending-images-hint { font-size: 11px; color: var(--fg-dim); }
.question {
  width: fit-content; max-width: min(78%, 720px); margin: 0 0 10px auto;
  padding: 10px 16px; background: var(--bg-elev); border-radius: 18px;
  white-space: pre-wrap; font-size: 15px; line-height: 1.7;
}
.answer-actions { display: flex; gap: 2px; align-items: center; margin-top: 10px; }
.answer-actions button { border: 0; background: transparent; padding: 4px 6px; color: var(--fg-dim); font-size: 13px; border-radius: 6px; display: inline-flex; align-items: center; gap: 5px; }
.answer-actions button:hover { color: var(--fg); background: var(--bg-hover); }
.answer-actions button[aria-pressed="true"] { color: var(--accent); }
.answer-actions .action-icon { padding: 5px; }
.thoughts summary { display: flex; align-items: center; gap: 8px; cursor: pointer; color: var(--fg); font-size: 14px; font-weight: 550; list-style: none; }
.thoughts summary::-webkit-details-marker { display: none; }
.thoughts summary::after { content: "▾"; margin-left: 2px; font-size: 12px; color: var(--fg-dim); transition: transform .15s ease; transform: rotate(-90deg); }
.thoughts[open] > summary::after { transform: none; }
.thoughts-dot { width: 8px; height: 8px; border-radius: 50%; background: var(--fg-dim); display: inline-block; flex: none; }
.thoughts-dot.pulse { background: var(--accent); animation: thoughts-pulse 1.2s ease-in-out infinite; }
@keyframes thoughts-pulse { 0%, 100% { opacity: .35; } 50% { opacity: 1; } }
.jump-row { position: sticky; bottom: 10px; display: flex; justify-content: center; pointer-events: none; height: 0; }
.jump-latest { pointer-events: auto; border-radius: 999px; width: 34px; height: 34px; box-shadow: 0 2px 8px rgba(0, 0, 0, 0.18); }
.save-note { display: grid; gap: 8px; padding: 12px; margin-top: 8px; border: 1px solid var(--line); }
.save-note label { display: grid; gap: 4px; }
.save-note textarea { border: 1px solid var(--line); }
/* Answer typography: editorial layout tuned for long research answers. */
/* 阅读排版：正文 15.5px/1.85，1040px 行宽约 65 个汉字，长文不累眼。 */
.answer { font-size: 15.5px; line-height: 1.85; overflow: auto; overflow-wrap: break-word; }
.answer :deep(:first-child) { margin-top: 0; }
.answer :deep(p) { margin: 0 0 14px; }
.answer :deep(h1), .answer :deep(h2), .answer :deep(h3), .answer :deep(h4) { line-height: 1.4; margin: 26px 0 12px; font-weight: 650; }
.answer :deep(h1) { font-size: 20px; }
.answer :deep(h2) { font-size: 17px; padding-left: 10px; border-left: 3px solid var(--accent); }
.answer :deep(h3) { font-size: 15.5px; }
.answer :deep(h4) { font-size: 14.5px; color: var(--fg-dim); }
.answer :deep(ul), .answer :deep(ol) { margin: 0 0 14px; padding-left: 1.6em; }
.answer :deep(li) { margin: 6px 0; }
.answer :deep(li::marker) { color: var(--fg-dim); }
.answer :deep(ul ul), .answer :deep(ol ol), .answer :deep(ul ol), .answer :deep(ol ul) { margin: 4px 0; }
.answer :deep(strong) { font-weight: 650; color: var(--md-strong-color, #1a6fd4); }
.answer :deep(a) { color: var(--accent); }
.answer :deep(blockquote) { margin: 0 0 16px; padding: 10px 16px; border-left: 3px solid var(--line); background: var(--bg-elev); border-radius: 0 8px 8px 0; color: var(--fg-dim); }
.answer :deep(blockquote p:last-child) { margin-bottom: 0; }
.answer :deep(code) { font-family: ui-monospace, SFMono-Regular, "SF Mono", Menlo, monospace; font-size: 0.92em; background: var(--bg-elev); border: 1px solid var(--line); padding: 1px 5px; border-radius: 5px; }
.answer :deep(pre) { background: var(--bg-elev); border: 1px solid var(--line); border-radius: 10px; padding: 12px 14px; overflow-x: auto; margin: 0 0 14px; line-height: 1.6; }
.answer :deep(pre code) { background: transparent; border: 0; padding: 0; font-size: 13px; }
.answer :deep(hr) { border: 0; border-top: 1px solid var(--line); margin: 20px 0; }
.answer :deep(table) { border-collapse: collapse; width: 100%; margin: 0 0 16px; font-size: 13.5px; }
.answer :deep(th), .answer :deep(td) { border: 1px solid var(--line); padding: 8px 11px; text-align: left; vertical-align: top; line-height: 1.6; }
.answer :deep(th) { background: var(--bg-elev); font-weight: 600; }
.answer :deep(tr:nth-child(even) td) { background: color-mix(in srgb, var(--bg-elev) 45%, transparent); }
.answer :deep(.katex) { font-size: 0.98em; }
.answer :deep(.katex-display) { margin: 10px 0 14px; overflow-x: auto; overflow-y: hidden; }
.answer :deep(sup.cite) { display: inline-block; vertical-align: super; max-width: 240px; overflow: hidden; text-overflow: ellipsis; font-size: 11.5px; line-height: 1.6; color: var(--accent); background: var(--accent-soft); border-radius: 999px; padding: 1px 7px; margin: 0 3px; font-weight: 600; cursor: pointer; user-select: none; white-space: nowrap; }
.answer :deep(sup.cite + sup.cite) { margin-left: 4px; }
.answer :deep(sup.cite:hover) { text-decoration: underline; }
/* Generated images print at natural width (2K renders are 2000px+); scale to
   the answer column so the whole diagram stays visible. */
.answer :deep(img) {
  display: block;
  max-width: 100%;
  max-height: 64vh;
  width: auto;
  height: auto;
  margin: 10px auto;
  border-radius: 8px;
  border: 1px solid var(--line);
  object-fit: contain;
}
.citation { padding: 7px 10px; margin-top: 6px; border: 1px solid var(--line); border-radius: 7px; }
.citation summary { cursor: pointer; }
blockquote { margin: 10px 0; white-space: pre-wrap; }
@media (max-width: 1180px) {
  .research-page { grid-template-columns: minmax(200px, 250px) minmax(0, 1fr); }
  .studio { position: fixed; top: 0; right: 0; bottom: 0; width: min(300px, 86vw); z-index: 40; box-shadow: -8px 0 24px rgba(0, 0, 0, 0.2); }
  .studio--reading { width: min(560px, 94vw); }
}
@media (max-width: 620px) {
  .research-page { grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr); }
  .history { max-height: 22vh; border-right: 0; border-bottom: 1px solid var(--line); }
  .source-list { flex: none; max-height: 14vh; }
}
.turn-status { font-size: 12px; display: flex; gap: 10px; align-items: center; color: var(--fg-dim); }
.turn-status[data-status="failed"] { color: #b3261e; }
.turn-status button { font-size: 12px; }
.artifact-answer { margin-bottom: 10px; }
.artifact-link {
  display: inline-flex; align-items: center; gap: 6px;
  padding: 9px 14px; border-radius: 10px; border: 1px solid #c7d4e8;
  background: #f6f9ff; color: #1f4f9a; font-size: 13px; cursor: pointer;
  text-align: left;
}
.artifact-link:hover { border-color: #1f6feb; }
.running-block { margin-bottom: 12px; }
.running-title { display: flex; gap: 10px; align-items: center; font-size: 13px; margin: 0; color: var(--fg-dim); }
.running-block ol { margin: 8px 0 0; padding-left: 18px; display: grid; gap: 4px; font-size: 12px; color: var(--fg-dim); }
.running-block code { color: var(--fg); }
.agent-steps { margin: 2px 0 12px; }
.agent-steps ol { margin: 10px 0 0 3px; padding-left: 22px; list-style: none; display: grid; gap: 12px; border-left: 1px solid var(--line); }
.agent-steps li { font-size: 13px; color: var(--fg-dim); line-height: 1.6; }
.agent-steps .step-head { display: flex; align-items: center; gap: 6px; color: var(--fg); font-weight: 550; }
.agent-steps code { color: var(--fg); }
.agent-steps .step-input { display: block; color: var(--fg-dim); }
.agent-steps .step-summary { display: block; color: var(--fg-dim); }
.step-kind { display: inline-block; min-width: 26px; margin-right: 4px; color: var(--accent, #7c6ee6); }
.step-input { margin: 0 4px; }
.step-summary { display: block; }
.studio { padding: 18px 12px; overflow: auto; background: var(--panel); border-left: 1px solid var(--line); }
.studio--reading { padding: 0; overflow: hidden; display: flex; flex-direction: column; position: relative; }
.studio-resizer {
  position: absolute; top: 0; left: -3px; width: 8px; height: 100%;
  cursor: col-resize; z-index: 5; touch-action: none;
}
.studio-resizer:hover, .studio-resizer:active { background: var(--accent-soft); }
.studio-cards { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-bottom: 16px; }
.studio-cards button { display: flex; gap: 6px; align-items: center; justify-content: flex-start; padding: 9px 10px; border-radius: 10px; font-size: 13px; }
.card-icon { flex: none; }
.studio-notes { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; min-width: 0; }
.studio-notes li { position: relative; min-width: 0; }
.studio-notes button {
  display: grid;
  grid-template-columns: 24px minmax(0, 1fr);
  gap: 2px 8px;
  align-items: start;
  text-align: left;
  width: 100%;
  padding: 8px 10px;
  border-radius: 10px;
}
.studio-notes .artifact-icon { font-size: 16px; line-height: 1.4; text-align: center; }
.studio-notes .artifact-text { display: grid; gap: 2px; min-width: 0; }
.studio-notes .scope { font-size: 12px; }
.remote-studio-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin: 12px 0 8px; }
.remote-studio-head .panel-title { margin: 0; }
.remote-studio-refresh { flex: none; font-size: 12px; padding: 2px 8px; border-radius: 6px; }
.remote-studio-refresh:disabled { opacity: 0.6; cursor: default; }
.studio-notes li[data-role="studio-artifact"] button { padding-right: 30px; }
.studio-notes .artifact-delete {
  position: absolute;
  top: 6px;
  right: 6px;
  width: 22px;
  height: 22px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--fg-dim, var(--muted));
  font-size: 11px;
  cursor: pointer;
}
.studio-notes .artifact-delete:hover { background: var(--bg-hover, rgba(0, 0, 0, 0.06)); color: var(--fg); }
.studio-notes button.artifact-menu-toggle {
  position: absolute;
  top: 6px;
  right: 6px;
  width: 22px;
  height: 22px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--fg-dim, var(--muted));
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
}
.studio-notes .artifact-menu-toggle:hover { background: var(--bg-hover, rgba(0, 0, 0, 0.06)); color: var(--fg); }
.artifact-menu {
  position: absolute;
  z-index: 30;
  top: 32px;
  right: 4px;
  min-width: 188px;
  display: grid;
  gap: 2px;
  padding: 6px;
  border: 1px solid var(--line);
  border-radius: 12px;
  background: var(--panel);
  box-shadow: 0 10px 30px rgba(0, 0, 0, 0.18);
}
.studio-notes .artifact-menu button,
.artifact-menu button {
  display: block;
  width: 100%;
  padding: 8px 10px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  text-align: left;
  font-size: 13px;
  color: var(--fg);
  cursor: pointer;
}
.studio-notes .artifact-menu button:hover:not(:disabled),
.artifact-menu button:hover:not(:disabled) { background: var(--bg-hover, rgba(0, 0, 0, 0.06)); }
.studio-notes .artifact-menu button:disabled,
.artifact-menu button:disabled { opacity: 0.5; cursor: default; }
.artifact-rename { display: flex; gap: 6px; align-items: center; padding: 4px 2px; width: 100%; min-width: 0; }
.artifact-rename input { flex: 1 1 0; width: 0; min-width: 0; padding: 6px 8px; border-radius: 8px; border: 1px solid var(--accent); font-size: 13px; }
.studio-notes .artifact-rename button { flex: none; width: auto; display: inline-flex; padding: 5px 8px; border-radius: 8px; font-size: 12px; }
.artifact-info-overlay { position: fixed; inset: 0; z-index: 60; display: grid; place-items: center; padding: 24px; background: rgba(15, 20, 30, 0.35); }
.artifact-info-panel { width: min(620px, 100%); max-height: 80vh; overflow: auto; padding: 20px 22px; border-radius: 16px; background: var(--panel); box-shadow: 0 18px 50px rgba(0, 0, 0, 0.25); }
.artifact-info-head { display: flex; align-items: center; justify-content: space-between; }
.artifact-info-head h2 { margin: 0; font-size: 16px; }
.artifact-info-head button { border: 0; background: transparent; font-size: 16px; cursor: pointer; }
.artifact-info-panel h3 { margin: 12px 0 4px; font-size: 15px; }
.artifact-info-prompt { margin: 0 0 12px; padding: 10px 12px; border-radius: 10px; background: var(--bg-elev, rgba(0, 0, 0, 0.03)); font-size: 13px; line-height: 1.6; white-space: pre-wrap; overflow-wrap: anywhere; }
.artifact-info-sources { margin: 0; padding-left: 18px; display: grid; gap: 4px; font-size: 13px; line-height: 1.5; }
.suggestions { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; margin: 8px 0 16px; }
.suggestions button { display: flex; flex-direction: column; justify-content: space-between; gap: 14px; text-align: left; padding: 14px 16px; border-radius: 16px; background: var(--bg-elev); font-size: 13.5px; line-height: 1.55; color: var(--fg); }
.suggestions button .q { overflow-wrap: anywhere; }
.suggestions button .enter { color: var(--fg-dim); font-size: 15px; }
.suggestions button:hover { border-color: var(--accent); background: var(--accent-soft); }
/* Generated-image lightbox: full-size view + native save dialog. */
.img-lightbox {
  position: fixed;
  inset: 0;
  z-index: 300;
  background: rgba(0, 0, 0, 0.72);
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
}
.img-lightbox img {
  max-width: 92vw;
  max-height: 80vh;
  object-fit: contain;
  background: #fff;
  border-radius: 8px;
}
.lightbox-bar { display: flex; align-items: center; gap: 8px; }
.lightbox-bar button { padding: 6px 14px; border-radius: 8px; }
.save-tip { font-size: 12px; color: #d5e8d4; }
</style>