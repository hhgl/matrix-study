import { mount } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import NoteReader from "./NoteReader.vue";

describe("NoteReader", () => {
  it("renders markdown through the shared kernel", () => {
    const w = mount(NoteReader, {
      props: {
        title: "技术路线梳理",
        meta: "9 个来源 · 爱立信文献",
        markdown: "## 结论\n\n这是**加粗**要点。\n\n| A | B |\n| - | - |\n| 1 | 2 |",
      },
    });
    expect(w.find('[data-role="note-reader"]').exists()).toBe(true);
    expect(w.get(".reader-body").html()).toContain("<strong>加粗</strong>");
    expect(w.get(".reader-body").html()).toContain("<table>");
    expect(w.get(".reader-head").text()).toContain("9 个来源 · 爱立信文献");
    w.unmount();
  });

  it("shows an outline for documents with 3+ headings and scrolls on click", async () => {
    const w = mount(NoteReader, {
      props: {
        title: "T",
        markdown: "## 甲\n\n正文\n\n## 乙\n\n正文\n\n### 乙一\n\n正文",
      },
    });
    const items = w.findAll('[data-role="reader-toc"] button');
    expect(items.length).toBe(3);
    const heading = w.get(".reader-body h2");
    heading.element.scrollIntoView = vi.fn();
    await items[0].trigger("click");
    expect(heading.element.scrollIntoView).toHaveBeenCalled();
    w.unmount();
  });

  it("hides the outline for short documents", () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "只有一段，没有小标题。" },
    });
    expect(w.find('[data-role="reader-toc"]').exists()).toBe(false);
    w.unmount();
  });

  it("renders as an inline pane when asked, without a backdrop", async () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "正文", inline: true },
    });
    expect(w.find(".reader-overlay").exists()).toBe(false);
    expect(w.find(".reader-inline").exists()).toBe(true);
    expect(w.get(".reader-panel").classes()).toContain("reader-panel--inline");
    expect(w.get(".reader-panel").attributes("role")).toBe("region");
    await w.get('[data-role="note-reader"]').trigger("click");
    expect(w.emitted("close")).toBeFalsy();
    await w.get('[data-action="close-reader"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
    w.unmount();
  });

  it("hides the revise affordance unless the artifact is revisable", () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "## A\n正文", deletable: true },
    });
    expect(w.find('[data-action="revise-artifact"]').exists()).toBe(false);
    w.unmount();
  });

  it("opens the revise form and emits instruction plus section", async () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "## A\n正文", revisable: true },
    });
    await w.get('[data-action="revise-artifact"]').trigger("click");
    const form = w.find('[data-role="revise-form"]');
    expect(form.exists()).toBe(true);
    await form.get('[data-role="revise-instruction"]').setValue("  把结论改成两步  ");
    await form.get('[data-role="revise-section"]').setValue(" ## A ");
    await form.get('[data-action="revise-submit"]').trigger("click");
    expect(w.emitted("revise")).toEqual([[{ instruction: "把结论改成两步", section: "## A" }]]);
    expect(w.find('[data-role="revise-form"]').exists()).toBe(false);
    w.unmount();
  });

  it("emits an empty section when it is omitted and refuses empty instructions", async () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "## A\n正文", revisable: true },
    });
    await w.get('[data-action="revise-artifact"]').trigger("click");
    const form = w.get('[data-role="revise-form"]');
    await form.get('[data-role="revise-instruction"]').setValue("   ");
    await form.get('[data-action="revise-submit"]').trigger("click");
    expect(w.emitted("revise")).toBeFalsy();
    await form.get('[data-role="revise-instruction"]').setValue("重写主体");
    await form.get('[data-action="revise-submit"]').trigger("click");
    expect(w.emitted("revise")).toEqual([[{ instruction: "重写主体", section: "" }]]);
    w.unmount();
  });

  it("toggles fullscreen in inline mode and reflects the fullscreen prop", async () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "正文", inline: true },
    });
    const button = w.get('[data-action="toggle-fullscreen"]');
    expect(button.text()).toBe("全屏");
    await button.trigger("click");
    expect(w.emitted("toggle-fullscreen")).toBeTruthy();
    await w.setProps({ fullscreen: true });
    expect(w.get(".reader-inline").classes()).toContain("reader-fullscreen");
    expect(button.text()).toBe("退出全屏");
    w.unmount();
  });

  it("closes via the close button, backdrop and Escape", async () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "正文" },
    });
    await w.get('[data-action="close-reader"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();

    const w2 = mount(NoteReader, { props: { title: "T", markdown: "正文" } });
    await w2.get('[data-role="note-reader"]').trigger("click");
    expect(w2.emitted("close")).toBeTruthy();

    const w3 = mount(NoteReader, { props: { title: "T", markdown: "正文" } });
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect(w3.emitted("close")).toBeTruthy();
    w2.unmount();
    w3.unmount();
  });

  it("asks the parent to open the source topic", async () => {
    const w = mount(NoteReader, {
      props: { title: "T", meta: "1 个来源 · 专题", markdown: "正文" },
    });
    await w.get('[data-action="open-topic"]').trigger("click");
    expect(w.emitted("open-topic")).toBeTruthy();
    w.unmount();
  });

  it("renders html artifacts in a sandboxed iframe and strips code fences", () => {
    const w = mount(NoteReader, {
      props: {
        title: "交互页",
        markdown: "```html\n<!DOCTYPE html><html><body><h1>Hi</h1></body></html>\n```",
        kind: "html",
      },
    });
    const frame = w.get('[data-role="artifact-frame"]');
    expect(frame.attributes("srcdoc")).toContain("<h1>Hi</h1>");
    expect(frame.attributes("srcdoc")).not.toContain("```");
    expect(frame.attributes("sandbox")).toBe("allow-scripts");
    expect(w.find('[data-role="reader-toc"]').exists()).toBe(false);
    w.unmount();
  });

  it("renders mind maps, flip cards and quizzes from their artifact kinds", async () => {
    const map = mount(NoteReader, { props: { title: "导图", markdown: "- 根\n  - 子", kind: "mindmap" } });
    expect(map.find('[data-role="mindmap"]').exists()).toBe(true);
    expect(map.findAll(".mm-node").length).toBe(2);
    map.unmount();

    const cards = mount(NoteReader, { props: { title: "闪卡", markdown: "正面：Q\n背面：A", kind: "flashcards" } });
    const card = cards.get('[data-role="flashcard"]');
    expect(card.text()).toContain("Q");
    expect(card.text()).not.toContain("A");
    await card.trigger("click");
    expect(cards.get('[data-role="flashcard"]').text()).toContain("A");
    cards.unmount();

    const quiz = mount(NoteReader, {
      props: { title: "测验", markdown: "1. 题目\nA. 甲\nB. 乙\n答案：B\n解析：因为乙", kind: "quiz" },
    });
    const options = quiz.findAll('[data-role="quiz-option"]');
    expect(options.length).toBe(2);
    await options[0].trigger("click");
    expect(quiz.get('[data-role="quiz-answer"]').text()).toContain("答案：B");
    expect(quiz.findAll('[data-role="quiz-option"]')[1].classes()).toContain("correct");
    quiz.unmount();
  });

  it("grades a multiple-answer quiz after the user submits the selection", async () => {
    const quiz = mount(NoteReader, {
      props: {
        title: "测验",
        markdown: "1. 题\n题型：多选题\nA. 甲\nB. 乙\nC. 丙\n答案：A、C\n解析：甲和丙都对。",
        kind: "quiz",
      },
    });
    expect(quiz.get('[data-role="quiz-type"]').text()).toContain("多选题");
    expect(quiz.find('[data-role="quiz-answer"]').exists()).toBe(false);
    const options = quiz.findAll('[data-role="quiz-option"]');
    await options[0].trigger("click");
    await options[2].trigger("click");
    expect(quiz.find('[data-role="quiz-answer"]').exists()).toBe(false);
    await quiz.get('[data-action="submit-answer"]').trigger("click");
    expect(quiz.get('[data-role="quiz-answer"]').text()).toContain("答案：A、C");
    const graded = quiz.findAll('[data-role="quiz-option"]');
    expect(graded[0].classes()).toContain("correct");
    expect(graded[2].classes()).toContain("correct");
    quiz.unmount();
  });

  it("hides the reveal-answer button for choice questions and keeps it for fill/short", () => {
    const quiz = mount(NoteReader, {
      props: {
        title: "测验",
        markdown: "1. 选择题\nA. 甲\nB. 乙\n答案：A\n\n2. 填空题 ____\n题型：填空题\n答案：乙",
        kind: "quiz",
      },
    });
    const sections = quiz.findAll('[data-role="quiz-question"]');
    expect(sections[0].find('[data-action="reveal-answer"]').exists()).toBe(false);
    expect(sections[1].find('[data-action="reveal-answer"]').exists()).toBe(true);
    quiz.unmount();
  });

  it("shows a type icon in the reader header", () => {
    const quiz = mount(NoteReader, { props: { title: "测验", markdown: "1. 题\nA. 甲\nB. 乙\n答案：A", kind: "quiz" } });
    expect(quiz.get('[data-role="reader-kind-icon"]').text()).toBe("❓");
    quiz.unmount();
    const note = mount(NoteReader, { props: { title: "笔记", markdown: "正文" } });
    expect(note.get('[data-role="reader-kind-icon"]').text()).toBe("📝");
    note.unmount();
  });

  it("renders an interactive HTML report artifact in the iframe even though its kind is report", () => {
    const w = mount(NoteReader, {
      props: {
        title: "互动报告",
        markdown: "<!DOCTYPE html><html><body><h1>交互</h1></body></html>",
        kind: "report",
      },
    });
    const frame = w.get('[data-role="artifact-frame"]');
    expect(frame.attributes("srcdoc")).toContain("<h1>交互</h1>");
    expect(frame.attributes("sandbox")).toBe("allow-scripts");
    w.unmount();
  });

  it("shows a warning instead of an empty frame for truncated HTML artifacts", () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "<!DOCTYPE html><html><head><style>", kind: "html" },
    });
    expect(w.find('[data-role="artifact-frame"]').exists()).toBe(false);
    expect(w.get('[data-role="html-warning"]').text()).toContain("不完整");
    w.unmount();
  });

  it("hides the topic jump when asked and emits delete for artifacts", async () => {
    const w = mount(NoteReader, {
      props: { title: "T", markdown: "x", kind: "html", showTopic: false, deletable: true },
    });
    expect(w.find('[data-action="open-topic"]').exists()).toBe(false);
    await w.get('[data-action="delete-artifact"]').trigger("click");
    expect(w.emitted("delete")).toBeTruthy();
    w.unmount();
  });
});

