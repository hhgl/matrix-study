<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { loadPaperNotebooks, queueNotebookPapers, type Course, type PaperNotebook as Notebook } from "../api";
import { renderMarkdown } from "../lib/renderMarkdown";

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
  research: [sourceIds: string[], notebookId: string, question: string];
  "open-source": [id: string, page?: number, section?: string];
}>();

const notebooks = ref<Notebook[]>([]);
const selected = ref("");
const newTitle = ref("");
const noteText = ref("");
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
const active = computed(() => notebooks.value.find((item) => item.id === selected.value));
const importing = computed(() => props.importingNotebooks?.includes(selected.value) ?? false);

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
  return chosenSources.value === null ? (ids.length <= 8 ? ids : [])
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

watch(() => active.value?.question, (value) => { question.value = value ?? ""; });
watch(selected, () => {
  emit("selected", selected.value);
  chosenSources.value = null;
  showArxivLinks.value = false;
  arxivLinks.value = "";
  linkError.value = "";
  documentQuery.value = "";
  question.value = active.value?.question ?? "";
  noteText.value = "";
  noteSource.value = props.currentSource ?? "";
});

onMounted(async () => {
  try {
    notebooks.value = await loadPaperNotebooks<Notebook>();
    const initial = notebooks.value.find(item => item.id === props.initialNotebookId);
    selected.value = initial?.id ?? notebooks.value[0]?.id ?? "";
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
  try {
    await invoke("save_paper_notebook", { notebook });
    putNotebook(notebook);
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
  const notebook = { id: crypto.randomUUID(), title, question: "", sources: [], notes: [] };
  if (await save(notebook)) {
    selected.value = notebook.id;
    newTitle.value = "";
  }
}

function update(change: Partial<Notebook>) {
  return active.value && !importing.value ? save({ ...active.value, ...change }) : Promise.resolve(false);
}

async function toggleSource(id: string, input: HTMLInputElement) {
  if (!active.value) return;
  const ids = active.value.sources.filter((source) => source !== id);
  if (input.checked) ids.push(id);
  if (!await update({ sources: ids })) input.checked = active.value?.sources.includes(id) ?? false;
}

async function addNote() {
  const notebook = active.value;
  const course = sources.value.find((item) => item.id === noteSource.value);
  const text = noteText.value.trim();
  if (!notebook || !course || !notebook.sources.includes(course.id) || !text) return;
  const page = course.id === props.currentSource && course.kind === "paper" ? props.currentPage : undefined;
  const note = { id: crypto.randomUUID(), sourceId: course.id, title: course.title, page, text };
  if (await update({ notes: [...notebook.notes, note] })) noteText.value = "";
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
      <h2 id="notebook-title">专题文献库</h2>
      <button type="button" @click="emit('close')">返回阅读</button>
    </header>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <div class="workspace">
      <aside class="notebook-sidebar" aria-label="专题列表">
        <form class="controls" @submit.prevent="create">
          <input v-model="newTitle" aria-label="新专题名称" placeholder="新专题名称" required />
          <button :disabled="!loaded || saving || queuingLinks">创建专题</button>
        </form>
        <nav v-if="notebooks.length" aria-label="我的专题">
          <button v-for="item in notebooks" :key="item.id" type="button" class="notebook-link"
            :aria-current="selected === item.id ? 'true' : undefined" :disabled="saving || queuingLinks"
            @click="selected = item.id">{{ item.title }}</button>
        </nav>
      </aside>
      <div v-if="active" class="notebook-content">
        <div class="notebook-heading">
          <h3>{{ active.title }}</h3>
          <div class="notebook-actions">
            <button type="button" :disabled="queuingLinks" @click="emit('discover', active.id)">搜索 arXiv 添加</button>
            <button type="button" :aria-expanded="showArxivLinks" :disabled="queuingLinks"
              @click="showArxivLinks = !showArxivLinks">粘贴 arXiv 编号或链接</button>
            <button v-if="availableSources.length" type="button" :disabled="!researchSources.length"
              @click="emit('research', researchSources, active.id, active.question)">用专题文献提问</button>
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
          <p>本轮问答已选 {{ researchSources.length }} / 8 篇</p>
          <div class="document-grid">
            <div v-for="source in visibleDocuments" :key="source.id">
              <button class="document-card" type="button" @click="emit('open-source', source.id)">
                <span>{{ source.kind === "paper" ? "论文" : "协议" }}</span>
                <strong>{{ source.title }}</strong>
              </button>
              <label><input type="checkbox" :checked="researchSources.includes(source.id)"
                :disabled="researchSources.length >= 8 && !researchSources.includes(source.id)"
                @change="toggleResearchSource(source.id, ($event.target as HTMLInputElement).checked)" /> 本轮使用</label>
            </div>
          </div>
        </section>
        <div class="notebook-columns">
          <div class="notebook-main">
            <form @submit.prevent="update({ question: question.trim() })">
              <label>研究问题
                <textarea v-model="question" rows="2" :disabled="saving" />
              </label>
              <button :disabled="saving || importing || question.trim() === active.question">保存研究问题</button>
            </form>
            <section class="evidence" aria-labelledby="evidence-title">
              <h4 id="evidence-title">证据笔记</h4>
              <form v-if="availableSources.length" @submit.prevent="addNote">
                <label>笔记来源
                  <select v-model="noteSource" required>
                    <option value="" disabled>选择来源</option>
                    <option v-for="source in availableSources"
                      :key="source.id" :value="source.id">{{ source.title }}</option>
                  </select>
                </label>
                <label>笔记内容
                  <textarea v-model="noteText" :disabled="saving" rows="3" required />
                </label>
                <button :disabled="saving || importing">保存笔记</button>
              </form>
              <p v-if="!active.notes.length && !availableSources.length">添加论文或协议后，即可保存带来源的笔记。</p>
              <article v-for="note in active.notes" :key="note.id">
                <button v-if="note.sourceId" type="button" :disabled="!sources.some((source) => source.id === note.sourceId)"
                  @click="emit('open-source', note.sourceId, note.page)">
                  {{ note.title }}{{ note.page ? ` · PDF 第 ${note.page} 页` : "" }}
                </button>
                <strong v-else>{{ note.title }}</strong>
                <p v-if="note.sourceId">{{ note.text }}</p>
                <div v-else class="research-note" v-html="renderMarkdown(note.text)" />
                <details v-for="citation in note.citations" :key="citation.label">
                  <summary>{{ citation.label }} · {{ citation.title }}</summary>
                  <blockquote>{{ citation.excerpt }}</blockquote>
                  <button type="button" :disabled="!sources.some(({ id }) => id === citation.sourceId)"
                    @click="emit('open-source', citation.sourceId, citation.page ?? undefined, citation.section ?? undefined)">
                    {{ citation.section && sources.find(({ id }) => id === citation.sourceId)?.kind === "spec"
                      ? `打开条款 ${citation.section}` : citation.page ? `打开 PDF 第 ${citation.page} 页` : "打开原文" }}
                  </button>
                </details>
              </article>
            </section>
          </div>
          <fieldset :disabled="saving || importing">
            <legend>管理来源</legend>
            <p v-if="!sources.length">先从论文库导入论文或协议。</p>
            <div v-for="source in sources" :key="source.id" class="source">
              <label>
                <input type="checkbox" :checked="active.sources.includes(source.id)"
                  @change="toggleSource(source.id, $event.target as HTMLInputElement)" />
                {{ source.title }}
              </label>
              <button v-if="active.sources.includes(source.id)" type="button"
                @click="emit('open-source', source.id)">阅读</button>
            </div>
          </fieldset>
        </div>
      </div>
      <div v-else class="empty">
        <p v-if="!loaded && !error" role="status">正在读取专题…</p>
        <template v-else-if="loaded">
          <h3>创建一个研究专题</h3>
          <p>把相关论文和协议放在一起，记录研究问题和可回跳的证据。</p>
        </template>
      </div>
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
h2, h3, h4 { margin: 0; overflow-wrap: anywhere; }
h2 { font-size: 18px; }
h3 { font-size: clamp(22px, 3vw, 31px); }
h4 { font-size: 16px; }
.workspace { display: grid; grid-template-columns: minmax(170px, 22%) minmax(0, 1fr); flex: 1; min-height: 0; }
.notebook-sidebar, .notebook-content, .empty { overflow: auto; }
.notebook-sidebar { padding: 20px 16px; background: var(--panel); border-right: 1px solid var(--line); }
.controls, nav { display: grid; gap: 8px; }
nav { margin-top: 18px; }
.notebook-link { text-align: left; overflow-wrap: anywhere; }
.notebook-link[aria-current] { border-color: var(--accent); background: var(--accent-soft); color: var(--accent); font-weight: 600; }
.notebook-content { padding: clamp(16px, 3vw, 38px); }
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
.document-card { width: 100%; display: grid; align-content: start; gap: 8px; min-height: 92px; padding: 14px; border-color: var(--line); text-align: left; overflow-wrap: anywhere; }
.document-card:hover { border-color: var(--accent); background: var(--bg-hover); }
.document-card span { color: var(--muted); font-size: 12px; }
.notebook-columns { display: grid; grid-template-columns: minmax(0, 1fr) minmax(190px, 31%); align-items: start; gap: 20px; }
.notebook-main { display: grid; gap: 18px; min-width: 0; }
.notebook-main > form, .evidence, fieldset { min-width: 0; margin: 0; padding: 16px; border: 1px solid var(--line); border-radius: 10px; }
legend { padding: 0 5px; font-weight: 600; }
label { display: block; font-weight: 500; }
.source { padding: 8px 0; overflow-wrap: anywhere; }
.source + .source, article { border-top: 1px solid var(--line); }
article { margin-top: 14px; padding-top: 12px; }
.research-note { overflow: auto; overflow-wrap: anywhere; }
article p { white-space: pre-wrap; overflow-wrap: anywhere; }
textarea, select, .controls input { box-sizing: border-box; width: 100%; }
textarea, select { display: block; margin: 6px 0 12px; }
textarea { resize: vertical; }
button, input, textarea, select { font: inherit; color: inherit; }
button, .controls input, textarea, select { padding: 7px 10px; border: 1px solid var(--line); border-radius: 7px; background: var(--panel); }
button { cursor: pointer; }
button:disabled { cursor: default; opacity: .62; }
form button { background: var(--accent); border-color: var(--accent); color: var(--on-accent); }
.evidence form { margin-top: 14px; }
.empty { padding: 12vh 24px 24px; text-align: center; }
.empty p, .evidence > p { color: var(--muted); }
.error { margin: 0; padding: 8px 24px; color: var(--danger); }
@media (max-width: 800px) {
  .notebook-columns { grid-template-columns: minmax(0, 1fr); }
  fieldset { grid-row: 1; }
}
@media (max-width: 560px) {
  .workspace { grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr); }
  .notebook-sidebar { max-height: 24vh; border-right: 0; border-bottom: 1px solid var(--line); }
  .controls { grid-template-columns: minmax(0, 1fr) auto; }
}
</style>
