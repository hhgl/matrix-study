import { describe, it, expect } from "vitest";
import { mount } from "@vue/test-utils";
import ReadingPanel, { type ReadingState } from "./ReadingPanel.vue";

const READING = {
  structure: ["主干：We propose [X]", "in which 从句修饰 X", "based on 分词短语修饰 the Transformer"],
  words: [
    { w: "Transformer", pos: "term", meaning: "一种只靠注意力的网络结构" },
    { w: "hedge", pos: "v.", meaning: "规避" },
  ],
  translation: "我们提出 X，其中 Y。",
  writing: {
    technique: "先结论后展开",
    pattern: "We propose X, in which Y",
    rewrite: "We propose a light encoder, in which attention is sparse.",
    tip: "写方法段先说提出什么",
  },
};

const READY: ReadingState = { status: "ready", reading: READING, error: "" };

describe("ReadingPanel", () => {
  it("explains how to pick a sentence when nothing is selected", () => {
    const w = mount(ReadingPanel, { props: { sentence: "", state: { status: "idle", reading: null, error: "" } } });
    expect(w.find('[data-role="reading-empty"]').text()).toContain("精读");
    expect(w.find('[data-role="reading-sentence"]').exists()).toBe(false);
  });

  it("shows the sentence with its terms marked while the reading runs", () => {
    const w = mount(ReadingPanel, {
      props: { sentence: "We propose the Transformer, in which we hedge the cost.", context: "Previous sentence.", state: { status: "loading", reading: null, error: "" } },
    });
    expect(w.find('[data-role="reading-sentence"]').text()).toBe("We propose the Transformer, in which we hedge the cost.");
    expect(w.find('[data-role="reading-loading"]').text()).toContain("正在拆解");
    // the context is there, but folded away
    expect(w.find('[data-role="reading-context"]').text()).toContain("Previous sentence.");
  });

  it("surfaces the error and offers a retry", async () => {
    const w = mount(ReadingPanel, {
      props: { sentence: "Some sentence.", state: { status: "error", reading: null, error: "模型没有返回 JSON" } },
    });
    expect(w.find('[data-role="reading-error"]').text()).toContain("模型没有返回 JSON");
    await w.find('[data-action="retry-reading"]').trigger("click");
    expect(w.emitted("retry")).toHaveLength(1);
  });

  it("lays the grammar out as a numbered ladder and explains terms and hard words", () => {
    const sentence = "We propose the Transformer, in which we hedge the cost.";
    const w = mount(ReadingPanel, { props: { sentence, page: 3, state: READY } });
    const steps = w.findAll('[data-role="reading-step"]');
    expect(steps.map((s) => s.text().replace(/^\d+/, ""))).toEqual(READING.structure);
    // each layer is indented one step further than the one before
    const indents = steps.map((s) => parseInt((s.element as HTMLElement).style.paddingLeft, 10));
    expect(indents[1]).toBeGreaterThan(indents[0]);
    expect(indents[2]).toBeGreaterThan(indents[1]);

    const words = w.findAll('[data-role="reading-word"]');
    expect(words.map((x) => x.find("strong").text())).toEqual(["Transformer", "hedge"]);
    expect(words[0].find(".pos").classes()).toContain("term");
    expect(words[0].text()).toContain("一种只靠注意力的网络结构");
    expect(words[1].find(".pos").classes()).not.toContain("term");

    // every term is marked where it occurs in the sentence
    const marks = w.findAll('[data-role="reading-sentence"] mark').map((m) => m.text());
    expect(marks).toEqual(["Transformer", "hedge"]);

    expect(w.text()).toContain("第 3 页");
    expect(w.find('[data-role="reading-translation"]').text()).toContain("我们提出 X");
    const writing = w.find('[data-role="reading-writing"]').text();
    expect(writing).toContain("先结论后展开");
    expect(writing).toContain("We propose X, in which Y");
    expect(writing).toContain("We propose a light encoder, in which attention is sparse.");
  });

  it("goes back to the paper on request and says so when the reading has not started", async () => {
    const w = mount(ReadingPanel, { props: { sentence: "Some sentence.", state: { status: "idle", reading: null, error: "" } } });
    expect(w.find('[data-role="reading-idle"]').exists()).toBe(true);
    await w.find('[data-action="back-to-paper"]').trigger("click");
    expect(w.emitted("back")).toHaveLength(1);
  });
});
