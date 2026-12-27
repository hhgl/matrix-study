import { describe, it, expect, vi, afterEach } from "vitest";
import { mount } from "@vue/test-utils";
import ReadingPanel, { type ReadingState } from "./ReadingPanel.vue";
import { stopSpeaking } from "../lib/speech";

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

function fakeSynth() {
  const synth = { speak: vi.fn(), cancel: vi.fn(), speaking: false };
  vi.stubGlobal("SpeechSynthesisUtterance", FakeUtterance);
  vi.stubGlobal("speechSynthesis", synth);
  return synth;
}

afterEach(() => {
  stopSpeaking();
  vi.unstubAllGlobals();
});

const READING = {
  structure: ["主干：We propose [X]", "in which 从句修饰 X", "based on 分词短语修饰 the Transformer"],
  words: [
    { w: "Transformer", pos: "term", meaning: "一种只靠注意力的网络结构", phonetic: "/trænsˈfɔːmə/" },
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

  it("shows each word's phonetic and lets the reader hear it", async () => {
    const synth = fakeSynth();
    const sentence = "We propose the Transformer, in which we hedge the cost.";
    const w = mount(ReadingPanel, { props: { sentence, page: 3, state: READY } });
    const words = w.findAll('[data-role="reading-word"]');
    expect(words[0].find('[data-role="reading-phonetic"]').text()).toBe("/trænsˈfɔːmə/");
    // A word without a phonetic simply shows none, and still offers the speaker.
    expect(words[1].find('[data-role="reading-phonetic"]').exists()).toBe(false);
    await words[0].find('[data-role="speak-button"]').trigger("click");
    expect(synth.speak).toHaveBeenCalledTimes(1);
    expect((synth.speak.mock.calls[0][0] as FakeUtterance).text).toBe("Transformer");
  });

  it("goes back to the paper on request and says so when the reading has not started", async () => {
    const w = mount(ReadingPanel, { props: { sentence: "Some sentence.", state: { status: "idle", reading: null, error: "" } } });
    expect(w.find('[data-role="reading-idle"]').exists()).toBe(true);
    await w.find('[data-action="back-to-paper"]').trigger("click");
    expect(w.emitted("back")).toHaveLength(1);
  });

  it("links a filed card to the knowledge base and lets the knowledge base remove one", async () => {
    // in the paper tab: the card is in the knowledge base
    const filed = mount(ReadingPanel, {
      props: { sentence: "Some sentence.", page: 3, state: READY, filed: true },
    });
    expect(filed.find('[data-role="reading-source"]').exists()).toBe(false);
    expect(filed.find(".where").text()).toBe("第 3 页");
    expect(filed.find('[data-action="remove-reading"]').exists()).toBe(false);
    await filed.find('[data-action="open-library"]').trigger("click");
    expect(filed.emitted("open-library")).toHaveLength(1);

    // in the knowledge base: the source names the paper, and the card can go
    const stored = mount(ReadingPanel, {
      props: { sentence: "Some sentence.", page: 3, state: READY, tag: "知识库", source: "MoLT · III · 第 3 页", removable: true },
    });
    expect(stored.find(".tag").text()).toBe("知识库");
    expect(stored.find('[data-role="reading-source"]').text()).toBe("MoLT · III · 第 3 页");
    // the source replaces the bare page label instead of sitting beside it
    expect(stored.findAll(".where").map((x) => x.text())).toEqual(["MoLT · III · 第 3 页"]);
    expect(stored.find('[data-action="open-library"]').exists()).toBe(false);
    await stored.find('[data-action="remove-reading"]').trigger("click");
    expect(stored.emitted("remove")).toHaveLength(1);
  });

  it("renders LaTeX in the structure, word meaning, translation and writing", () => {
    const reading = {
      ...READING,
      structure: ["包含 \\(\\alpha\\) 的主干"],
      words: [{ w: "x", pos: "term", meaning: "参数 \\(\\theta\\)" }],
      translation: "解得 \\(x\\)",
      writing: { ...READING.writing, technique: "用 \\(\\otimes\\)" },
    };
    const w = mount(ReadingPanel, {
      props: { sentence: "A sentence.", page: 1, state: { status: "ready", reading, error: "" } },
    });
    expect(w.find('[data-role="reading-step"] .katex').exists()).toBe(true);
    expect(w.find(".meaning .katex").exists()).toBe(true);
    expect(w.find(".translation .katex").exists()).toBe(true);
    expect(w.find('[data-role="reading-writing"] .katex').exists()).toBe(true);
  });

});
