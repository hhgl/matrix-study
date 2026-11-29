import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import SideRail from "./SideRail.vue";

function mountRail(props: Partial<{ papersPage: boolean; libraryOpen: boolean; libraryFocus: "course" | "paper" }> = {}) {
  return mount(SideRail, { props: { papersPage: false, libraryOpen: false, libraryFocus: "course", ...props } });
}

describe("SideRail", () => {
  it("has two entries — 论文 and 课程 — that each open their own column", () => {
    const w = mountRail();
    expect(w.findAll("[data-rail]").map((b) => b.attributes("data-rail"))).toEqual(["paper", "course"]);
    expect(w.find('[data-rail="paper"]').attributes("title")).toBe("我导入的论文");
    expect(w.find('[data-rail="course"]').attributes("title")).toBe("我的课程");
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
  });

  it("marks nothing active when no column is open in the reader", () => {
    const w = mountRail({ libraryOpen: false });
    expect(w.findAll('[aria-pressed="true"]')).toHaveLength(0);
  });

  it("reports which column was asked for, without deciding open/closed itself", async () => {
    const w = mountRail();
    await w.find('[data-rail="paper"]').trigger("click");
    await w.find('[data-rail="course"]').trigger("click");
    expect(w.emitted("library")).toEqual([["paper"], ["course"]]);
  });
});
