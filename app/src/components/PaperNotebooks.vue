<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { deletePaperNotebook, loadPaperNotebooks, loginNotebookLm, queueNotebookPapers, type Course, type PaperNotebook as Notebook } from "../api";

/** NotebookLM remote notebook as listed by the MCP library (id + title). */
interface RemoteNotebook {
  id: string;
  title: string;
}

const props = defineProps<{
  courses: Course[];
  currentSource?: string;
  currentPage?: number;
  initialNotebookId?: string;
  importUpdate?: Notebook;
  importingNotebooks?: string[];
  importErrors?: Record<string, string>;
}>();
const emit = defineEmits<{
  close: [];
  selected: [id: string];
  discover: [id: string];
  "notebook-queued": [notebook: Notebook, paperIds: string[]];
  "retry-import": [notebookId: string, paperIds: string[]];
  research: [sourceIds: string[], notebookId: string, question?: string];
  "open-source": [id: string, page?: number, section?: string];
  "remote-notebook": [id: string, title: string];
  team: [notebookId: string, sourceIds: string[], question?: string];
}>();

const notebooks = ref<Notebook[]>([]);
const selected = ref("");
const newTitle = ref("");
const documentQuery = ref("");
const noteSource = ref("");
const error = ref("");
const loaded = ref(false);
const saving = ref(false);
const question = ref("");
const showArxivLinks = ref(false);
const arxivLinks = ref("");
const queuingLinks = ref(false);
const linkError = ref("");
const libraryQuery = ref("");
const libraryView = ref<"grid" | "list">("grid");
/** Landing tab: local topic library vs the NotebookLM account listing. */
const landingTab = ref<"topics" | "notebooklm">("topics");
const remoteNotebooks = ref<RemoteNotebook[]>([]);
const remoteLoading = ref(false);
const remoteError = ref("");
const remoteListed = ref(false);
const remoteLoggingIn = ref(false);
const menuOpenId = ref("");
const renamingId = ref("");
const renameDraft = ref("");
const renameInput = ref<HTMLInputElement | null>(null);
// The rename input lives inside the card v-for, where plain template refs
// collect into arrays — a function ref keeps a single element binding.
function renameInputEl(): HTMLInputElement | null {
  return renameInput.value;
}
function setRenameInput(el: unknown) {
  renameInput.value = (el as HTMLInputElement | null) ?? null;
}
const deletingId = ref("");
const active = computed(() => notebooks.value.find((item) => item.id === selected.value));
const importing = computed(() => props.importingNotebooks?.includes(selected.value) ?? false);

const EMOJI_POOL = ["📡", "🛰️", "📊", "📈", "📄", "🧠", "🧮", "🛠️", "🗂️", "🔬"];

function putNotebook(notebook: Notebook) {
  const index = notebooks.value.findIndex(item => item.id === notebook.id);
  if (index === -1) notebooks.value.push(notebook);
  else notebooks.value[index] = notebook;
}

watch(() => props.importUpdate, (notebook) => {
  if (notebook) putNotebook(notebook);
});
const sources = computed(() => props.courses.filter((course) => course.kind === "paper" || course.kind === "spec"));

const availableSources = computed(() => sources.value.filter((source) => active.value?.sources.includes(source.id)));

const chosenSources = ref<string[] | null>(null);
const researchSources = computed(() => {
  const ids = availableSources.value.map(({ id }) => id);
  return chosenSources.value === null ? ids
    : chosenSources.value.filter(id => ids.includes(id));
});
function toggleResearchSource(id: string, checked: boolean) {
  chosenSources.value = checked ? [...researchSources.value, id] : researchSources.value.filter(item => item !== id);
}

const visibleDocuments = computed(() => {
  const query = documentQuery.value.trim().toLowerCase();
  return availableSources.value.filter(({ title, instructor }) =>
    `${title} ${instructor}`.toLowerCase().includes(query));
});

const visibleNotebooks = computed(() => {
  const query = libraryQuery.value.trim().toLowerCase();
  if (!query) return notebooks.value;
  return notebooks.value.filter(({ title, question }) =>
    `${title} ${question}`.toLowerCase().includes(query));
});

const visibleRemoteNotebooks = computed(() => {
  const query = libraryQuery.value.trim().toLowerCase();
  if (!query) return remoteNotebooks.value;
  return remoteNotebooks.value.filter(({ title }) => title.toLowerCase().includes(query));
});

