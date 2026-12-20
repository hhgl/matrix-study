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
  episodes: [
    {
      id: "p15",
      title: "p15 习题课、复习课",
      videoFile: "p15.mp4",
      transcriptFile: "p15.json",
      durationSec: 9000,
      segments: [],
      kind: "review",
    },
    {
      id: "p16",
      title: "p16 习题课、复习课",
      videoFile: "p16.mp4",
      transcriptFile: "p16.json",
      durationSec: 9000,
      segments: [],
      kind: "review",
    },
    {
      id: "p01",
      title: "p01 第0章-复习与引申",
      videoFile: "p01.mp4",
      transcriptFile: "p01.json",
      durationSec: 9000,
      segments: [],
    },
  ],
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

  it("hides the page chip for sections without book pages (no-textbook courses)", () => {
    const pinia = createPinia();
    setActivePinia(pinia);
    const store = useIndexStore();
    store.index = {
      ...SAMPLE,
      chapters: [{
        number: "1",
        title: "介绍",
        sections: [
          { number: "1.1", title: "有教材页", bookPage: 19, pdfPage: 27 },
          { number: "1.2", title: "无教材页", bookPage: 0, pdfPage: 0 },
        ],
      }],
    };
    store.loaded = true;
    const wrapper = mount(IndexTree, { global: { plugins: [pinia] } });
    const noPage = wrapper.find('[data-section="1.2"]');
    expect(noPage.find(".section-page").exists()).toBe(false);
    expect(wrapper.find('[data-section="1.1"] .section-page').text()).toBe("p.19");
    wrapper.unmount();
  });

  it("uses the title to distinguish spec entries that share a clause number", async () => {
    const pinia = createPinia();
    setActivePinia(pinia);
    const store = useIndexStore();
    store.index = {
      ...SAMPLE,
      chapters: [{
        number: "5",
        title: "Procedures",
        sections: [
          { number: "5.2", title: "System information", bookPage: 20, pdfPage: 20 },
          { number: "5.2", title: "a On-demand information", bookPage: 21, pdfPage: 21 },
        ],
      }],
    };
    store.loaded = true;
    const wrapper = mount(IndexTree, {
      props: { spec: true, plainNumbers: true, activeSection: "5.2 a On-demand information" },
    });
    expect(wrapper.findAll(".section-item.active")).toHaveLength(1);
    const selected = wrapper.get('[aria-current="location"]');
    await selected.trigger("keydown", { key: "Enter" });
    expect(wrapper.emitted("select-spec")).toEqual([["5.2 a On-demand information"]]);
  });

  it("uses the clicked paper entry's page when all section numbers are empty", async () => {
    const pinia = createPinia();
    setActivePinia(pinia);
    const store = useIndexStore();
    const sections = [
      { number: "", title: "Abstract", bookPage: 1, pdfPage: 1 },
      { number: "", title: "II Method", bookPage: 2, pdfPage: 2 },
      { number: "", title: "III Results", bookPage: 4, pdfPage: 4 },
    ];
    store.index = {
      ...SAMPLE,
      chapters: sections.map((section) => ({ ...section, sections: [section] })),
      episodes: [],
    };
    store.loaded = true;
    const wrapper = mount(IndexTree, { props: { paper: true, paperSection: sections[2] } });
    await wrapper.findAll("[data-section]")[2].trigger("click");
    expect(wrapper.emitted("select-paper")?.[0]).toEqual([sections[2]]);
    expect(wrapper.get('[aria-current="location"]').text()).toContain("III Results");
  });

  it("renders nothing (and does not throw) before the index is loaded", () => {
    setActivePinia(createPinia());
    const wrapper = mount(IndexTree);
    expect(wrapper.text().trim()).toBe("");
  });
});

describe("IndexTree review sessions", () => {
  it("lists review sessions separately and emits their episode id", async () => {
    const { wrapper } = mountTree();
    const items = wrapper.findAll("[data-review-episode]");
    expect(items.length).toBe(2);
    expect(items[0].text()).toContain("p15");
    await items[0].trigger("click");
    expect(wrapper.emitted("select-episode")![0]).toEqual(["p15"]);
  });

  it("hides the review group when there is nothing to list", () => {
    setActivePinia(createPinia());
    const store = useIndexStore();
    store.index = { ...SAMPLE, episodes: [] };
    store.loaded = true;
    const wrapper = mount(IndexTree, { props: { activeSection: "" } });
    expect(wrapper.find("[data-review-group]").exists()).toBe(false);
  });
});
