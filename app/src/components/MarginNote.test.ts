import { describe, it, expect, vi } from "vitest";
import { mount } from "@vue/test-utils";
import MarginNote from "./MarginNote.vue";

function open(w: ReturnType<typeof mount>, action: string) {
  return w.find(`[data-action="toggle-${action}"]`).trigger("click");
}

const READING = {
  structure: ["主干：We propose [X]", "in which 从句修饰 X"],
  words: [{ w: "hedge", pos: "v.", meaning: "规避" }],
  translation: "我们提出 X，其中 Y。",
  writing: {
    technique: "先结论后展开",
    pattern: "We propose X, in which Y",
    rewrite: "We propose a light encoder, in which attention is sparse.",
    tip: "写方法段先说提出什么",
  },
};

describe("MarginNote", () => {
  it("shows a 精读 section only when a close reading is present or running", () => {
    const plain = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", text: "原文" },
    });
    expect(plain.find('[data-role="fold-reading"]').exists()).toBe(false);

    const loading = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", text: "原文", readingStatus: "loading" },
    });
    expect(loading.find('[data-role="fold-reading"]').exists()).toBe(true);
    expect(loading.text()).toContain("精读");
  });

  it("renders the close reading as steps, hard words, translation and writing notes", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", text: "原文", readingStatus: "ready", closeReading: READING },
    });
    // 结构拆解 and 写法学习 open by default; 译文 and 难点 start folded
    const steps = w.findAll('[data-role="reading-step"]');
    expect(steps.map((s) => s.text())).toEqual(["主干：We propose [X]", "in which 从句修饰 X"]);
    expect(w.find('[data-role="reading-writing"]').text()).toContain("We propose X, in which Y");
    expect(w.find('[data-role="reading-writing"]').text()).toContain("We propose a light encoder, in which attention is sparse.");
    expect(w.find('[data-role="reading-word"]').exists()).toBe(false);
    await open(w, "reading-words");
    expect(w.find('[data-role="reading-word"]').text()).toContain("hedge");
    expect(w.find('[data-role="reading-word"]').text()).toContain("规避");
  });

  it("shows the reading error inside the section and offers a retry", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", text: "原文", readingStatus: "error", readingError: "模型没有返回 JSON" },
    });
    expect(w.find('[data-role="reading-error"]').text()).toContain("模型没有返回 JSON");
    await w.find('[data-action="retry-reading"]').trigger("click");
    expect(w.emitted("retryReading")).toHaveLength(1);
  });

  it("opens the translation by default and keeps the other parts collapsed", () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", text: "原文段落" },
    });
    expect(w.find('[data-role="original-text"]').exists()).toBe(false);
    expect(w.find('[data-role="annotation-translation"]').text()).toBe("译文");
    expect(w.find('[data-role="annotation-explanation"]').exists()).toBe(false);
    expect(w.find('[data-role="personal-note"]').exists()).toBe(false);
    expect(w.findAll("[data-action^='toggle-']").length).toBe(4);
  });

  it("renders the four section headers with one-line hints", () => {
    const w = mount(MarginNote, {
      props: {
        status: "ready",
        translation: "滑动窗口注意力减小缓存",
        explanation: "解释",
        text: "sliding window attention reduces the kv cache size",
      },
    });
    const text = w.text();
    expect(text).toContain("原文");
    expect(text).toContain("翻译");
    expect(text).toContain("AI 理解");
    expect(text).toContain("我的批注");
    expect(text).toContain("滑动窗口注意力减小缓存");
  });

  it("expands the original passage on demand", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", text: "原文段落" },
    });
    await open(w, "original");
    expect(w.find('[data-role="original-text"]').text()).toBe("原文段落");
  });

  it("puts the translation in its own section", () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文内容", explanation: "解释内容" },
    });
    // the translation is open by default; it is the thing the reader asked for
    expect(w.find('[data-role="annotation-translation"]').text()).toBe("译文内容");
    expect(w.find('[data-role="annotation-explanation"]').exists()).toBe(false);
  });

  it("keeps the explanation inside AI 理解", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文内容", explanation: "解释内容" },
    });
    await open(w, "understanding");
    expect(w.find('[data-role="annotation-explanation"]').text()).toBe("解释内容");
  });

  it("shows progress while the annotation is generated", async () => {
    const w = mount(MarginNote, {
      props: { status: "loading", translation: "", explanation: "" },
    });
    await open(w, "understanding");
    expect(w.find('[data-role="annotation-loading"]').exists()).toBe(true);
  });

  it("surfaces errors and can be closed", async () => {
    const w = mount(MarginNote, {
      props: { status: "error", translation: "算力不足", explanation: "" },
    });
    await open(w, "understanding");
    expect(w.find('[data-role="annotation-error"]').text()).toContain("算力不足");
    await w.find('[data-action="close-note"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
  });

  it("copies both parts to the clipboard", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { clipboard: { writeText } });
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "A", explanation: "B" },
    });
    await open(w, "understanding");
    await w.find('[data-action="copy-annotation"]').trigger("click");
    expect(writeText).toHaveBeenCalledWith("A\n\nB");
  });

  it("saves the personal note", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", note: "" },
    });
    await open(w, "note");
    await w.find('[data-role="personal-note"]').setValue("我的理解");
    await w.find('[data-action="save-note"]').trigger("click");
    expect(w.emitted("save")?.[0]).toEqual([{ note: "我的理解" }]);
  });

  it("saves with Ctrl+Enter from the note box", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", note: "" },
    });
    await open(w, "note");
    const box = w.find('[data-role="personal-note"]');
    await box.setValue("补充想法");
    await box.trigger("keydown", { key: "Enter", ctrlKey: true });
    expect(w.emitted("save")?.[0]).toEqual([{ note: "补充想法" }]);
  });

  it("disables save until something changes and shows the saved hint", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释", note: "旧" },
    });
    const button = () => w.find('[data-action="save-note"]');
    expect(button().attributes("disabled")).toBeDefined();
    await open(w, "note");
    await w.find('[data-role="personal-note"]').setValue("新想法");
    expect(button().attributes("disabled")).toBeUndefined();
    await button().trigger("click");
    expect(w.emitted("save")).toBeTruthy();
    expect(w.find('[data-role="note-saved"]').exists()).toBe(true);
  });

  it("keeps the header (and close button) reachable after expanding", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释" },
    });
    await open(w, "note");
    const header = w.find("header");
    expect(header.exists()).toBe(true);
    // Close still fires after the card grew tall.
    await w.find('[data-action="close-note"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
  });

  it("pins and unpins through the header button", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释" },
    });
    await w.find('[data-action="pin-note"]').trigger("click");
    expect(w.emitted("pin")).toBeTruthy();
    await w.setProps({ pinned: true });
    expect(w.find('[data-action="pin-note"]').text()).toBe("已钉住");
    await w.find('[data-action="pin-note"]').trigger("click");
    expect(w.emitted("unpin")).toBeTruthy();
  });
});
