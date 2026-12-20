<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { feedbackKey, loadFeedback, saveFeedback, toggleFeedback, type FeedbackMap, type FeedbackValue } from "../lib/researchFeedback";
import {
  askResearch, cancelResearch, deleteAgentMemory, listAgentMemories, listNotebookLmNotebooks, loginNotebookLm, loadPaperNotebooks,
  loadResearchHistory, onResearchProgress, saveGeneratedImage, saveResearchNote,
  type AgentMemory, type AgentStep, type Course, type PaperNotebook, type ResearchConversation, type ResearchMode,
  type ResearchProgress, type ResearchRequest, type ResearchTurn,
} from "../api";
import { renderMarkdown, stripCitationMarkers } from "../lib/renderMarkdown";
import ModelPicker from "./ModelPicker.vue";
import SkillPicker from "./SkillPicker.vue";

const props = defineProps<{ courses: Course[]; paperGroups?: { id: string; name: string; paperIds: string[]; emoji?: string }[] }>();
const emit = defineEmits<{
  "open-source": [id: string, page?: number, section?: string];
  "open-topic": [notebookId: string];
}>();
const key = "matrixstudy.research-history.v1";
const history = ref<ResearchConversation[]>([]);
/// Conversations belong to the open library, like NotebookLM notebooks.
const visibleHistory = computed(() => {
  const group = paperGroups.value.find(({ id }) => id === activeGroupId.value);
  if (!group) return history.value;
  return history.value.filter(conversation => {
    if (conversation.groupId) return conversation.groupId === group.id;
    const ids = new Set(group.paperIds);
    return (conversation.sourceIds ?? []).length > 0
      && conversation.sourceIds.every(id => ids.has(id));
  });
});
const selected = ref("");
const sourceIds = ref<string[]>([]);
const question = ref("");
const busy = ref(false);
const engine = ref<"matrixstudy" | "notebooklm">("matrixstudy");
const remoteNotebooks = ref<{ id: string; title: string }[]>([]);
const listing = ref(false);
const loggingIn = ref(false);
const reusingChrome = ref(false);
const listed = ref(false);
const listingError = ref("");
async function refreshNotebooks() {
  if (listing.value) return;
  listing.value = true;
  listingError.value = "";
  try {
    remoteNotebooks.value = await listNotebookLmNotebooks();
    listed.value = true;
  } catch (cause) {
    listed.value = false;
    remoteNotebooks.value = [];
    listingError.value = String(cause);
  } finally {
    listing.value = false;
  }
}

async function signIn(fresh = false, reuseChrome = false) {
  if (loggingIn.value || listing.value) return;
  loggingIn.value = true;
  reusingChrome.value = reuseChrome;
  listingError.value = "";
  try {
    await loginNotebookLm(fresh, reuseChrome);
    await refreshNotebooks();
  } catch (cause) {
    listingError.value = String(cause);
  } finally {
    loggingIn.value = false;
  }
}

function associateNotebook(id: string) {
  if (id === remoteNotebook.value) return;
  remoteNotebook.value = id;
  remoteSources.value = {};
  try {
    localStorage.setItem(bindingKey.value, JSON.stringify({
      notebookId: id, sources: {},
    }));
  } catch {
    listingError.value = "已在当前窗口关联，无法保存到本地。";
  }
}
const remoteNotebook = ref("");
const remoteSources = ref<Record<string, string>>({});
const bindingValid = computed(() => !!remoteNotebook.value.trim()
  && sourceIds.value.length > 0 && sourceIds.value.every(id => remoteSources.value[id]?.trim()));