/** Load the NotebookLM account listing (MCP local library). Silent on failure. */
async function loadRemoteNotebooks() {
  if (remoteLoading.value || remoteListed.value) return;
  remoteLoading.value = true;
  remoteError.value = "";
  try {
    remoteNotebooks.value = await invoke<RemoteNotebook[]>("list_notebooklm_notebooks");
    remoteListed.value = true;
  } catch (cause) {
    remoteError.value = String(cause);
  } finally {
    remoteLoading.value = false;
  }
}

/// "刷新列表" — reads the remote NotebookLM account listing through the CLI MCP.
/// Keeps the cached grid on failure.
async function refreshRemoteNotebooks() {
  if (remoteLoading.value) return;
  remoteLoading.value = true;
  remoteError.value = "";
  try {
    remoteNotebooks.value = await invoke<RemoteNotebook[]>("list_notebooklm_notebooks");
    remoteListed.value = true;
  } catch (cause) {
    remoteError.value = String(cause);
  } finally {
    remoteLoading.value = false;
  }
}

/// Login entry for the NotebookLM account; opens the browser login via nlm.
async function signInRemote() {
  if (remoteLoggingIn.value || remoteLoading.value) return;
  remoteLoggingIn.value = true;
  remoteError.value = "";
  try {
    await loginNotebookLm();
    await refreshRemoteNotebooks();
  } catch (cause) {
    remoteError.value = String(cause);
  } finally {
    remoteLoggingIn.value = false;
  }
}

watch(landingTab, (tab) => {
  if (tab === "notebooklm") void loadRemoteNotebooks();
});

/** Emit the notebook choice upward so App.vue can open the research assistant bound to it. */
function openRemoteNotebook(item: RemoteNotebook) {
  emit("remote-notebook", item.id, item.title);
}

function emojiFor(notebook: Notebook) {
  if (notebook.emoji) return notebook.emoji;
  let hash = 0;
  for (const ch of notebook.id) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
  return EMOJI_POOL[hash % EMOJI_POOL.length];
}

function formatDate(ms?: number) {
  if (!ms) return "—";
  const date = new Date(ms);
  return `${date.getFullYear()}年${date.getMonth() + 1}月${date.getDate()}日`;
}

function openNotebook(id: string) {
  selected.value = id;
}

/**
 * Card navigation: single click opens the topic detail (manage documents),
 * double click jumps straight into the research assistant with its sources.
 * The timer disambiguates click from the first click of a double click.
 */
let cardClickTimer: number | undefined;
function onCardClick(item: Notebook) {
  window.clearTimeout(cardClickTimer);
  cardClickTimer = window.setTimeout(() => openNotebook(item.id), 240);
}
function onCardDblclick(item: Notebook) {
  window.clearTimeout(cardClickTimer);
  openCard(item);
}
function openCard(item: Notebook) {
  const ids = sources.value.filter((source) => item.sources.includes(source.id)).map(({ id }) => id);
  if (!ids.length) {
    openNotebook(item.id);
    return;
  }
  emit("research", ids, item.id);
}

function backToLibrary() {
  selected.value = "";
}

function toggleMenu(id: string) {
  menuOpenId.value = menuOpenId.value === id ? "" : id;
  deletingId.value = "";
}

async function startRename(notebook: Notebook) {
  renamingId.value = notebook.id;
  renameDraft.value = notebook.title;
  menuOpenId.value = "";
  await nextTick();
  renameInputEl()?.focus();
  renameInputEl()?.select();
}

async function commitRename() {
  const id = renamingId.value;
  const notebook = notebooks.value.find((item) => item.id === id);
  const title = renameDraft.value.trim();
  renamingId.value = "";
  renameDraft.value = "";
  if (!notebook || !title || title === notebook.title) return;
  await save({ ...notebook, title });
}

function cancelRename() {
  renamingId.value = "";
  renameDraft.value = "";
}

function requestDelete(id: string) {
  if (deletingId.value === id) return;
  deletingId.value = id;
}

async function removeNotebook(id: string) {
  menuOpenId.value = "";
  deletingId.value = "";
  try {
    await deletePaperNotebook(id);
    notebooks.value = notebooks.value.filter((item) => item.id !== id);
    if (selected.value === id) selected.value = "";
    error.value = "";
  } catch {
    error.value = "无法删除专题，请重试。";
  }
}

