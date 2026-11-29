import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import SideRail from "./SideRail.vue";

function mountRail(props: Partial<{ view: "reader" | "discover"; libraryOpen: boolean; libraryFocus: "all" | "paper" }> = {}) {
  return mount(SideRail, { props: { view: "reader", libraryOpen: false, libraryFocus: "all", ...props } });
}

describe("SideRail", () => {
  it("renders the three entries in order", () => {
    const w = mountRail();
    expect(w.findAll("[data-rail]").map((b) => b.attributes("data-rail"))).toEqual(["discover", "library", "papers"]);
  });

  it("marks 探索 active while the discover page is showing", () => {
    const w = mountRail({ view: "discover", libraryOpen: true });
    expect(w.find('[data-rail="discover"]').attributes("aria-pressed")).toBe("true");
    expect(w.find('[data-rail="library"]').attributes("aria-pressed")).toBe("false");
  });

  it("marks the library entry that matches the column's focus", () => {
    const all = mountRail({ libraryOpen: true, libraryFocus: "all" });
    expect(all.find('[data-rail="library"]').attributes("aria-pressed")).toBe("true");
    expect(all.find('[data-rail="papers"]').attributes("aria-pressed")).toBe("false");
    const papers = mountRail({ libraryOpen: true, libraryFocus: "paper" });
    expect(papers.find('[data-rail="library"]').attributes("aria-pressed")).toBe("false");
    expect(papers.find('[data-rail="papers"]').attributes("aria-pressed")).toBe("true");
  });

  it("marks nothing active when the column is closed in the reader", () => {
    const w = mountRail({ libraryOpen: false });
    expect(w.findAll('[aria-pressed="true"]')).toHaveLength(0);
  });

  it("emits discover and library(focus) without deciding open/closed itself", async () => {
    const w = mountRail();
    await w.find('[data-rail="discover"]').trigger("click");
    await w.find('[data-rail="library"]').trigger("click");
    await w.find('[data-rail="papers"]').trigger("click");
    expect(w.emitted("discover")).toHaveLength(1);
    expect(w.emitted("library")).toEqual([[ "all" ], ["paper"]]);
  });
});
