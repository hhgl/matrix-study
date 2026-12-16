import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import type { ReadingCard } from "../api";
import KnowledgeBase from "./KnowledgeBase.vue";
import { useCoursesStore } from "../stores/courses";
import { useReadingsStore, type ReadingsBackend } from "../stores/readings";

const openDialog = vi.fn();
const reveal = vi.fn();
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: (...a: unknown[]) => openDialog(...a) }));
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: (...a: unknown[]) => reveal(...a) }));

function card(id: number, courseId: string, page: number, sentence: string, translation: string, pattern: string, words: string[]): ReadingCard {
  return {
    id,
    courseId,
    pdfPage: page,
    section: "III",
    sentence,
    context: "",
    pattern,
    reading: {
      structure: [`主干：${sentence}`],
      words: words.map((w) => ({ w, pos: "term", meaning: `${w} 的意思` })),
      translation,
      writing: { technique: "先亮主张", pattern, rewrite: "We propose Y.", tip: "提出方法时" },
    },
    model: "deepseek",
    createdAt: id,
    updatedAt: id,
  };
}

const CARDS: ReadingCard[] = [
  card(1, "paper", 3, "We propose a hybrid controller.", "我们提出一种混合控制器", "We propose X", ["hybrid"]),
  card(2, "other", 7, "We propose a new metric.", "我们提出一种新指标", "We propose X", ["metric"]),
  card(3, "paper", 9, "The error decays.", "误差衰减", "", []),
];

function fakeBackend(cards: ReadingCard[] = CARDS) {
  const calls: Array<[string | null, string | null]> = [];
  const exports: Array<[string, string | null]> = [];
  const backend: ReadingsBackend = {
    async list(courseId, query) {
      calls.push([courseId, query]);
      return cards.filter((c) => (courseId ? c.courseId === courseId : true) && !removed.includes(c.id));
    },
    async remove(id) {
      removed.push(id);
      return true;
    },
    async exportObsidian(dir, courseId) {
      exports.push([dir, courseId]);
      return { dir: `${dir}/英语句库`, files: 9, sentences: 3, patterns: 1, words: 2 };
    },
  };
  const removed: number[] = [];
  return { backend, calls, exports, removed };
}

function mountKb(cards: ReadingCard[] = CARDS, titles: Record<string, string> = { paper: "Hybrid AI" }) {
  const fake = fakeBackend(cards);
  useCoursesStore().courses = Object.entries(titles).map(([id, title]) => ({
    id,
    title,
    instructor: "",
    path: `/tmp/${id}`,
    pageOffset: 0,
  }));
  const store = useReadingsStore();
  store.bindBackend(fake.backend);
  const w = mount(KnowledgeBase, { props: { paperId: "paper" } });
  return { w, store, fake };
}