watch(() => active.value?.question, (value) => { question.value = value ?? ""; });
/** One-line content summary under the 文献库说明 — concise by design. */
const briefSummary = computed(() => {
  const member = availableSources.value;
  const papers = member.filter((source) => source.kind === "paper").map((source) => source.title);
  const specs = member.filter((source) => source.kind === "spec").map((source) => source.title);
  const parts: string[] = [];
  if (papers.length) parts.push(`论文 ${papers.length} 篇：${papers.join("、")}`);
  if (specs.length) parts.push(`协议 ${specs.length} 部：${specs.join("、")}`);
  if (!parts.length) return "尚未收录文献——从论文页分组或上方 arXiv 按钮添加。";
  return parts.join("　");
});
watch(selected, () => {
  emit("selected", selected.value);
  chosenSources.value = null;
  showArxivLinks.value = false;
  arxivLinks.value = "";
  linkError.value = "";
  documentQuery.value = "";
  question.value = active.value?.question ?? "";
  noteSource.value = props.currentSource ?? "";
  menuOpenId.value = "";
  deletingId.value = "";
});

onBeforeUnmount(() => {
  window.clearTimeout(cardClickTimer);
});

onMounted(async () => {
  try {
    notebooks.value = await loadPaperNotebooks<Notebook>();
    // NotebookLM-style: the landing grid always shows first; a notebook
    // opens when its card is clicked.
    selected.value = "";
    loaded.value = true;
    noteSource.value = props.currentSource ?? "";
  } catch {
    error.value = "无法读取专题文献库数据。";
  }
});

async function addArxivLinks() {
  const id = active.value?.id;
  if (!id || queuingLinks.value) return;
  const ids = [...new Set(arxivLinks.value.trim().split(/[\s,，]+/u).filter(Boolean))];
  if (!ids.length) return;
  queuingLinks.value = true;
  linkError.value = "";
  try {
    const notebook = await queueNotebookPapers(id, null, ids.map(arxivId => ({ arxivId, title: "" })));
    putNotebook(notebook);
    if (id === selected.value) arxivLinks.value = "";
    emit("notebook-queued", notebook, ids);
  } catch (cause) {
    if (id === selected.value) linkError.value = String(cause);
  } finally {
    queuingLinks.value = false;
  }
}

async function save(notebook: Notebook) {
  if (saving.value) return false;
  saving.value = true;
  const payload = { ...notebook, updatedAt: Date.now() };
  try {
    await invoke("save_paper_notebook", { notebook: payload });
    putNotebook(payload);
    error.value = "";
    return true;
  } catch {
    error.value = "无法保存专题文献库，请检查应用存储空间。";
    return false;
  } finally {
    saving.value = false;
  }
}

async function create() {
  const title = newTitle.value.trim();
  if (!loaded.value || !title) return;
  const notebook = {
    id: crypto.randomUUID(),
    title,
    question: "",
    sources: [],
    notes: [],
    emoji: EMOJI_POOL[notebooks.value.length % EMOJI_POOL.length],
  };
  if (await save(notebook)) {
    selected.value = notebook.id;
    newTitle.value = "";
  }
}

function update(change: Partial<Notebook>) {
  return active.value && !importing.value ? save({ ...active.value, ...change }) : Promise.resolve(false);
}

