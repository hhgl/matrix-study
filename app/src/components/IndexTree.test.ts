import { describe, it, expect } from "vitest";
import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import IndexTree from "./IndexTree.vue";
import { useIndexStore } from "../stores/index";
import type { Index } from "../lib/segmentQuery";

const SAMPLE: Index = {
  textbook: { title: "T", author: "A", pdfFile: "b.pdf", pageOffset: 8 },
  chapters: [
    {
      number: "1",
      title: "线性空间",
      sections: [
        { number: "1.1", title: "基本概念", bookPage: 19, pdfPage: 27 },
        { number: "1.4", title: "线性映射", bookPage: 37, pdfPage: 45 },
      ],
    },
    {
      number: "2",
      title: "内积空间",
      sections: [
        { number: "2.1", title: "基本概念", bookPage: 59, pdfPage: 67 },
      ],
    },
  ],
  episodes: [],
};

function mountTree(activeSection = "") {
  setActivePinia(createPinia());
  const store = useIndexStore();
  store.index = SAMPLE;
  store.loaded = true;
  return {
    wrapper: mount(IndexTree, { props: { activeSection } }),
    store,
  };
}

describe("IndexTree", () => {
  it("renders every chapter and section", () => {
    const { wrapper } = mountTree();
    const text = wrapper.text();
    expect(text).toContain("线性空间");
    // number and title are sibling spans; check both tokens independently.
    expect(text).toContain("1.1");
    expect(text).toContain("基本概念");
    expect(text).toContain("1.4");
    expect(text).toContain("线性映射");
    expect(text).toContain("2.1");
    expect(text).toContain("内积空间");
  });

  it("emits select with the section number when a section is clicked", async () => {
    const { wrapper } = mountTree();
    const items = wrapper.findAll("[data-section]");
    await items[1].trigger("click"); // 1.4
    expect(wrapper.emitted("select")?.[0]).toEqual(["1.4"]);
  });

  it("marks the active section with an aria/current attribute", () => {
    const { wrapper } = mountTree("1.4");
    const active = wrapper.find('[aria-current="true"]');
    expect(active.text()).toContain("1.4");
  });

  it("renders nothing (and does not throw) before the index is loaded", () => {
    setActivePinia(createPinia());
    const wrapper = mount(IndexTree);
    expect(wrapper.text().trim()).toBe("");
  });
});
