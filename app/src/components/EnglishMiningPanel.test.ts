import { describe, expect, it, vi, beforeEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";

const mocks = vi.hoisted(() => ({
  mineSentences: vi.fn(),
  listMinedSentences: vi.fn(),
  setMinedStatus: vi.fn(),
  readMinedSentence: vi.fn(),
}));

vi.mock("../api", () => ({
  mineSentences: mocks.mineSentences,
  listMinedSentences: mocks.listMinedSentences,
  setMinedStatus: mocks.setMinedStatus,
  readMinedSentence: mocks.readMinedSentence,
}));

import EnglishMiningPanel from "./EnglishMiningPanel.vue";

const SENTENCE = (id: string, stars: number, status = "mined") => ({
  id,
  courseId: "c1",
  page: 3,
  sentence: `Sentence ${id} with nested clauses.`,
  context: "",
  reason: "主从句嵌套",
  stars,
  status,
  cardId: null,
  createdAt: 1,
});

describe("EnglishMiningPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.listMinedSentences.mockResolvedValue([]);
  });

  it("shows the empty state before mining", async () => {
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    expect(w.find("[data-mining-empty]").exists()).toBe(true);
    expect(w.find("[data-mining-loading]").exists()).toBe(false);
  });

  it("mines sentences and groups them by stars", async () => {
    mocks.mineSentences.mockResolvedValue([
      SENTENCE("m1", 3),
      SENTENCE("m2", 2),
      SENTENCE("m3", 2),
    ]);
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    expect(mocks.mineSentences).toHaveBeenCalledWith("c1");
    expect(w.find("[data-mining-empty]").exists()).toBe(false);
    const groups = w.findAll("[data-mining-stars]");
    expect(groups.map((g) => g.attributes("data-mining-stars"))).toEqual(["3", "2"]);
    expect(w.findAll("[data-mining-item]").length).toBe(3);
  });

  it("shows the error when mining fails", async () => {
    mocks.mineSentences.mockRejectedValue("只有论文课程支持难句挖掘");
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    expect(w.find("[data-mining-error]").text()).toContain("只有论文课程");
  });

  it("dismiss and restore update the row status via the api", async () => {
    mocks.mineSentences.mockResolvedValue([SENTENCE("m9", 2)]);
    mocks.setMinedStatus.mockResolvedValue(undefined);
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    await w.find("[data-action=mining-dismiss-m9]").trigger("click");
    expect(mocks.setMinedStatus).toHaveBeenCalledWith("m9", "dismissed");
    expect(w.find("[data-mining-item=m9]").attributes("data-status")).toBe("dismissed");
    await w.find("[data-action=mining-restore-m9]").trigger("click");
    expect(mocks.setMinedStatus).toHaveBeenCalledWith("m9", "mined");
    expect(w.find("[data-mining-item=m9]").attributes("data-status")).toBe("mined");
  });

  it("the status filter hides dismissed rows", async () => {
    mocks.listMinedSentences.mockResolvedValue([
      SENTENCE("a", 2, "mined"),
      SENTENCE("b", 2, "dismissed"),
    ]);
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    expect(w.findAll("[data-mining-item]").length).toBe(2);
    await w.find("[data-mining-filter]").setValue("mined");
    expect(w.findAll("[data-mining-item]").length).toBe(1);
  });

  it("clicking a sentence emits jump with its page", async () => {
    mocks.mineSentences.mockResolvedValue([SENTENCE("m1", 3)]);
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    await w.find("[data-mining-sentence]").trigger("click");
    expect(w.emitted("jump")?.[0]).toEqual([3, "Sentence m1 with nested clauses."]);
  });
});

const READING = {
  structure: ["主干：X unlocks Y", "分词短语 paired with…"],
  words: [{ w: "recursion", pos: "n.", meaning: "递归", phonetic: "/rɪˈkɜːrʒn/" }],
  translation: "MoLT-KV 消除了同位置跨环依赖……",
  writing: { technique: "主句+插入式分词", pattern: "X eliminates Y and, paired with Z, unlocks W", rewrite: "MoE drops routing and, paired with caching, cuts latency.", tip: "描述技术贡献时" },
};

