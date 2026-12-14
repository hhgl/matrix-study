import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import SideRail from "./SideRail.vue";

type Focus = "course" | "paper" | "spec";
function mountRail(
  props: Partial<{ papersPage: boolean; libraryOpen: boolean; libraryFocus: Focus; topicLibraryOpen: boolean; discoverSource: "arxiv" | "spec" }> = {},
) {
  return mount(SideRail, { props: { papersPage: false, libraryOpen: false, libraryFocus: "course", ...props } });
}

describe("SideRail", () => {
  it("lists the three document columns, topic library and research assistant", () => {
    const w = mountRail();
    expect(w.findAll("[data-rail]").map((b) => b.attributes("data-rail"))).toEqual(["paper", "spec", "course", "topic-library", "research"]);
    expect(w.find('[data-rail="paper"]').attributes("title")).toBe("我导入的论文");
    expect(w.find('[data-rail="spec"]').attributes("title")).toBe("我导入的 3GPP 协议");
    expect(w.find('[data-rail="course"]').attributes("title")).toBe("我的课程");
  });

  it("opens the topic library from the rail and highlights its entry", async () => {
    const w = mountRail({ libraryOpen: true, libraryFocus: "paper" });
    const entry = w.get('[data-rail="topic-library"]');
    expect(entry.text()).toContain("专题文献库");
    await entry.trigger("click");
    expect(w.emitted("open-topic-library")).toEqual([[]]);
    await w.setProps({ topicLibraryOpen: true });
    expect(entry.attributes("aria-current")).toBe("page");
    expect(w.get('[data-rail="paper"]').attributes("aria-pressed")).toBe("false");
  });

  it("marks 协议 active while the full-page 3GPP 探索 is showing", () => {
    const w = mountRail({ papersPage: true, discoverSource: "spec", libraryOpen: true, libraryFocus: "course" });
    expect(w.find('[data-rail="spec"]').attributes("aria-pressed")).toBe("true");
    expect(w.find('[data-rail="paper"]').attributes("aria-pressed")).toBe("false");
    expect(w.find('[data-rail="course"]').attributes("aria-pressed")).toBe("false");
  });

  it("marks 论文 active while the full-page arXiv 探索 is showing", () => {
    const w = mountRail({ papersPage: true, libraryOpen: true, libraryFocus: "course" });
    expect(w.find('[data-rail="paper"]').attributes("aria-pressed")).toBe("true");
    expect(w.find('[data-rail="course"]').attributes("aria-pressed")).toBe("false");
  });

  it("marks whichever column is open, whichever kind it holds", () => {
    const courses = mountRail({ libraryOpen: true, libraryFocus: "course" });
    expect(courses.find('[data-rail="course"]').attributes("aria-pressed")).toBe("true");
    expect(courses.find('[data-rail="paper"]').attributes("aria-pressed")).toBe("false");
    const papers = mountRail({ libraryOpen: true, libraryFocus: "paper" });
    expect(papers.find('[data-rail="paper"]').attributes("aria-pressed")).toBe("true");
    expect(papers.find('[data-rail="course"]').attributes("aria-pressed")).toBe("false");
    const specs = mountRail({ libraryOpen: true, libraryFocus: "spec" });
    expect(specs.find('[data-rail="spec"]').attributes("aria-pressed")).toBe("true");
    expect(specs.find('[data-rail="paper"]').attributes("aria-pressed")).toBe("false");
  });

  it("marks nothing active when no column is open in the reader", () => {
    const w = mountRail({ libraryOpen: false });
    expect(w.findAll('[aria-pressed="true"]')).toHaveLength(0);
  });

  it("reports which column was asked for, without deciding open/closed itself", async () => {
    const w = mountRail();
    await w.find('[data-rail="paper"]').trigger("click");
    await w.find('[data-rail="spec"]').trigger("click");
    await w.find('[data-rail="course"]').trigger("click");
    expect(w.emitted("library")).toEqual([["paper"], ["spec"], ["course"]]);
  });
});
