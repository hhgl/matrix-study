// 英语学习知识库：卡片是唯一的真相（后端 SQLite），句型/词汇索引从卡片现算。
// 搜索、移出、导出都走后端；这里只缓存当前列表，切页签或改条件时重新拉。
import { computed, ref } from "vue";
import { defineStore } from "pinia";
import {
  deleteReading,
  exportReadingsObsidian,
  listReadings,
  type ObsidianExportReport,
  type ReadingCard,
} from "../api";

export interface PatternGroup {
  /** The pattern as written on its first card. */
  pattern: string;
  cards: ReadingCard[];
}

export interface WordGroup {
  word: string;
  /** The first phonetic any card gave the word ("" when none did). */
  phonetic: string;
  pos: string;
  /** Every gloss the cards gave for this word, in order of appearance. */
  meanings: string[];
  cards: ReadingCard[];
}

export type ReadingsScope = "all" | "paper";

const normalize = (text: string) => text.trim().split(/\s+/).join(" ");
/** Case and whitespace differences do not make a different pattern. */
export const patternKey = (pattern: string) => normalize(pattern).toLowerCase();
export const wordKey = (word: string) => normalize(word).toLowerCase();

/** Patterns with their example cards; the pattern with the most examples comes first. */
export function groupPatterns(cards: ReadingCard[]): PatternGroup[] {
  const groups = new Map<string, PatternGroup>();
  for (const card of cards) {
    const pattern = normalize(card.reading.writing.pattern);
    if (!pattern) continue;
    const key = patternKey(pattern);
    const group = groups.get(key) ?? { pattern, cards: [] };
    group.cards.push(card);
    groups.set(key, group);
  }
  return [...groups.values()].sort(
    (a, b) => b.cards.length - a.cards.length || patternKey(a.pattern).localeCompare(patternKey(b.pattern)),
  );
}

/** Words with the cards that explain them; the word seen most comes first. */
export function groupWords(cards: ReadingCard[]): WordGroup[] {
  const groups = new Map<string, WordGroup>();
  for (const card of cards) {
    for (const w of card.reading.words) {
      const word = normalize(w.w);
      if (!word) continue;
      const key = wordKey(word);
      const group = groups.get(key) ?? { word, phonetic: "", pos: w.pos, meanings: [], cards: [] };
      if (!group.phonetic && w.phonetic?.trim()) group.phonetic = w.phonetic.trim();
      const meaning = normalize(w.meaning);
      if (meaning && !group.meanings.includes(meaning)) group.meanings.push(meaning);
      if (!group.cards.includes(card)) group.cards.push(card);
      groups.set(key, group);
    }
  }
  return [...groups.values()].sort((a, b) => b.cards.length - a.cards.length || wordKey(a.word).localeCompare(wordKey(b.word)));
}

/** What the store needs from the backend; tests swap in a fake. */
export interface ReadingsBackend {
  list(courseId: string | null, query: string | null): Promise<ReadingCard[]>;
  remove(id: number): Promise<boolean>;
  exportObsidian(dir: string, courseId: string | null): Promise<ObsidianExportReport>;
}

const defaultBackend: ReadingsBackend = {
  list: (courseId, query) => listReadings(courseId, query),
  remove: deleteReading,
  exportObsidian: exportReadingsObsidian,
};

const IDLE_EXPORT = { status: "idle", message: "" } as const;

export const useReadingsStore = defineStore("readings", () => {
  const cards = ref<ReadingCard[]>([]);
  const loaded = ref(false);
  const loading = ref(false);
  const error = ref("");
  const scope = ref<ReadingsScope>("all");
  const query = ref("");
  /** The paper whose tab is open; "paper" scope lists only its cards. */
  const paperId = ref<string | null>(null);
  const exportState = ref<{ status: "idle" | "working" | "done" | "error"; message: string }>({ ...IDLE_EXPORT });
  const lastExportDir = ref("");

  const patterns = computed(() => groupPatterns(cards.value));
  const words = computed(() => groupWords(cards.value));

  let backend = defaultBackend;
  /** Only the newest load may write; an older answer that arrives late is dropped. */
  let seq = 0;

  function bindBackend(next: ReadingsBackend) {
    backend = next;
  }

  async function load(paper: string | null = paperId.value) {
    paperId.value = paper;
    const mine = ++seq;
    loading.value = true;
    error.value = "";
    try {
      const rows = await backend.list(scope.value === "paper" ? paper : null, query.value.trim() || null);
      if (mine !== seq) return;
      cards.value = rows;
      loaded.value = true;
    } catch (e) {
      if (mine !== seq) return;
      error.value = e instanceof Error ? e.message : String(e);
    } finally {
      if (mine === seq) loading.value = false;
    }
  }

  function setScope(next: ReadingsScope) {
    if (scope.value === next) return Promise.resolve();
    scope.value = next;
    return load();
  }

  function setQuery(next: string) {
    if (query.value === next) return Promise.resolve();
    query.value = next;
    return load();
  }

  /** Takes the card out of the knowledge base and off the screen. */
  async function remove(id: number) {
    await backend.remove(id);
    cards.value = cards.value.filter((c) => c.id !== id);
  }

  /** Writes the current scope as an Obsidian folder; the message says what was written. */
  async function exportTo(dir: string) {
    exportState.value = { status: "working", message: "正在写出 Markdown…" };
    try {
      const report = await backend.exportObsidian(dir, scope.value === "paper" ? paperId.value : null);
      lastExportDir.value = report.dir;
      exportState.value = {
        status: "done",
        message: `已导出 ${report.sentences} 句 · ${report.patterns} 个句型 · ${report.words} 个词`,
      };
      return report;
    } catch (e) {
      exportState.value = { status: "error", message: e instanceof Error ? e.message : String(e) };
      return null;
    }
  }

  return {
    cards,
    loaded,
    loading,
    error,
    scope,
    query,
    paperId,
    exportState,
    lastExportDir,
    patterns,
    words,
    bindBackend,
    load,
    setScope,
    setQuery,
    remove,
    exportTo,
  };
});