describe("EnglishMiningPanel batch reading", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.listMinedSentences.mockResolvedValue([]);
  });

  it("batch-reads pending rows one by one and marks them done", async () => {
    mocks.mineSentences.mockResolvedValue([SENTENCE("m1", 3), SENTENCE("m2", 2)]);
    mocks.readMinedSentence.mockResolvedValue(READING);
    mocks.setMinedStatus.mockResolvedValue(undefined);
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    expect(w.find("[data-action=read-all-mined]").text()).toContain("批量精读（2）");
    await w.find("[data-action=read-all-mined]").trigger("click");
    await flushPromises();
    expect(mocks.readMinedSentence).toHaveBeenCalledTimes(2);
    expect(w.find("[data-mining-item=m1]").attributes("data-status")).toBe("done");
    expect(w.find("[data-action=read-all-mined]").exists()).toBe(false);
  });

  it("a failed sentence keeps its mined status and surfaces the error", async () => {
    mocks.mineSentences.mockResolvedValue([SENTENCE("m1", 3)]);
    mocks.readMinedSentence.mockRejectedValue("模型未返回内容");
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    await w.find("[data-action=read-all-mined]").trigger("click");
    await flushPromises();
    expect(w.find("[data-mining-item=m1]").attributes("data-status")).toBe("mined");
    expect(w.find("[data-mining-error]").text()).toContain("模型未返回内容");
  });

  it("opening one sentence shows its close reading card", async () => {
    mocks.mineSentences.mockResolvedValue([SENTENCE("m1", 3)]);
    mocks.readMinedSentence.mockResolvedValue(READING);
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    await w.find("[data-action=mining-open-m1]").trigger("click");
    await flushPromises();
    expect(w.find("[data-mining-reading-card=m1]").exists()).toBe(true);
    expect(w.find("[data-reading-translation]").text()).toContain("MoLT-KV");
    expect(w.find("[data-reading-words]").text()).toContain("/rɪˈkɜːrʒn/");
    expect(w.find("[data-reading-writing]").text()).toContain("X eliminates Y");
    // 收起
    await w.find("[data-action=mining-open-m1]").trigger("click");
    expect(w.find("[data-mining-reading-card=m1]").exists()).toBe(false);
  });
});

describe("EnglishMiningPanel vocab drill", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.listMinedSentences.mockResolvedValue([]);
  });

  it("collects words from done readings, deduped, and flips cards", async () => {
    mocks.mineSentences.mockResolvedValue([SENTENCE("m1", 3), SENTENCE("m2", 2)]);
    mocks.readMinedSentence.mockResolvedValue({
      ...READING,
      words: [
        { w: "recursion", pos: "n.", meaning: "递归", phonetic: "/rɪˈkɜːrʒn/" },
        { w: "Recursion", pos: "n.", meaning: "重复项", phonetic: "" },
        { w: "pretraining", pos: "n.", meaning: "预训练", phonetic: "/ˌpriːˈtreɪnɪŋ/" },
      ],
    });
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    await w.find("[data-action=read-all-mined]").trigger("click");
    await flushPromises();
    await w.find("[data-action=vocab-open]").trigger("click");
    // Recursion deduped case-insensitively: first wins.
    const cards = w.findAll("[data-vocab-card]");
    expect(cards.length).toBe(2);
    expect(cards[0].text()).toContain("recursion");
    // Flip one card to see the meaning.
    await cards[0].trigger("click");
    expect(w.find("[data-vocab-back]").text()).toBe("递归");
    await w.find("[data-action=vocab-flip-all]").trigger("click");
    expect(w.findAll("[data-vocab-back]").length).toBe(2);
    await w.find("[data-action=vocab-close]").trigger("click");
    expect(w.find("[data-vocab-panel]").exists()).toBe(false);
  });

  it("the vocab button stays hidden until some sentence is done", async () => {
    mocks.mineSentences.mockResolvedValue([SENTENCE("m1", 3)]);
    const w = mount(EnglishMiningPanel, { props: { courseId: "c1" } });
    await flushPromises();
    await w.find("[data-action=mine-sentences]").trigger("click");
    await flushPromises();
    expect(w.find("[data-action=vocab-open]").exists()).toBe(false);
  });
});