function exportMarkdown() {
  const notebook = active.value;
  if (!notebook) return;
  const lines = [
    `# ${notebook.title}`, "", notebook.question, "", "## 来源", "",
    ...notebook.sources.map((id) => `- ${sources.value.find((source) => source.id === id)?.title ?? id}`),
    "", "## 证据笔记", "",
    ...notebook.notes.flatMap((note) => [
      `### ${note.title}${note.page ? ` · PDF 第 ${note.page} 页` : ""}`,
      "", note.text, "",
      ...(note.citations ?? []).flatMap((citation) => [
        `- [${citation.label}] ${citation.title}${citation.page ? ` · PDF 第 ${citation.page} 页` : ""}${citation.section ? ` · ${citation.section}` : ""}`,
        "", `> ${citation.excerpt.replace(/\n/g, "\n> ")}`, "",
      ]),
    ]),
  ];
  const url = URL.createObjectURL(new Blob([lines.join("\n")], { type: "text/markdown;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = `${notebook.title.replace(/[\\/:*?"<>|]/g, "_")}.md`;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
</script>

<template>
  <main class="topic-library-page" aria-labelledby="notebook-title">
    <header class="workspace-bar">
      <nav v-if="!active" class="landing-tabs" role="tablist" aria-label="专题库视图">
        <button type="button" role="tab" :aria-selected="landingTab === 'topics'"
          @click="landingTab = 'topics'">我的专题<span v-if="loaded" class="count">{{ notebooks.length }}</span></button>
        <button type="button" role="tab" :aria-selected="landingTab === 'notebooklm'"
          @click="landingTab = 'notebooklm'">NotebookLM<span v-if="remoteListed" class="count">{{ remoteNotebooks.length }}</span></button>
      </nav>
      <h2 v-else id="notebook-title">我的专题<span v-if="loaded" class="count">{{ notebooks.length }}</span></h2>
      <form v-if="!active && landingTab === 'topics'" class="controls" @submit.prevent="create">
        <input v-model="newTitle" aria-label="新专题名称" placeholder="新专题名称" required />
        <button :disabled="!loaded || saving || queuingLinks">＋ 新建专题</button>
      </form>
      <button type="button" @click="emit('close')">返回阅读</button>
    </header>
    <p v-if="error" class="error" role="alert">{{ error }}</p>

    <!-- NotebookLM tab: the remote account listing, mirrored grid. -->
    <section v-if="!active && landingTab === 'notebooklm'" class="library-landing" aria-label="NotebookLM 笔记本">
      <div class="library-toolbar">
        <input v-model="libraryQuery" type="search" aria-label="搜索 NotebookLM 笔记本" placeholder="搜索笔记本" />
        <button type="button" :disabled="remoteLoading" @click="void refreshRemoteNotebooks()"
          data-role="refresh-notebooks">
          {{ remoteLoading ? "正在读取笔记本列表…" : "刷新列表" }}
        </button>
        <button type="button" :disabled="remoteLoggingIn || remoteLoading" @click="void signInRemote()"
          data-role="login-notebooklm">
          {{ remoteLoggingIn ? "等待 Google 登录…" : "登录 NotebookLM" }}
        </button>
      </div>
      <p v-if="remoteLoggingIn" role="status">请在打开的浏览器窗口完成 Google 登录，成功后将自动加载笔记本。</p>
      <p v-if="remoteError" class="error-inline" role="alert">{{ remoteError }}</p>
      <p v-else-if="remoteLoading" role="status">正在读取 NotebookLM 笔记本…</p>
      <div v-else-if="visibleRemoteNotebooks.length" class="library-body grid">
        <article v-for="item in visibleRemoteNotebooks" :key="item.id" class="notebook-card remote"
          :data-notebook-id="item.id"
          @click="openRemoteNotebook(item)">
          <div class="card-open" :title="`${item.title}（单击在研究助手中打开）`">
            <span class="card-emoji" aria-hidden="true">📓</span>
            <strong>{{ item.title || item.id }}</strong>
            <p class="card-meta">NotebookLM · {{ item.id.slice(0, 8) }}</p>
          </div>
        </article>
      </div>
      <div v-else-if="remoteListed" class="empty">
        <h3>账号里没有可用的笔记本</h3>
        <p>点击「登录 NotebookLM」后，再点击「刷新列表」重新读取。</p>
      </div>
      <p v-else role="status">正在加载…</p>
    </section>

    <section v-if="!active && landingTab === 'topics'" class="library-landing" aria-label="我的专题">
      <div v-if="notebooks.length" class="library-toolbar">
        <input v-model="libraryQuery" type="search" aria-label="搜索专题" placeholder="搜索专题" />
        <div class="view-toggle" role="group" aria-label="视图切换">
          <button type="button" :aria-pressed="libraryView === 'grid'" title="网格视图"
            @click="libraryView = 'grid'">▦</button>
          <button type="button" :aria-pressed="libraryView === 'list'" title="列表视图"
            @click="libraryView = 'list'">☰</button>
        </div>
      </div>
      <div v-if="visibleNotebooks.length" class="library-body" :class="libraryView">
        <article v-for="item in visibleNotebooks" :key="item.id" class="notebook-card"
          @click="onCardClick(item)" @dblclick="onCardDblclick(item)">
          <div class="card-top">
            <span class="card-emoji" aria-hidden="true">{{ emojiFor(item) }}</span>
            <div class="card-menu" @click.stop>
              <button type="button" :aria-label="`专题菜单 ${item.title}`" :aria-expanded="menuOpenId === item.id"
                @click="toggleMenu(item.id)">⋯</button>
              <div v-if="menuOpenId === item.id" class="card-menu-pop">
                <button type="button" @click="startRename(item)">重命名</button>
                <button type="button" @click="openNotebook(item.id)">管理文献</button>
                <button v-if="deletingId !== item.id" type="button" class="danger"
                  @click="requestDelete(item.id)">删除</button>
                <button v-else type="button" class="danger confirm"
                  @click="removeNotebook(item.id)">确认删除？</button>
              </div>
            </div>
          </div>
          <button v-if="renamingId !== item.id" type="button" class="card-open"
            :title="`${item.title}（单击管理文献，双击进入研究助手）`"
            @click.stop="onCardClick(item)" @dblclick.stop="onCardDblclick(item)">
            <strong>{{ item.title }}</strong>
            <p class="card-meta">{{ formatDate(item.updatedAt) }} · {{ item.sources.length }} 个来源</p>
          </button>
          <form v-else class="card-open" @submit.prevent="commitRename" @click.stop>
            <input :ref="setRenameInput" v-model="renameDraft" aria-label="专题名称"
              @blur="cancelRename" @keydown.esc.prevent="cancelRename" />
          </form>
        </article>
      </div>
      <p v-else-if="libraryQuery" class="empty-hint" role="status">没有匹配的专题。</p>
      <div v-else-if="loaded" class="empty">
        <h3>创建一个研究专题</h3>
        <p>把相关论文和协议放在一起，写一段简介，方便随时回来提问。</p>
      </div>
      <p v-else role="status">正在读取专题…</p>
    </section>

    <div v-else-if="active" class="notebook-content">
      <div class="crumb-row">
        <button type="button" class="crumb" @click="backToLibrary">← 返回我的专题</button>
      </div>
      <div class="notebook-heading">
        <h3>{{ active.title }}</h3>
        <div class="notebook-actions">
          <button type="button" :disabled="queuingLinks" @click="emit('discover', active.id)">搜索 arXiv 添加</button>
          <button type="button" :aria-expanded="showArxivLinks" :disabled="queuingLinks"
            @click="showArxivLinks = !showArxivLinks">粘贴 arXiv 编号或链接</button>
          <button v-if="availableSources.length" type="button" :disabled="!researchSources.length"
            @click="emit('research', researchSources, active.id)">用专题文献提问</button>
          <button v-if="availableSources.length" type="button" :disabled="!researchSources.length"
            title="多智能体分篇细读后汇总对比"
            @click="emit('team', active.id, researchSources)">协同研读</button>
          <button type="button" @click="exportMarkdown">导出 Markdown</button>
        </div>
      </div>
      <form v-if="showArxivLinks" class="import-status" @submit.prevent="addArxivLinks">
        <label>arXiv 编号或链接
          <textarea v-model="arxivLinks" rows="2" :disabled="queuingLinks"
            placeholder="每行一个，例如 2310.11036 或 https://arxiv.org/abs/2212.12817" required />
        </label>
        <button :disabled="queuingLinks || !arxivLinks.trim()">添加并导入</button>
        <p v-if="linkError" class="error-inline" role="alert">{{ linkError }}</p>
      </form>
      <section v-if="active.pendingPapers?.length || importing || importErrors?.[active.id]" class="import-status"
        aria-label="论文导入">
        <h4>论文导入</h4>
        <p v-if="importing" role="status">正在导入专题文献…</p>
        <p v-if="importErrors?.[active.id]" role="alert">{{ importErrors[active.id] }}</p>
        <button v-if="active.pendingPapers?.length && !importing" type="button"
          @click="emit('retry-import', active.id, active.pendingPapers.map(item => item.arxivId))">继续导入</button>
        <ul v-if="active.pendingPapers?.length">
          <li v-for="item in active.pendingPapers" :key="item.arxivId">
            <strong>{{ item.title || item.arxivId }}</strong>
            <span v-if="item.error" class="error-inline">{{ item.error }}</span>
            <span v-else>待导入</span>
            <button v-if="item.error && !importing" type="button"
              @click="emit('retry-import', active.id, [item.arxivId])">重试</button>
          </li>
        </ul>
      </section>
      <section v-if="availableSources.length" class="document-shelf" aria-labelledby="shelf-title">
        <div class="shelf-heading">
          <h4 id="shelf-title">专题文献 · {{ availableSources.length }}</h4>
          <input v-model="documentQuery" type="search" aria-label="搜索专题文献" placeholder="搜索标题或作者" />
        </div>
        <p v-if="!visibleDocuments.length" role="status">没有匹配的专题文献。</p>
        <p>本轮问答已选 {{ researchSources.length }} 篇</p>
        <div class="document-grid">
          <div v-for="source in visibleDocuments" :key="source.id" class="document-cell">
            <button class="document-card" type="button" @click="emit('open-source', source.id)">
              <span>{{ source.kind === "paper" ? "论文" : "协议" }}</span>
              <strong>{{ source.title }}</strong>
            </button>
            <label><input type="checkbox" :checked="researchSources.includes(source.id)"
              @change="toggleResearchSource(source.id, ($event.target as HTMLInputElement).checked)" /> 本轮使用</label>
          </div>
        </div>
      </section>
      <section class="library-brief" aria-labelledby="brief-title">
        <form @submit.prevent="update({ question: question.trim() })">
          <h4 id="brief-title">文献库说明</h4>
          <label class="visually-hidden" for="brief-input">文献库说明</label>
          <textarea id="brief-input" v-model="question" rows="2" :disabled="saving"
            placeholder="一两句话介绍本专题库的主要内容" />
          <button :disabled="saving || importing || question.trim() === active.question">保存说明</button>
        </form>
        <p class="brief-summary">
          {{ briefSummary }}
        </p>
      </section>
    </div>
  </main>
</template>

<style scoped>
.topic-library-page {
  display: flex;
  flex: 1;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--panel);
  color: var(--fg);
}
.workspace-bar, .notebook-heading, .source { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.workspace-bar { padding: 14px 24px; border-bottom: 1px solid var(--line); }
.landing-tabs { display: flex; gap: 6px; }
.landing-tabs button { border: 1px solid transparent; background: none; padding: 7px 14px; border-radius: 8px; font-weight: 500; }
.landing-tabs button[aria-selected="true"] { border-color: var(--line); background: var(--bg-hover); }
.landing-tabs button:hover { border-color: var(--line); }
h2, h3, h4 { margin: 0; overflow-wrap: anywhere; }
h2 { font-size: 18px; }
h3 { font-size: clamp(22px, 3vw, 31px); }
h4 { font-size: 16px; }
.count { margin-left: 8px; color: var(--muted); font-size: 14px; font-weight: 400; }
.controls { display: flex; gap: 8px; }
.controls input { width: 200px; }
.library-landing { flex: 1; overflow: auto; padding: clamp(16px, 3vw, 34px); }
.library-toolbar { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 18px; }
.library-toolbar input[type="search"] { width: min(320px, 100%); padding: 8px 12px; border: 1px solid var(--line); border-radius: 9px; background: var(--panel); }
.view-toggle { display: flex; gap: 4px; }
.view-toggle button { padding: 6px 10px; }
.view-toggle button[aria-pressed="true"] { border-color: var(--accent); background: var(--accent-soft); color: var(--accent); }
.library-body { display: grid; gap: 14px; }
.library-body.grid { grid-template-columns: repeat(auto-fill, minmax(min(100%, 225px), 1fr)); }
.library-body.list { grid-template-columns: minmax(0, 1fr); }
.notebook-card { position: relative; display: flex; flex-direction: column; gap: 8px; padding: 14px; border: 1px solid var(--line); border-radius: 12px; background: var(--panel); }
.notebook-card:hover { border-color: var(--accent); }
.card-top { display: flex; align-items: flex-start; justify-content: space-between; gap: 8px; }
.card-emoji { font-size: 26px; line-height: 1; }
.card-menu { position: relative; }
.card-menu > button { padding: 2px 9px; font-size: 15px; line-height: 1.4; }
.card-menu-pop { position: absolute; right: 0; top: calc(100% + 4px); z-index: 5; display: grid; min-width: 128px; padding: 4px; gap: 2px; border: 1px solid var(--line); border-radius: 9px; background: var(--panel); box-shadow: 0 6px 18px rgb(0 0 0 / 18%); }
.card-menu-pop button { text-align: left; border: 0; background: none; padding: 7px 10px; border-radius: 6px; }
.card-menu-pop button:hover { background: var(--bg-hover); }
.card-menu-pop .danger { color: var(--danger); }
.card-menu-pop .danger.confirm { font-weight: 600; }
.card-open { display: grid; align-content: start; gap: 8px; flex: 1; padding: 0; border: 0; background: none; text-align: left; cursor: pointer; }
.card-open strong { font-size: 17px; overflow-wrap: anywhere; }
.card-meta { margin: 0; color: var(--muted); font-size: 13px; }
.card-open form input, .card-open input { width: 100%; padding: 5px 8px; border: 1px solid var(--accent); border-radius: 7px; background: var(--panel); font: inherit; }
.empty-hint { color: var(--muted); }
.crumb-row { margin-bottom: 10px; }
.crumb { border: 0; background: none; padding: 4px 0; color: var(--muted); cursor: pointer; }
.crumb:hover { color: var(--accent); }
.notebook-content { padding: clamp(16px, 3vw, 38px); overflow: auto; }
.notebook-actions { display: flex; flex-wrap: wrap; gap: 8px; }
.notebook-heading { flex-wrap: wrap; margin-bottom: 24px; }
.import-status { border: 1px solid var(--line); border-radius: 8px; padding: 12px; margin-bottom: 18px; }
.import-status li { margin-top: 6px; overflow-wrap: anywhere; }
.import-status li span, .import-status li button { margin-inline-start: 8px; }
.error-inline { color: var(--danger); }
.document-shelf { margin-bottom: 24px; }
.shelf-heading { display: flex; justify-content: space-between; align-items: baseline; flex-wrap: wrap; gap: 8px; }
.shelf-heading input { max-width: 100%; padding: 7px 10px; border: 1px solid var(--line); border-radius: 7px; background: var(--panel); }
.document-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 205px), 1fr)); gap: 12px; margin-top: 10px; }
/* 每格等高：卡片拉伸填满格子，勾选框统一钉在格底，整行对齐。 */
.document-cell { display: flex; flex-direction: column; gap: 8px; min-width: 0; }
.document-cell .document-card { flex: 1; }
.document-cell label { display: flex; align-items: center; gap: 7px; margin: 0; font-size: 13px; cursor: pointer; }
.document-card { width: 100%; display: grid; align-content: start; gap: 8px; min-height: 92px; padding: 14px; border-color: var(--line); text-align: left; overflow-wrap: anywhere; box-shadow: 0 1px 3px rgb(0 0 0 / 8%), 0 1px 2px rgb(0 0 0 / 6%); transition: box-shadow .18s ease, transform .18s ease, border-color .18s ease, background .18s ease; }
.document-card:hover { border-color: var(--accent); background: var(--bg-hover); box-shadow: 0 8px 20px rgb(0 0 0 / 14%), 0 3px 8px rgb(0 0 0 / 10%); transform: translateY(-2px); }
@media (prefers-reduced-motion: reduce) {
  .document-card { transition: none; }
  .document-card:hover { transform: none; }
}
.document-card span { color: var(--muted); font-size: 12px; }
.notebook-main { display: grid; gap: 18px; min-width: 0; }
.notebook-main > form { min-width: 0; margin: 0; padding: 16px; border: 1px solid var(--line); border-radius: 10px; }
label { display: block; font-weight: 500; }
.library-brief { min-width: 0; margin: 0; padding: 16px; border: 1px solid var(--line); border-radius: 10px; }
.library-brief h4 { margin-bottom: 4px; }
.brief-summary { margin: 0; color: var(--muted); overflow-wrap: anywhere; }
.visually-hidden { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
textarea, select, .controls input { box-sizing: border-box; }
textarea, select { display: block; width: 100%; margin: 6px 0 12px; }
textarea { resize: vertical; }
button, input, textarea, select { font: inherit; color: inherit; }
button, .controls input, textarea, select { padding: 7px 10px; border: 1px solid var(--line); border-radius: 7px; background: var(--panel); }
button { cursor: pointer; }
button:disabled { cursor: default; opacity: .62; }
form button { background: var(--accent); border-color: var(--accent); color: var(--on-accent); }
.empty { padding: 12vh 24px 24px; text-align: center; }
.empty p { color: var(--muted); }
.error { margin: 0; padding: 8px 24px; color: var(--danger); }
@media (max-width: 800px) {
  .workspace-bar { flex-wrap: wrap; }
}
</style>
