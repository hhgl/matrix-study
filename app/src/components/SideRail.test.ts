import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import SideRail from "./SideRail.vue";

function mountRail(props: Partial<{ papersPage: boolean; libraryOpen: boolean }> = {}) {
  return mount(SideRail, { props: { papersPage: false, libraryOpen: false, ...props } });
}

describe("SideRail", () => {
  it("has exactly two entries: papers (search + imported, one place) and courses", () => {
    const w = mountRail();
    expect(w.findAll("[data-rail]").map((b) => b.attributes("data-rail"))).toEqual(["papers", "library"]);
    expect(w.find('[data-rail="papers"]').text()).toContain("论文");
    expect(w.find('[data-rail="library"]').text()).toContain("课程");
  });

  it("marks 论文 active while the papers page is showing, even with the column open", () => {
    const w = mountRail({ papersPage: true, libraryOpen: true });
    expect(w.find('[data-rail="papers"]').attributes("aria-pressed")).toBe("true");
    expect(w.find('[data-rail="library"]').attributes("aria-pressed")).toBe("false");
  });

  it("marks 课程 active when the column is open in the reader", () => {
    const w = mountRail({ libraryOpen: true });
    expect(w.find('[data-rail="library"]').attributes("aria-pressed")).toBe("true");
    expect(w.find('[data-rail="papers"]').attributes("aria-pressed")).toBe("false");
  });

  it("marks nothing active when the column is closed in the reader", () => {
    const w = mountRail({ libraryOpen: false });
    expect(w.findAll('[aria-pressed="true"]')).toHaveLength(0);
  });

  it("emits papers / library without deciding open/closed itself", async () => {
    const w = mountRail();
    await w.find('[data-rail="papers"]').trigger("click");
    await w.find('[data-rail="library"]').trigger("click");
    expect(w.emitted("papers")).toHaveLength(1);
    expect(w.emitted("library")).toHaveLength(1);
  });
});
