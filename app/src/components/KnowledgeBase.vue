<script setup lang="ts">
// 「知识库」页签：精读过的句子自动归到这里，按句型和词汇索引，能搜、能回到论文、
// 能导出成 Obsidian 文件夹。卡片本身是唯一的数据；句型/词汇是现算的视图。
import { computed, ref, watch } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useCoursesStore } from "../stores/courses";
import { useReadingsStore } from "../stores/readings";
import type { ReadingCard } from "../api";
import ReadingPanel from "./ReadingPanel.vue";
import SpeakButton from "./SpeakButton.vue";

const props = defineProps<{
  /** The paper whose tab is open; 「仅本篇」 lists only its cards. */
  paperId: string;
}>();

const emit = defineEmits<{
  (e: "jump", courseId: string, page: number): void;
}>();

type View = "patterns" | "words" | "all";
const view = ref<View>("patterns");
const readings = useReadingsStore();
const courses = useCoursesStore();

const READY = (card: ReadingCard) => ({ status: "ready" as const, reading: card.reading, error: "" });
const currentId = ref<number | null>(null);
const current = computed(() => readings.cards.find((c) => c.id === currentId.value) ?? null);

/** Every saved sentence says which paper it came from, by title rather than folder id. */
const titleOf = (courseId: string) => courses.courses.find((c) => c.id === courseId)?.title ?? courseId;
const sourceOf = (card: ReadingCard) =>
  `${titleOf(card.courseId)}${card.section ? ` · ${card.section}` : ""} · 第 ${card.pdfPage} 页`;

const searchInput = ref(readings.query);

// Pulled when the tab opens or the paper changes; the backend filters, so a
// search just asks again with the words.
watch(() => props.paperId, () => void readings.load(props.paperId), { immediate: true });

function openCard(card: ReadingCard) {
  currentId.value = card.id;
}
function closeCard() {
  currentId.value = null;
}
async function search() {
  await readings.setQuery(searchInput.value);
}
async function clearSearch() {
  searchInput.value = "";
  await readings.setQuery("");
}
async function toggleScope(event: Event) {
  await readings.setScope((event.target as HTMLInputElement).checked ? "paper" : "all");
}
async function removeCurrent() {
  if (!current.value) return;
  await readings.remove(current.value.id);
  closeCard();
}
function back(card: ReadingCard) {
  emit("jump", card.courseId, card.pdfPage);
}

async function exportVault() {
  const dir = await open({ directory: true, multiple: false, title: "选择 Obsidian 库的位置" });
  if (!dir) return;
  await readings.exportTo(dir);
}
</script>