watch(engine, value => {
  if (value === "notebooklm" && !listed.value) void refreshNotebooks();
});
function restoreBinding() {
  remoteNotebook.value = "";
  remoteSources.value = {};
  try {
    const saved = JSON.parse(localStorage.getItem(bindingKey.value) ?? "null");
    if (saved) { remoteNotebook.value = saved.notebookId; remoteSources.value = saved.sources; }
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
const sourcesOpen = ref(false);
const sourceSearch = ref("");
const memoriesOpen = ref(false);
const memories = ref<AgentMemory[]>([]);
const memoryError = ref("");
const memoryLoading = ref(false);
const stepLabels: Record<string, string> = { skill: "技能", tool: "工具", context: "上下文" };
const liveSteps = ref<AgentStep[]>([]);
const running = ref<ResearchRequest>();
let unlistenProgress: (() => void) | undefined;
const activeGroupId = ref("");
watch(() => props.paperGroups, (groups) => {
  if (groups?.length && !groups.some(({ id }) => id === activeGroupId.value)) {
    activeGroupId.value = groups[0].id;
  }
}, { immediate: true });
watch(activeGroupId, (groupId) => {
  const conversation = history.value.find(({ id }) => id === selected.value);
  if (conversation && conversation.groupId && conversation.groupId !== groupId) {
    switchTo();
  }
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

/// NotebookLM-style separators: 今天 · 14:13 / 昨天 · 09:02 / 12月3日 · 21:40.
function formatTurnTime(ts?: number): string {
  if (!ts) return "";
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) return "";
  const time = `${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;
  const startOfDay = (value: Date) => new Date(value.getFullYear(), value.getMonth(), value.getDate()).getTime();
  const day = 86_400_000;
  const diff = startOfDay(new Date()) - startOfDay(date);
  if (diff === 0) return `今天 · ${time}`;
  if (diff === day) return `昨天 · ${time}`;
  return `${date.getMonth() + 1}月${date.getDate()}日 · ${time}`;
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
  } catch (cause) {
    memoryError.value = String(cause);
  } finally {
    memoryLoading.value = false;
  }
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
const paperGroups = computed(() => props.paperGroups ?? []);
/// NotebookLM-style source panel: one library (paper group) open at a time.
const libraryDocs = computed(() => {
  const group = props.paperGroups?.find(({ id }) => id === activeGroupId.value);
  if (!group) return documents.value;
  const ids = new Set(group.paperIds);
  return documents.value.filter(({ id }) => ids.has(id));
});
/// 只在当前打开的文献库里挑来源：其他库的论文不同步进来，避免混淆。
const matching = computed(() => libraryDocs.value.filter(({ title }) =>
  title.toLowerCase().includes(sourceSearch.value.trim().toLowerCase())));
const active = computed(() => history.value.find(({ id }) => id === selected.value));

async function restoreHistory() {
  storageError.value = "";
  try {
    const legacy = JSON.parse(localStorage.getItem(key) ?? "[]");
    history.value = await loadResearchHistory(legacy);
    historyReady.value = true;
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

onMounted(async () => {
  restoreBinding();
  void restoreHistory();
  void loadNotebooks();
  unlistenProgress = await onResearchProgress((progress: ResearchProgress) => {
    const current = running.value;
    if (!current || progress.conversationId !== current.conversationId || progress.requestId !== current.requestId) return;
    liveSteps.value.push(progress.step);
  });
});
onUnmounted(() => {
  unlistenProgress?.();
  window.clearTimeout(copyTimer);
});

function onWindowKeydown(e: KeyboardEvent) {
  if (e.key === "Escape" && lightbox.value) closeLightbox();
}
onMounted(() => window.addEventListener("keydown", onWindowKeydown));
onUnmounted(() => window.removeEventListener("keydown", onWindowKeydown));

function switchTo(conversation?: ResearchConversation) {
  draftVersion += 1;
  pending = undefined;
  noteDraft.value = undefined;
  savedNote.value = "";
  scopeNotice.value = "";
  selected.value = conversation?.id ?? "";
  notebookId.value = conversation?.notebookId ?? null;
  restoreBinding();
  engine.value = conversation?.turns[conversation.turns.length - 1]?.provider === "notebooklm" ? "notebooklm" : "matrixstudy";
  sourceIds.value = [...(conversation?.sourceIds ?? [])];
  mode.value = conversation?.turns[conversation.turns.length - 1]?.mode ?? "general";
  skill.value = conversation?.turns[conversation.turns.length - 1]?.skill ?? null;
  question.value = "";
  error.value = "";
  sourcesOpen.value = false;
  sourceSearch.value = "";
  void nextTick(() => composer.value?.focus());
}

function setSources(ids: string[], topicId?: string, initialQuestion?: string, initialMode?: ResearchMode) {
  switchTo();
  notebookId.value = topicId ?? null;
  restoreBinding();
  const owner = props.paperGroups?.find(group => ids.every(id => group.paperIds.includes(id)));
  if (owner) activeGroupId.value = owner.id;
  sourceIds.value = [...new Set(ids)];
  if (initialMode) mode.value = initialMode;
  if (initialQuestion?.trim()) {
    question.value = initialQuestion.trim();
    if (!initialMode) mode.value = "closeReading";
  }
}

defineExpose({ setSources });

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
  sourceIds.value = sourceIds.value.includes(id)
    ? sourceIds.value.filter((source) => source !== id)
    : [...sourceIds.value, id];
  scopeNotice.value = "";
}

/// 全选 fills the scope with this library's documents (no cap: the research
/// harness searches broadly and reads selectively).
function toggleAllSources() {
  const allChecked = sourceIds.value.length > 0
    && libraryDocs.value.every(item => sourceIds.value.includes(item.id));
  if (allChecked) {
    sourceIds.value = [];
  } else {
    sourceIds.value = libraryDocs.value.map(({ id }) => id);
  }
  scopeNotice.value = "";
}

function onQuestionInput() {
  const mention = /(?:^|\s)@([^@\s]*)$/.exec(question.value);
  if (mention) {
    sourcesOpen.value = true;
    sourceSearch.value = mention[1];
  }
  const el = composer.value;
  if (el) {
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
  }
}

function selectSource(id: string) {
  toggleSource(id);
  question.value = question.value.replace(/(^|\s)@[^@\s]*$/, "$1");
  sourceSearch.value = "";
}

async function send() {
  const prompt = question.value.trim();
  if (!prompt || busy.value || !historyReady.value || sourceIds.value.length < minimumSources.value) return;
  if (engine.value === "notebooklm" && !bindingValid.value) return;
  const remote = engine.value === "notebooklm" ? {
    notebookId: remoteNotebook.value.trim(),
    sources: Object.fromEntries(Object.entries(remoteSources.value).map(([id, remoteId]) => [id, remoteId.trim()])),
  } : undefined;
  const version = draftVersion;
  const scope = [...sourceIds.value];
  const chosenSkill = skill.value;
  if (!pending || pending.question !== prompt || pending.mode !== mode.value || (pending.skill ?? null) !== chosenSkill || JSON.stringify(pending.notebooklm) !== JSON.stringify(remote) || JSON.stringify(pending.sourceIds) !== JSON.stringify(scope)) {
    pending = {
      conversationId: selected.value || crypto.randomUUID(),
      requestId: crypto.randomUUID(),
      notebookId: notebookId.value,
      question: prompt,
      sourceIds: scope,
      mode: mode.value,
      notebooklm: remote,
      skill: chosenSkill,
      agent: true,
      groupId: activeGroupId.value || null,
    };
  }
  busy.value = true;
  error.value = "";
  sourcesOpen.value = false;
  liveSteps.value = [];
  running.value = pending;
  try {
    const conversation = await askResearch(pending);
    if (version === draftVersion) {
      if (remote) {
        try { localStorage.setItem(bindingKey.value, JSON.stringify(remote)); } catch { /* The answer is already saved. */ }
      }
      pending = undefined;
      selected.value = conversation.id;
      question.value = "";
      if (composer.value) composer.value.style.height = "auto";
    }
    history.value = [conversation, ...history.value.filter(({ id }) => id !== conversation.id)];
    await nextTick();
    if (version === draftVersion) lastTurn.value?.scrollIntoView?.({ block: "start" });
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

const studioCards = [
  { label: "报告", icon: "📄", mode: "closeReading" as ResearchMode,
    text: "请基于所选文献写一份结构化研究报告：研究问题、方法、关键证据与结论、局限与后续方向，并标注来源编号。" },
  { label: "思维导图", icon: "🗺️", mode: "closeReading" as ResearchMode,
    text: "请把所选文献的核心内容整理成思维导图式层级大纲：问题、方法、结果、局限，每层给出简短说明。" },
  { label: "闪卡", icon: "🃏", mode: "closeReading" as ResearchMode,
    text: "请从所选文献提炼 8–10 张闪卡：正面为概念或问题，背面为基于原文的简要回答，并标注来源编号。" },
  { label: "测验", icon: "❓", mode: "claimCheck" as ResearchMode,
    text: "请基于所选文献出 5 道自测题（含参考答案与依据出处），用于检验我对论文的理解。" },
];
const studioNotes = computed(() => notebooks.value
  .flatMap(notebook => notebook.notes.map(note => ({ notebook, note })))
  .slice(-8)
  .reverse());

function retryQuestion(turn: ResearchTurn) {
  if (turn.sourceIds) sourceIds.value = [...turn.sourceIds];
  mode.value = turn.mode ?? "general";
  skill.value = turn.skill ?? null;
  question.value = turn.question;
  composer.value?.focus();
}

function choosePrompt(prompt: typeof prompts[number]) {
  mode.value = prompt.mode;
  if (!question.value.trim()) question.value = prompt.text;
  composer.value?.focus();
}

/// Follow-up chips and Studio cards send right away, like NotebookLM.
function pickConversation(id: string) {
  const conversation = visibleHistory.value.find(({ id: cid }) => cid === id);
  switchTo(conversation);
}

function sendPrompt(prompt: { text: string; mode: ResearchMode }) {
  if (busy.value) return;
  mode.value = prompt.mode;
  question.value = prompt.text;
  void send();
}

/** 点击回答下方的推荐问题：保持当前模式，直接发出追问。 */
function sendSuggestion(questionText: string) {
  if (busy.value) return;
  question.value = questionText;
  void send();
}
</script>

<template>
  <main class="research-page" :class="{ 'sources-folded': !sourcesPanelOpen, 'studio-folded': !studioPanelOpen }" aria-labelledby="research-title">
    <aside class="history sources-panel" aria-label="来源与对话">
      <button type="button" class="panel-head" :aria-expanded="sourcesPanelOpen"
        data-role="sources-collapse" @click="toggleSourcesPanel">
        <span class="panel-title">来源</span>
        <span v-if="!sourcesPanelOpen" class="panel-hint">{{ libraryDocs.length }} 篇</span>
        <span class="fold-chevron" :class="{ open: sourcesPanelOpen }" aria-hidden="true">▾</span>
      </button>
      <template v-if="sourcesPanelOpen">
      <select v-model="activeGroupId" class="library-select" aria-label="选择文献库" data-role="library-select">
        <option v-for="group in paperGroups" :key="group.id" :value="group.id">{{ group.emoji ? `${group.emoji} ` : "" }}{{ group.name }}</option>
      </select>
      <div class="sources-actions">
        <button type="button" data-action="add-source" :disabled="busy"
          @click="sourcesOpen = !sourcesOpen; sourceSearch = ''">＋ 添加来源</button>
        <label class="source-all" data-role="source-all">
          <input type="checkbox" :checked="sourceIds.length > 0
            && libraryDocs.every(item => sourceIds.includes(item.id))"
            :disabled="busy"
            @change="toggleAllSources" /> 全选
        </label>
      </div>
      <ul class="source-list" data-role="source-list">
        <li v-for="item in libraryDocs" :key="item.id">
          <label :title="item.title">
            <input type="checkbox" :checked="sourceIds.includes(item.id)"
              :data-source-check="item.id"
              :disabled="busy"
              @change="toggleSource(item.id)" />
            <span class="source-glyph" aria-hidden="true">{{ item.kind === "spec" ? "📘" : "📄" }}</span>
            <span class="source-name">{{ item.title }}</span>
          </label>
        </li>
      </ul>
      <p v-if="!libraryDocs.length" class="scope">这个库还没有文献。点击「添加来源」或去论文页导入。</p>
      </template>
    </aside>
    <section class="research-content">
      <header class="top">
        <div class="chat-switch">
          <label class="switch-label" for="conversation-history" data-role="history-label">历史对话</label>
          <select id="conversation-history" :value="selected ?? ''" aria-label="历史对话" data-role="conversation-select"
            :disabled="busy" @change="pickConversation(($event.target as HTMLSelectElement).value)">
            <option value="">＋ 新对话</option>
            <option v-for="item in visibleHistory" :key="item.id" :value="item.id">{{ item.title }}</option>
          </select>
        </div>
        <h1 id="research-title" class="sr-only">研究助手</h1>
        <div class="top-actions">
          <button type="button" :aria-expanded="memoriesOpen" data-role="memory-toggle" @click="toggleMemories">长期记忆</button>
          <button type="button" :aria-expanded="studioOpen" data-role="studio-toggle" @click="studioOpen = !studioOpen">Studio</button>
          <ModelPicker />
        </div>
      </header>
      <section v-if="memoriesOpen" class="memory-panel" data-role="memory-panel" aria-label="长期记忆">
        <p v-if="memoryLoading">读取中…</p>
        <p v-else-if="memoryError" role="alert">{{ memoryError }}</p>
        <p v-else-if="!memories.length" class="scope">还没有长期记忆。研究过程中让助手「记住」的笔记会出现在这里。</p>
        <ul v-else>
          <li v-for="memory in memories" :key="memory.id" data-role="memory-item">
            <div>
              <strong>{{ memory.title || "未命名记忆" }}</strong>
              <span class="scope">{{ memory.scope }}</span>
              <p>{{ memory.content }}</p>
            </div>
            <button type="button" data-action="delete-memory" @click="removeMemory(memory)">删除</button>
          </li>
        </ul>
      </section>
      <div ref="conversationEl" class="conversation" @scroll.passive="onConversationScroll">
        <div v-if="busy && running" class="running-block thoughts" data-role="research-running">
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
            <p v-if="formatTurnTime(turn.createdAt)" class="turn-time">{{ formatTurnTime(turn.createdAt) }}</p>
            <p class="question">{{ turn.question }}</p>
            <p v-if="statusOf(turn) !== 'completed'" class="turn-status" :data-status="statusOf(turn)">
              <template v-if="statusOf(turn) === 'failed'">回答失败<span v-if="turn.error">：{{ turn.error }}</span></template>
              <template v-else-if="statusOf(turn) === 'interrupted'">已停止</template>
              <template v-else>运行中…</template>
              <button v-if="statusOf(turn) === 'failed' || statusOf(turn) === 'interrupted'" type="button"
                :disabled="busy" data-action="research-retry" @click="retryTurn(turn)">重试</button>
            </p>
            <p v-if="turn.sourceIds?.length" class="scope">
              本轮文献：{{ turn.sourceIds.map(id => documents.find(item => item.id === id)?.title ?? id).join("、") }}
            </p>
            <details v-if="turn.coverage?.length" class="citation">
              <summary>证据覆盖 · {{ modeLabels[turn.mode ?? "general"] }}</summary>
              <ul>
                <li v-for="item in turn.coverage" :key="item.sourceId">
                  {{ item.title }} · {{ item.directPassages ? `${item.directPassages} 段规范原文` : item.verifiedQuotes ? `${item.verifiedQuotes} 条核验摘录` : "当前摘录未覆盖" }}
                </li>
              </ul>
            </details>
            <p v-if="turn.context" class="scope">
              本轮回答使用 {{ turn.context.documents }} 篇文献 · {{ turn.context.passages }} 段原文 · {{ turn.context.notes }} 条专题笔记<template v-if="turn.context.memories"> · {{ turn.context.memories }} 条长期记忆</template>
            </p>
            <p v-if="turn.provider === 'notebooklm'" class="scope">
              NotebookLM · {{ turn.citations.length ? `${turn.citations.length} 条来源引用` : "未返回可匹配的引用" }}
            </p>
            <details v-if="turn.steps?.length" class="agent-steps thoughts" data-role="agent-steps">
              <summary><span class="thoughts-dot" aria-hidden="true" />思考过程 · {{ turn.steps.length }} 步</summary>
              <ol>
                <li v-for="(step, i) in turn.steps" :key="i">
                  <span class="step-kind">{{ stepLabels[step.kind] ?? step.kind }}</span>
                  <code>{{ step.name }}</code>
                  <span v-if="step.input" class="step-input">{{ step.input }}</span>
                  <span class="step-summary">{{ step.summary }}</span>
                </li>
              </ol>
            </details>
            <div class="answer" v-html="renderAnswer(turn)" @click="onAnswerClick" />
            <div class="answer-actions">
              <button type="button" data-action="copy-answer"
                :aria-label="copiedId === turn.id ? '已复制' : '复制回答'" @click="copyTurn(turn)">
                {{ copiedId === turn.id ? "已复制" : "复制" }}
              </button>
              <button type="button" data-action="feedback-up" title="有帮助" :aria-pressed="feedbackOf(turn) === 'up'"
                @click="markFeedback(turn, 'up')">👍</button>
              <button type="button" data-action="feedback-down" title="没帮助" :aria-pressed="feedbackOf(turn) === 'down'"
                @click="markFeedback(turn, 'down')">👎</button>
              <button type="button" :disabled="noteBusy" @click="editNote(active!, turn)">保存到专题</button>
              <span v-if="savedNote === turn.id" role="status">已保存到专题</span>
            </div>
            <!-- NotebookLM 式推荐问题：回答完成后由模型推测的 3 个后续问题。 -->
            <div v-if="turn.suggestedQuestions?.length" class="suggestions" data-role="suggestions">
              <button v-for="q in turn.suggestedQuestions" :key="q" type="button" data-role="suggestion"
                @click="sendSuggestion(q)">
                <span class="q">{{ q }}</span>
                <span class="enter" aria-hidden="true">↵</span>
              </button>
            </div>
            <p v-if="turn.unavailable.length" class="notice">无法读取正文：{{ turn.unavailable.join("、") }}</p>
            <p v-if="turn.evidence?.length" class="notice">回答未标注有效引用，来源仅供参考。</p>
            <button v-if="turn.coverage?.length && !turn.citations.length" type="button" :disabled="busy"
              @click="retryQuestion(turn)">重新提问</button>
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
        <form class="composer" @submit.prevent="send">
          <div class="composer-pill">
            <button type="button" class="tune" aria-label="研究选项" :aria-expanded="optionsOpen"
              data-action="research-options" @click="optionsOpen = !optionsOpen">⚙</button>
            <textarea ref="composer" v-model="question" aria-label="研究问题" maxlength="4000" rows="1"
              placeholder="提问或创作内容，输入 @ 选择文献" @input="onQuestionInput" />
            <button type="button" class="chip sources-chip" :aria-expanded="sourcesOpen" :disabled="busy"
              @click="sourcesOpen = !sourcesOpen; sourceSearch = ''">
              {{ sourceIds.length ? `${sourceIds.length} 个来源` : "选择文献" }}
            </button>
            <button class="send circle" type="submit" aria-label="发送问题"
              :disabled="busy || !historyReady || sourceIds.length < minimumSources || (engine === 'notebooklm' && !bindingValid) || !question.trim()">
              {{ busy ? "…" : "↑" }}
            </button>
          </div>
          <p v-if="sourceIds.length < minimumSources" class="notice">此模式至少需要选择 {{ minimumSources }} 篇文献。</p>
          <fieldset v-if="engine === 'notebooklm'" :disabled="busy">
            <legend>绑定已有 NotebookLM 笔记本</legend>
            <label>NotebookLM 笔记本
              <select :value="remoteNotebook"  :disabled="listing || loggingIn"
                @change="associateNotebook(($event.target as HTMLSelectElement).value)">
                <option value="">选择要关联的笔记本</option>
                <option v-if="remoteNotebook && !remoteNotebooks.some(item => item.id === remoteNotebook)"
                  :value="remoteNotebook">已关联 · {{ remoteNotebook }}</option>
                <option v-for="item in remoteNotebooks" :key="item.id" :value="item.id">{{ item.title || item.id }}</option>
              </select>
            </label>
            <button type="button" :disabled="listing || loggingIn" @click="refreshNotebooks">{{ listing ? "读取中…" : "刷新笔记本列表" }}</button>
            <button v-if="!listed || listingError || loggingIn" type="button" :disabled="listing || loggingIn" @click="signIn()">
              {{ loggingIn && !reusingChrome ? "等待 Google 登录…" : "登录 NotebookLM" }}
            </button>
            <button v-if="!listed || listingError || loggingIn" type="button" :disabled="listing || loggingIn"
              @click="signIn(false, true)">
              {{ loggingIn && reusingChrome ? "正在连接 Chrome 会话…" : "使用 Chrome 已登录会话" }}
            </button>
            <p v-if="loggingIn && reusingChrome" role="status">如 macOS 弹出钥匙串提示，请允许读取 Chrome 的登录会话。</p>
            <p v-else-if="loggingIn" role="status">请在打开的 Chrome 窗口完成 Google 登录，成功后将自动加载笔记本。</p>
            <p v-if="listingError" role="alert">{{ listingError }}</p>
            <button v-if="listingError && !loggingIn && !listing" type="button" @click="signIn(true)">
              清除旧会话并重新登录
            </button>
            <p v-else-if="listed && !remoteNotebooks.length" role="status">账号里没有可用的笔记本。</p>
            <label v-for="id in (remoteNotebook ? sourceIds : [])" :key="id">
              {{ documents.find(item => item.id === id)?.title ?? id }} 的 NotebookLM 来源 ID
              <input v-model.trim="remoteSources[id]" required />
            </label>
            <p class="scope">发送问题到已绑定的 NotebookLM 笔记本。请绑定对应版本的现有来源。</p>
          </fieldset>
          <div v-if="optionsOpen" class="options">
            <select v-model="mode" aria-label="研究模式" :disabled="busy">
              <option v-for="(label, id) in modeLabels" :key="id" :value="id">{{ label }}</option>
            </select>
            <SkillPicker v-if="engine === 'matrixstudy'" v-model="skill" />
            <label class="engine-label">分析引擎
              <select v-model="engine" :disabled="busy">
                <option value="matrixstudy">MatrixStudy</option>
                <option value="notebooklm">NotebookLM</option>
              </select>
            </label>
          </div>
          <section v-if="sourcesOpen" class="source-picker" aria-label="选择文献">
            <input v-model="sourceSearch" aria-label="搜索已导入文献" placeholder="搜索已导入文献" />
            <p v-if="!matching.length">没有匹配的已导入文献。</p>
            <label v-for="item in matching" :key="item.id">
              <input type="checkbox" :checked="sourceIds.includes(item.id)"
                @change="selectSource(item.id)" /> {{ item.title }}
            </label>
          </section>
        </form>
        <p class="disclaimer">研究助手可能会出错，请核查引用与原文。</p>
        <div v-if="!active?.turns.length && !busy" class="prompts">
          <button v-for="prompt in availablePrompts" :key="prompt.label" type="button"
            @click="choosePrompt(prompt)">{{ prompt.label }}</button>
        </div>
      </div>
    </section>
    <aside v-if="studioOpen" class="studio" data-role="studio" aria-label="Studio 产出">
      <button type="button" class="panel-head" :aria-expanded="studioPanelOpen"
        data-role="studio-collapse" @click="toggleStudioPanel">
        <span class="panel-title">Studio</span>
        <span v-if="!studioPanelOpen" class="panel-hint">{{ studioNotes.length }} 条笔记</span>
        <span class="fold-chevron" :class="{ open: studioPanelOpen }" aria-hidden="true">▾</span>
      </button>
      <template v-if="studioPanelOpen">
      <div class="studio-cards">
        <button v-for="card in studioCards" :key="card.label" type="button" data-role="studio-card"
          :title="card.text" :disabled="busy" @click="sendPrompt(card)">
          <span class="card-icon" aria-hidden="true">{{ card.icon }}</span>{{ card.label }}
        </button>
      </div>
      <p class="panel-title">已保存的笔记</p>
      <ul class="studio-notes" data-role="studio-notes">
        <li v-for="{ notebook, note } in studioNotes" :key="note.id" data-role="studio-note">
          <button type="button" :title="note.text" @click="emit('open-topic', notebook.id)">
            <strong>{{ note.title || "未命名笔记" }}</strong>
            <span class="scope">{{ notebook.sources.length }} 个来源 · {{ notebook.title }}</span>
          </button>
        </li>
      </ul>
      <p v-if="!studioNotes.length" class="scope">还没有笔记。回答下方的「保存到专题」会出现在这里。</p>
      </template>
    </aside>
    <!-- Generated-image lightbox: click an answer image to view the original
         full size and save it anywhere via the native dialog. -->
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
.library-select { width: 100%; margin-bottom: 8px; }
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
.chat-switch { min-width: 0; flex: 1; max-width: 360px; display: flex; align-items: center; gap: 6px; }
.chat-switch .switch-label { font-size: 12px; color: var(--fg-dim); white-space: nowrap; flex: none; }
.chat-switch select { min-width: 0; flex: 1; text-overflow: ellipsis; }
.sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
.top-actions { display: flex; align-items: center; gap: 8px; }
.memory-panel { padding: 12px 22px; border-bottom: 1px solid var(--line); max-height: 240px; overflow: auto; }
.memory-panel ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 10px; }
.memory-panel li { display: flex; justify-content: space-between; gap: 12px; align-items: flex-start; }
.memory-panel p { margin: 4px 0 0; white-space: pre-wrap; }
h1 { margin: 0; font-size: 18px; }
.conversation { flex: 1; min-height: 0; overflow: auto; padding: 20px clamp(14px, 5vw, 60px) 32px; }
.conversation > * { width: min(100%, 1040px); margin-inline: auto; box-sizing: border-box; }
.intro { padding-top: clamp(22px, 10vh, 85px); margin-bottom: 24px; }
h2 { font-size: clamp(26px, 4vw, 40px); margin: 0 0 10px; }
.intro p, .notice { color: var(--fg-dim); }
.composer { border: 1px solid var(--line); border-radius: 24px; padding: 6px 10px; width: min(100%, 1040px); margin-inline: auto; box-sizing: border-box; }
.composer-pill { display: flex; align-items: flex-end; gap: 8px; }
.composer-pill textarea { flex: 1; min-height: 36px; max-height: 160px; padding: 8px 4px; resize: none; border: 0; background: transparent; }
.tune { border: 0; background: transparent; font-size: 16px; padding: 6px; color: var(--fg-dim); }
.tune[aria-expanded="true"] { color: var(--accent); }
.chip { border-radius: 999px; background: var(--bg-elev); white-space: nowrap; }
.send.circle { border-radius: 999px; width: 36px; height: 36px; min-width: 36px; padding: 0; font-size: 16px; }
.options { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin-top: 8px; padding-top: 8px; border-top: 1px solid var(--line); }
.engine-label { display: flex; gap: 6px; align-items: center; color: var(--fg-dim); font-size: 13px; }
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
.source-picker { margin-top: 14px; max-height: 190px; overflow: auto; border-top: 1px solid var(--line); padding: 8px; }
.source-picker > input { box-sizing: border-box; width: 100%; padding: 6px; background: var(--panel); border: 1px solid var(--line); border-radius: 6px; }
.source-picker label { display: block; margin-top: 8px; }
article { margin-bottom: 24px; overflow-wrap: anywhere; }
.turn-time { text-align: center; color: var(--fg-dim); font-size: 12px; margin: 18px 0 10px; }
.question { padding: 12px 16px; background: var(--accent-soft); border-radius: 14px; white-space: pre-wrap; font-size: 15px; line-height: 1.7; }
.answer-actions { display: flex; gap: 6px; align-items: center; margin-top: 6px; }
.answer-actions button { border: 0; background: transparent; padding: 4px 6px; color: var(--fg-dim); font-size: 13px; }
.answer-actions button:hover { color: var(--fg); }
.answer-actions button[aria-pressed="true"] { color: var(--accent); }
.thoughts summary { display: flex; align-items: center; gap: 8px; cursor: pointer; color: var(--fg-dim); list-style: none; }
.thoughts summary::-webkit-details-marker { display: none; }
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
}
@media (max-width: 620px) {
  .research-page { grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr); }
  .history { max-height: 22vh; border-right: 0; border-bottom: 1px solid var(--line); }
  .source-list { flex: none; max-height: 14vh; }
}
.turn-status { font-size: 12px; display: flex; gap: 10px; align-items: center; color: var(--fg-dim); }
.turn-status[data-status="failed"] { color: #b3261e; }
.turn-status button { font-size: 12px; }
.running-block { margin-bottom: 12px; }
.running-title { display: flex; gap: 10px; align-items: center; font-size: 13px; margin: 0; color: var(--fg-dim); }
.running-block ol { margin: 8px 0 0; padding-left: 18px; display: grid; gap: 4px; font-size: 12px; color: var(--fg-dim); }
.running-block code { color: var(--fg); }
.agent-steps ol { margin: 8px 0 0; padding-left: 18px; display: grid; gap: 4px; }
.agent-steps li { font-size: 12px; color: var(--fg-dim); }
.agent-steps code { color: var(--fg); }
.step-kind { display: inline-block; min-width: 26px; margin-right: 4px; color: var(--accent, #7c6ee6); }
.step-input { margin: 0 4px; }
.step-summary { display: block; }
.studio { padding: 18px 12px; overflow: auto; background: var(--panel); border-left: 1px solid var(--line); }
.studio-cards { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-bottom: 16px; }
.studio-cards button { display: flex; gap: 6px; align-items: center; justify-content: flex-start; padding: 9px 10px; border-radius: 10px; font-size: 13px; }
.card-icon { flex: none; }
.studio-notes { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
.studio-notes button { display: grid; gap: 2px; text-align: left; width: 100%; padding: 8px 10px; border-radius: 10px; }
.studio-notes .scope { font-size: 12px; }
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