// 知识库 store：卡片从后端来，句型/词汇索引从卡片现算；搜索、移出、导出都走后端。
import { beforeEach, describe, expect, it } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import type { ObsidianExportReport, ReadingCard } from "../api";
import {
  groupPatterns,
  groupWords,
  patternKey,
  useReadingsStore,
  wordKey,
  type ReadingsBackend,
} from "./readings";

function card(id: number, courseId: string, page: number, sentence: string, pattern: string, words: Array<[string, string, string]>): ReadingCard {
  return {
    id,
    courseId,
    pdfPage: page,
    section: "III",
    sentence,
    context: "Before. After.",
    pattern,
    reading: {
      structure: ["主干：We propose X"],
      words: words.map(([w, pos, meaning]) => ({ w, pos, meaning })),
      translation: `译文 ${id}`,
      writing: { technique: "先亮主张", pattern, rewrite: "We propose Y.", tip: "提出方法时" },
    },
    model: "deepseek",
    createdAt: id,
    updatedAt: id,
  };
}

const sample = (): ReadingCard[] => [
  card(1, "p1", 3, "We propose a hybrid controller.", "We propose X, in which Y", [["hybrid", "term", "混合的"], ["controller", "n.", "控制器"]]),
  card(2, "p2", 7, "We propose a new metric.", "we propose  X, in which Y", [["metric", "n.", "指标"], ["hybrid", "term", "混合"]]),
  card(3, "p1", 9, "The error decays.", "", [["decays", "v.", "衰减"]]),
];

function fakeBackend(cards: ReadingCard[] = sample()) {
  const calls: Array<[string | null | undefined, string | null | undefined]> = [];
  const removed: number[] = [];
  let exported: [string, string | null | undefined] | null = null;
  const backend: ReadingsBackend = {
    async list(courseId, query) {
      calls.push([courseId, query]);
      return cards.filter((c) => !removed.includes(c.id));
    },
    async remove(id) {
      removed.push(id);
      return true;
    },
    async exportObsidian(dir, courseId) {
      exported = [dir, courseId];
      const report: ObsidianExportReport = { dir: `${dir}/英语句库`, files: 7, sentences: 3, patterns: 2, words: 4 };
      return report;
    },
  };
  return { backend, calls, removed, exported: () => exported };
}

describe("readings index", () => {
  it("groups patterns case- and whitespace-insensitively, most examples first", () => {
    const groups = groupPatterns(sample());
    expect(groups.map((g) => [g.pattern, g.cards.length])).toEqual([["We propose X, in which Y", 2]]);
    expect(patternKey(" We\npropose  X ")).toBe("we propose x");
  });

  it("keeps the first phonetic a word got, and leaves words nobody voiced empty", () => {
    const a = card(1, "p1", 3, "A.", "", [["hedge", "v.", "规避"]]);
    a.reading.words[0].phonetic = "/hɛdʒ/";
    const b = card(2, "p2", 4, "B.", "", [["Hedge", "n.", "树篱"]]);
    b.reading.words[0].phonetic = "/hɛdʒ/";
    const c = card(3, "p2", 5, "C.", "", [["coup", "n.", "政变"]]);
    const groups = groupWords([a, b, c]);
    expect(groups.find((g) => g.word === "hedge")?.phonetic).toBe("/hɛdʒ/");
    expect(groups.find((g) => g.word === "coup")?.phonetic).toBe("");
  });

  it("groups words across cards with unique meanings and no duplicate cards", () => {
    const two = card(4, "p1", 1, "Hybrid again.", "", [["Hybrid", "adj.", "混合的"], ["hybrid ", "term", "混合"]]);
    const groups = groupWords([...sample(), two]);
    expect(groups.map((g) => [g.word, g.cards.map((c) => c.id)])).toEqual([
      ["hybrid", [1, 2, 4]],
      ["controller", [1]],
      ["decays", [3]],
      ["metric", [2]],
    ]);
    expect(groups[0].meanings).toEqual(["混合的", "混合"]);
    expect(groups[0].pos).toBe("term");
    expect(wordKey(" Decays ")).toBe("decays");
  });
});

