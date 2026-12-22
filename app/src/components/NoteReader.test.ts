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
});
