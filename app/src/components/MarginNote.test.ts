import { describe, it, expect, vi } from "vitest";
import { mount } from "@vue/test-utils";
import MarginNote from "./MarginNote.vue";

function open(w: ReturnType<typeof mount>, action: string) {
  return w.find(`[data-action="toggle-${action}"]`).trigger("click");
}

describe("MarginNote", () => {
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

  it("shows the question with the AI's answer and opens that part as soon as there is one", () => {
    const w = mount(MarginNote, {
      props: {
        status: "ready",
        translation: "译文",
        explanation: "",
        question: "为何只用注意力？",
        answer: "因为序列可以并行。",
      },
    });
    expect(w.find('[data-role="annotation-question"]').text()).toBe("为何只用注意力？");
    expect(w.find('[data-role="annotation-answer"]').text()).toContain("因为序列可以并行。");
    expect(w.find('[data-action="toggle-qa"]').exists()).toBe(true);
    // A card with no question does not grow an empty 提问 part.
    const plain = mount(MarginNote, { props: { status: "ready", translation: "译文", explanation: "" } });
    expect(plain.find('[data-action="toggle-qa"]').exists()).toBe(false);
  });

  it("says the answer is on its way, and when none was filed", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "", question: "为何？", answering: true },
    });
    expect(w.find('[data-role="annotation-answering"]').exists()).toBe(true);
    expect(w.find('[data-role="annotation-no-answer"]').exists()).toBe(false);
    await w.setProps({ answering: false });
    expect(w.find('[data-role="annotation-no-answer"]').exists()).toBe(true);
    await w.setProps({ answer: "因为 X。" });
    expect(w.find('[data-role="annotation-answer"]').text()).toBe("因为 X。");
    expect(w.find('[data-role="annotation-answering"]').exists()).toBe(false);
  });

  it("shows the colour the passage is filed under and reports a new pick", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "", color: "blue" },
    });
    expect(w.find('[data-role="margin-colors"] [aria-checked="true"]').attributes("data-color")).toBe("blue");
    await w.find('[data-role="margin-colors"] [data-color="red"]').trigger("click");
    expect(w.emitted("color")).toEqual([["red"]]);
    // A passage that is not filed yet has no colour row.
    const fresh = mount(MarginNote, { props: { status: "loading", translation: "", explanation: "" } });
    expect(fresh.find('[data-role="margin-colors"]').exists()).toBe(false);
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

  it("renders math in the passage, translation, explanation and Q&A", async () => {
    const w = mount(MarginNote, {
      props: {
        status: "ready",
        translation: "梯度 \\(\\nabla f\\)",
        explanation: "其中 \\(\\theta\\) 是参数",
        text: "原式 $x^2$",
        question: "\\(\\alpha\\) 是什么",
        answer: "缩放因子 \\(\\alpha_{ij}\\)",
      },
    });
    await open(w, "original");
    await open(w, "understanding");
    expect(w.find('[data-role="annotation-translation"] .katex').exists()).toBe(true);
    expect(w.find('[data-role="annotation-explanation"] .katex').exists()).toBe(true);
    expect(w.find('[data-role="original-text"] .katex').exists()).toBe(true);
    expect(w.find('[data-role="annotation-question"] .katex').exists()).toBe(true);
    expect(w.find('[data-role="annotation-answer"] .katex').exists()).toBe(true);
  });

});