describe("readings store", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("loads all cards or one paper's, newest first from the backend", async () => {
    const store = useReadingsStore();
    const fake = fakeBackend();
    store.bindBackend(fake.backend);
    expect(store.loaded).toBe(false);
    await store.load("p1");
    expect(fake.calls).toEqual([[null, null]]);
    expect(store.cards.map((c) => c.id)).toEqual([1, 2, 3]);
    expect(store.loaded).toBe(true);
    expect(store.loading).toBe(false);

    await store.setScope("paper");
    expect(fake.calls[fake.calls.length - 1]).toEqual(["p1", null]);

    await store.setScope("all");
    await store.setQuery("  混合 ");
    expect(fake.calls[fake.calls.length - 1]).toEqual([null, "混合"]);
    expect(store.query).toBe("  混合 ");
  });

  it("keeps the newest answer when loads overlap", async () => {
    const store = useReadingsStore();
    const pending: Array<(cards: ReadingCard[]) => void> = [];
    const backend: ReadingsBackend = {
      list: () => new Promise<ReadingCard[]>((resolve) => pending.push(resolve)),
      remove: async () => true,
      exportObsidian: async () => ({ dir: "", files: 0, sentences: 0, patterns: 0, words: 0 }),
    };
    store.bindBackend(backend);
    const first = store.load(null);
    const second = store.load(null);
    pending[1]([card(9, "p1", 1, "Newest.", "", [])]);
    await second;
    pending[0]([card(1, "p1", 1, "Stale.", "", [])]);
    await first;
    expect(store.cards.map((c) => c.id)).toEqual([9]);
  });

  it("reports load errors and recovers on retry", async () => {
    const store = useReadingsStore();
    let fail = true;
    const backend: ReadingsBackend = {
      list: async () => {
        if (fail) throw new Error("数据库锁住了");
        return [];
      },
      remove: async () => true,
      exportObsidian: async () => ({ dir: "", files: 0, sentences: 0, patterns: 0, words: 0 }),
    };
    store.bindBackend(backend);
    await store.load(null);
    expect(store.error).toBe("数据库锁住了");
    expect(store.loading).toBe(false);
    fail = false;
    await store.load(null);
    expect(store.error).toBe("");
    expect(store.loaded).toBe(true);
  });

  it("removes a card locally and on the backend", async () => {
    const store = useReadingsStore();
    const fake = fakeBackend();
    store.bindBackend(fake.backend);
    await store.load(null);
    await store.remove(2);
    expect(fake.removed).toEqual([2]);
    expect(store.cards.map((c) => c.id)).toEqual([1, 3]);
    expect(groupWords(store.cards).flatMap((g) => g.word)).not.toContain("metric");
  });

  it("exports the current scope to Obsidian and shows the folder on request", async () => {
    const store = useReadingsStore();
    const fake = fakeBackend();
    store.bindBackend(fake.backend);
    await store.load("p1");
    await store.setScope("paper");
    await store.exportTo("/tmp/vault");
    expect(fake.exported()).toEqual(["/tmp/vault", "p1"]);
    expect(store.exportState).toMatchObject({ status: "done", message: "已导出 3 句 · 2 个句型 · 4 个词" });
    expect(store.lastExportDir).toBe("/tmp/vault/英语句库");
  });

  it("surfaces export errors, including an empty knowledge base", async () => {
    const store = useReadingsStore();
    const backend: ReadingsBackend = {
      list: async () => [],
      remove: async () => true,
      exportObsidian: async () => {
        throw new Error("知识库还是空的，先精读几句");
      },
    };
    store.bindBackend(backend);
    await store.load(null);
    await store.exportTo("/tmp/vault");
    expect(store.exportState).toEqual({ status: "error", message: "知识库还是空的，先精读几句" });
  });
});