<template>
  <section class="kb" data-knowledge-base>
    <header class="kb-head">
      <div class="row">
        <h2>英语句库</h2>
        <span v-if="readings.loaded && !readings.error" class="counts" data-role="kb-counts">
          {{ readings.cards.length }} 句 · {{ readings.patterns.length }} 个句型 · {{ readings.words.length }} 个词
        </span>
        <label class="scope">
          <input type="checkbox" data-action="scope-paper" :checked="readings.scope === 'paper'" @change="toggleScope" />
          仅本篇
        </label>
        <div class="search">
          <input
            v-model="searchInput"
            type="search"
            placeholder="搜原句、译文、术语或句型…"
            data-role="kb-search"
            @keydown.enter.prevent="search"
          />
          <button v-if="searchInput" type="button" class="chip" data-action="clear-search" @click="clearSearch">清空</button>
        </div>
        <button type="button" class="chip" data-action="export-obsidian" :disabled="readings.exportState.status === 'working'" @click="exportVault">
          {{ readings.exportState.status === "working" ? "正在导出…" : "导出到 Obsidian" }}
        </button>
      </div>
      <p v-if="readings.exportState.message" class="export-msg" :class="readings.exportState.status" data-role="kb-export-msg">
        {{ readings.exportState.message }}
        <button v-if="readings.exportState.status === 'done'" type="button" class="chip" data-action="reveal-export" @click="revealItemInDir(readings.lastExportDir)">
          在 Finder 中显示
        </button>
      </p>
    </header>

    <p v-if="readings.loading && !readings.loaded" class="state" data-role="kb-loading">正在打开知识库…</p>
    <p v-else-if="readings.error" class="state error" data-role="kb-error">
      {{ readings.error }}
      <button type="button" class="chip" data-action="retry-kb" @click="readings.load(paperId)">重试</button>
    </p>
    <p v-else-if="!readings.cards.length" class="state empty" data-role="kb-empty">
      {{ readings.query.trim() ? "没有匹配的句子。" : "回到「论文」划选一个句子，点浮条上的「精读」。精读过的句子会自动存到这里，按句型和词汇归好。" }}
    </p>

    <div v-else class="kb-body">
      <nav class="kb-nav" role="tablist">
        <button type="button" role="tab" data-action="kb-view-patterns" :class="{ active: view === 'patterns' }" :aria-selected="view === 'patterns'" @click="view = 'patterns'; closeCard()">
          句型 <span>{{ readings.patterns.length }}</span>
        </button>
        <button type="button" role="tab" data-action="kb-view-words" :class="{ active: view === 'words' }" :aria-selected="view === 'words'" @click="view = 'words'; closeCard()">
          词汇 <span>{{ readings.words.length }}</span>
        </button>
        <button type="button" role="tab" data-action="kb-view-all" :class="{ active: view === 'all' }" :aria-selected="view === 'all'" @click="view = 'all'; closeCard()">
          全部句子 <span>{{ readings.cards.length }}</span>
        </button>
      </nav>

      <div class="kb-list">
        <template v-if="view === 'patterns'">
          <section v-for="group in readings.patterns" :key="group.pattern" class="group" data-role="pattern-group">
            <h3><code>{{ group.pattern }}</code><span class="n">{{ group.cards.length }} 句</span></h3>
            <ul>
              <li v-for="card in group.cards" :key="card.id">
                <button type="button" class="example" :class="{ current: card.id === currentId }" data-action="open-card" @click="openCard(card)">{{ card.sentence }}</button>
                <span class="src">{{ sourceOf(card) }}</span>
              </li>
            </ul>
          </section>
          <p v-if="readings.cards.length > readings.patterns.reduce((n, g) => n + g.cards.length, 0)" class="state">
            还有 {{ readings.cards.length - readings.patterns.reduce((n, g) => n + g.cards.length, 0) }} 句没有标句型，见「全部句子」。
          </p>
        </template>

        <template v-else-if="view === 'words'">
          <section v-for="group in readings.words" :key="group.word" class="group" data-role="word-group">
            <h3>
              <strong>{{ group.word }}</strong>
              <SpeakButton :text="group.word" />
              <span v-if="group.phonetic" class="phonetic" data-role="word-phonetic">{{ group.phonetic }}</span>
              <span v-if="group.pos" class="pos" :class="{ term: group.pos.toLowerCase() === 'term' }">{{ group.pos.toLowerCase() === "term" ? "术语" : group.pos }}</span>
              <span class="n">{{ group.cards.length }} 句</span>
            </h3>
            <p v-if="group.meanings.length" class="meanings">{{ group.meanings.join("；") }}</p>
            <ul>
              <li v-for="card in group.cards" :key="card.id">
                <button type="button" class="example" :class="{ current: card.id === currentId }" data-action="open-card" @click="openCard(card)">{{ card.sentence }}</button>
                <span class="src">{{ sourceOf(card) }}</span>
              </li>
            </ul>
          </section>
          <p v-if="!readings.words.length" class="state">这些句子没有标注术语或难词。</p>
        </template>

        <template v-else>
          <section class="group" data-role="all-group">
            <h3>全部句子<span class="n">{{ readings.cards.length }} 句</span></h3>
            <ul>
              <li v-for="card in readings.cards" :key="card.id">
                <button type="button" class="example" :class="{ current: card.id === currentId }" data-action="open-card" @click="openCard(card)">{{ card.sentence }}</button>
                <span class="src">{{ sourceOf(card) }}</span>
              </li>
            </ul>
          </section>
        </template>
      </div>

      <div v-if="current" class="kb-detail" data-role="kb-detail">
        <ReadingPanel
          tag="知识库"
          :sentence="current.sentence"
          :context="current.context"
          :page="current.pdfPage"
          :source="sourceOf(current)"
          :state="READY(current)"
          removable
          back-label="回到论文"
          @back="back(current)"
          @remove="removeCurrent"
        />
      </div>
      <p v-else class="kb-hint">点一句看它的精读。</p>
    </div>
  </section>