describe("KnowledgeBase", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    openDialog.mockReset();
    reveal.mockReset();
  });

  it("explains where cards come from while the knowledge base is empty", async () => {
    const { w } = mountKb([]);
    await flushPromises();
    expect(w.find('[data-role="kb-empty"]').text()).toContain("精读");
    expect(w.find('[data-role="pattern-group"]').exists()).toBe(false);
  });

  it("groups example sentences by pattern and opens a card with its source", async () => {
    const { w, fake } = mountKb(CARDS, { paper: "Hybrid AI", other: "Other Paper" });
    await flushPromises();
    expect(fake.calls).toEqual([[null, null]]);
    expect(w.findAll(".src").map((x) => x.text())).toEqual([
      "Hybrid AI · III · 第 3 页",
      "Other Paper · III · 第 7 页",
    ]);
    expect(w.find('[data-role="kb-counts"]').text()).toBe("3 句 · 1 个句型 · 2 个词");
    const groups = w.findAll('[data-role="pattern-group"]');
    expect(groups).toHaveLength(1);
    expect(groups[0].find("h3").text()).toContain("We propose X");
    expect(groups[0].find("h3").text()).toContain("2 句");
    expect(groups[0].findAll('[data-action="open-card"]').map((b) => b.text())).toEqual([
      "We propose a hybrid controller.",
      "We propose a new metric.",
    ]);

    await groups[0].findAll('[data-action="open-card"]')[1].trigger("click");
    const detail = w.find('[data-role="kb-detail"]');
    expect(detail.text()).toContain("我们提出一种新指标");
    // A card from another paper shows that paper's title and page.
    expect(detail.text()).not.toContain("Hybrid AI");
    expect(detail.find('[data-role="reading-source"]').text()).toBe("Other Paper · III · 第 7 页");
    await detail.find('[data-action="back-to-paper"]').trigger("click");
    expect(w.emitted("jump")).toEqual([["other", 7]]);
  });

  it("lists words with their glosses and example sentences", async () => {
    const { w } = mountKb();
    await flushPromises();
    await w.find('[data-action="kb-view-words"]').trigger("click");
    const groups = w.findAll('[data-role="word-group"]');
    expect(groups.map((g) => g.find("h3 strong").text())).toEqual(["hybrid", "metric"]);
    expect(groups.map((g) => g.find("h3 .pos").text())).toEqual(["术语", "术语"]);
    expect(groups.map((g) => g.find("h3 .n").text())).toEqual(["1 句", "1 句"]);
    expect(groups[0].text()).toContain("hybrid 的意思");
    expect(groups[0].findAll('[data-action="open-card"]').map((b) => b.text())).toEqual(["We propose a hybrid controller."]);
  });

  it("shows a word's phonetic in its group header, and lets the reader hear it", async () => {
    const synth = { speak: vi.fn(), cancel: vi.fn(), speaking: false };
    class FakeUtterance {
      text: string;
      lang = "";
      rate = 0;
      onend: (() => void) | null = null;
      onerror: (() => void) | null = null;
      constructor(text: string) {
        this.text = text;
      }
    }
    vi.stubGlobal("SpeechSynthesisUtterance", FakeUtterance);
    vi.stubGlobal("speechSynthesis", synth);
    const voiced = card(1, "paper", 3, "We propose a hybrid controller.", "我们提出一种混合控制器", "We propose X", ["hybrid"]);
    voiced.reading.words[0].phonetic = "/ˈhaɪbrɪd/";
    const { w } = mountKb([voiced]);
    await flushPromises();
    await w.find('[data-action="kb-view-words"]').trigger("click");
    const group = w.find('[data-role="word-group"]');
    expect(group.find('[data-role="word-phonetic"]').text()).toBe("/ˈhaɪbrɪd/");
    await group.find('[data-role="speak-button"]').trigger("click");
    expect(synth.speak).toHaveBeenCalledTimes(1);
    vi.unstubAllGlobals();
  });

  it("narrows to the open paper and searches on Enter", async () => {
    const { w, fake, store } = mountKb();
    await flushPromises();
    await w.find('[data-action="scope-paper"]').setValue(true);
    await flushPromises();
    expect(fake.calls[fake.calls.length - 1]).toEqual(["paper", null]);
    expect(store.scope).toBe("paper");
    expect(w.findAll('[data-action="open-card"]').length).toBe(1);

    await w.find('[data-role="kb-search"]').setValue("控制器");
    await w.find('[data-role="kb-search"]').trigger("keydown", { key: "Enter" });
    await flushPromises();
    expect(fake.calls[fake.calls.length - 1]).toEqual(["paper", "控制器"]);

    await w.find('[data-action="clear-search"]').trigger("click");
    await flushPromises();
    expect(store.query).toBe("");
    expect(fake.calls[fake.calls.length - 1]).toEqual(["paper", null]);
  });

  it("takes a card out of the knowledge base", async () => {
    const { w, fake, store } = mountKb();
    await flushPromises();
    await w.findAll('[data-action="open-card"]')[0].trigger("click");
    await w.find('[data-action="remove-reading"]').trigger("click");
    await flushPromises();
    expect(fake.removed).toEqual([1]);
    expect(store.cards.map((c) => c.id)).toEqual([2, 3]);
    expect(w.find('[data-role="kb-detail"]').exists()).toBe(false);
    expect(w.text()).not.toContain("We propose a hybrid controller.");
  });

  it("exports the current scope to the folder the reader picks and reveals it", async () => {
    openDialog.mockResolvedValue("/Users/me/Vault");
    const { w, fake } = mountKb();
    await flushPromises();
    await w.find('[data-action="scope-paper"]').setValue(true);
    await flushPromises();
    await w.find('[data-action="export-obsidian"]').trigger("click");
    await flushPromises();
    expect(openDialog).toHaveBeenCalledWith({ directory: true, multiple: false, title: "选择 Obsidian 库的位置" });
    expect(fake.exports).toEqual([["/Users/me/Vault", "paper"]]);
    expect(w.find('[data-role="kb-export-msg"]').text()).toContain("已导出 3 句 · 1 个句型 · 2 个词");
    await w.find('[data-action="reveal-export"]').trigger("click");
    expect(reveal).toHaveBeenCalledWith("/Users/me/Vault/英语句库");
  });

  it("does nothing when the folder dialog is cancelled, and shows export errors", async () => {
    openDialog.mockResolvedValue(null);
    const { w, fake } = mountKb();
    await flushPromises();
    await w.find('[data-action="export-obsidian"]').trigger("click");
    await flushPromises();
    expect(fake.exports).toEqual([]);
    expect(w.find('[data-role="kb-export-msg"]').exists()).toBe(false);

    const store = useReadingsStore();
    store.bindBackend({
      list: async () => [],
      remove: async () => true,
      exportObsidian: async () => {
        throw new Error("知识库还是空的，先精读几句");
      },
    });
    openDialog.mockResolvedValue("/Users/me/Vault");
    await store.load("paper");
    await w.find('[data-action="export-obsidian"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="kb-export-msg"]').text()).toContain("知识库还是空的，先精读几句");
  });
});