describe("NoteReader media", () => {
  it("renders a PDF through PdfPages and shows a custom label", () => {
    const w = mount(NoteReader, {
      props: {
        title: "演示文稿",
        markdown: "",
        media: { type: "pdf", src: "asset://localhost/deck.pdf" },
        label: "演示文稿",
      },
      global: {
        stubs: {
          PdfPages: { props: ["src"], template: '<div data-role="pdf-stub" :data-src="src" />' },
        },
      },
    });
    const stub = w.get('[data-role="pdf-stub"]');
    expect(stub.attributes("data-src")).toBe("asset://localhost/deck.pdf");
    expect(w.get('[data-role="reader-kind-icon"]').attributes("title")).toBe("演示文稿");
    expect(w.find('[data-role="reader-toc"]').exists()).toBe(false);
    w.unmount();
  });

  it("renders image, audio and video media with local asset URLs", () => {
    const image = mount(NoteReader, {
      props: { title: "信息图", markdown: "", media: { type: "image", src: "asset://localhost/a.png" }, label: "信息图" },
    });
    expect(image.get('[data-role="reader-image"]').attributes("src")).toBe("asset://localhost/a.png");
    image.unmount();

    const audio = mount(NoteReader, {
      props: { title: "音频", markdown: "", media: { type: "audio", src: "asset://localhost/a.m4a" }, label: "音频概览" },
    });
    expect(audio.get('[data-role="reader-audio"]').attributes("src")).toBe("asset://localhost/a.m4a");
    expect(audio.get('[data-role="reader-kind-icon"]').text()).toBe("🎧");
    audio.unmount();

    const video = mount(NoteReader, {
      props: { title: "视频", markdown: "", media: { type: "video", src: "asset://localhost/a.mp4" }, label: "视频概览" },
    });
    expect(video.get('[data-role="reader-video"]').attributes("src")).toBe("asset://localhost/a.mp4");
    video.unmount();
  });

  it("parses NotebookLM Front/Back flashcards", async () => {
    const w = mount(NoteReader, {
      props: {
        title: "无线网络 抽认卡",
        kind: "flashcards",
        markdown: "# 无线网络 抽认卡\n\n## Card 1\n**Front:** 什么是波束赋形？\n**Back:** 通过相位控制集中能量。\n\n---\n\n## Card 2\n**Front:** CSI 的含义？\n**Back:** 信道状态信息。",
      },
    });
    expect(w.text()).toContain("什么是波束赋形？");
    expect(w.text()).toContain("2 张闪卡");
    await w.get('[data-role="flashcard"]').trigger("click");
    expect(w.text()).toContain("通过相位控制集中能量。");
    w.unmount();
  });
});