</template>

<style scoped>
.kb {
  display: flex;
  flex-direction: column;
  gap: 12px;
  height: 100%;
  min-height: 0;
  padding: 14px 18px 18px;
  color: var(--fg);
  font-size: 14px;
  line-height: 1.6;
}
.kb-head {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding-bottom: 10px;
  border-bottom: 1px solid var(--line);
}
.row {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
}
h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
}
.counts {
  font-size: 12px;
  color: var(--fg-dim);
}
.scope {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 12px;
  color: var(--fg-dim);
  cursor: pointer;
}
.search {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-left: auto;
}
.search input {
  width: 260px;
  font-size: 13px;
  padding: 5px 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg);
  color: var(--fg);
}
.chip {
  font-size: 12px;
  padding: 3px 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
  white-space: nowrap;
}
.chip:hover:not(:disabled) {
  color: var(--fg);
  background: var(--bg-hover);
}
.chip:disabled {
  opacity: 0.6;
  cursor: default;
}
.export-msg {
  margin: 0;
  font-size: 12px;
  color: var(--fg-dim);
}
.export-msg.error {
  color: var(--danger);
}
.state {
  margin: 0;
  color: var(--fg-dim);
}
.state.empty {
  padding: 28px 20px;
  border: 1px dashed var(--line);
  border-radius: 8px;
  text-align: center;
}
.state.error {
  color: var(--danger);
}
.kb-body {
  display: grid;
  grid-template-columns: minmax(300px, 42%) 1fr;
  gap: 16px;
  flex: 1;
  min-height: 0;
}
.kb-nav {
  grid-column: 1 / -1;
  display: flex;
  gap: 6px;
}
.kb-nav button {
  font-size: 13px;
  padding: 4px 12px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.kb-nav button.active {
  color: var(--accent);
  border-color: var(--accent);
  background: var(--accent-soft);
}
.kb-nav span {
  margin-left: 4px;
  font-size: 12px;
  opacity: 0.8;
}
.kb-list {
  min-height: 0;
  overflow-y: auto;
  padding-right: 6px;
  border-right: 1px solid var(--line);
}
.group {
  margin-bottom: 14px;
}
.group h3 {
  display: flex;
  align-items: baseline;
  gap: 8px;
  margin: 0 0 6px;
  font-size: 13px;
  font-weight: 500;
}
.phonetic {
  color: var(--fg-dim);
  font-size: 12px;
  font-weight: 400;
}
.group h3 code {
  font-size: 13px;
  padding: 1px 8px;
  border-radius: 6px;
  background: var(--bg-elev);
  color: var(--accent);
}
.pos {
  font-size: 11px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg-dim);
}
.pos.term {
  color: var(--accent);
}
.n {
  font-size: 12px;
  color: var(--fg-dim);
}
.meanings {
  margin: 0 0 6px;
  font-size: 12px;
  color: var(--fg-dim);
}
.group ul {
  margin: 0;
  padding: 0;
  list-style: none;
}
.group li {
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding: 4px 8px;
  border-radius: 6px;
}
.group li:hover {
  background: var(--bg-hover);
}
.example {
  font-size: 13px;
  text-align: left;
  border: 0;
  background: transparent;
  color: var(--fg);
  cursor: pointer;
  line-height: 1.5;
}
.example:hover {
  color: var(--accent);
}
.example.current {
  color: var(--accent);
  font-weight: 500;
}
.src {
  font-size: 11px;
  color: var(--fg-dim);
}
.kb-detail {
  min-height: 0;
  overflow-y: auto;
  padding-left: 4px;
}
.kb-hint {
  align-self: start;
  margin: 0;
  color: var(--fg-dim);
}
</style>
