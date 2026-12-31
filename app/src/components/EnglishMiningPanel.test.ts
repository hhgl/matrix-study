import { describe, expect, it, vi, beforeEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";

const mocks = vi.hoisted(() => ({
  mineSentences: vi.fn(),
  listMinedSentences: vi.fn(),
  setMinedStatus: vi.fn(),
}));

vi.mock("../api", () => ({
  mineSentences: mocks.mineSentences,
  listMinedSentences: mocks.listMinedSentences,
  setMinedStatus: mocks.setMinedStatus,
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
