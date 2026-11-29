import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import DiscoverView from "./DiscoverView.vue";
import type { Course, FeedPaper } from "../api";

const discoverPapers = vi.fn();
const probePaper = vi.fn();
const importPaper = vi.fn();
const probeSpec = vi.fn();
const importSpec = vi.fn();
// Only the four functions this view calls go through the api module; the
// library store is given a fake backend in beforeEach, so `...actual` is kept
// for the types/consts without ever reaching for Tauri's invoke().
vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    listCourses: vi.fn(async () => ({ activeCourseId: "", courses: [] })),
    discoverPapers: (...a: unknown[]) => discoverPapers(...a),
    probePaper: (...a: unknown[]) => probePaper(...a),
    importPaper: (...a: unknown[]) => importPaper(...a),
    onPaperProgress: vi.fn(() => Promise.resolve(() => undefined)),
    probeSpec: (...a: unknown[]) => probeSpec(...a),
    importSpec: (...a: unknown[]) => importSpec(...a),
    onSpecProgress: vi.fn(() => Promise.resolve(() => undefined)),
  };
});


const PAPERS: FeedPaper[] = [
  {
    arxivId: "2611.24778",
    version: "2611.24778v1",
    title: "Counterfactual World Models: JEPAs That Reason About \"What If\"",
    authors: ["Randall Balestriero", "Yann LeCun", "Kerda Varaku"],
    abstract: "World models operate in a world they cannot fully observe.",
    published: "2026-11-18",
    primaryCategory: "cs.LG",
    categories: ["cs.LG", "cs.AI"],
    comment: "",
    journalRef: "",
    doi: "",
  },
  {
    arxivId: "2611.11379",
    version: "2611.11379v1",
    title: "Self-Supervised Collapse Prevention with Score-Based Entropy Maximization",
    authors: ["Adarsh Kappiyath", "Silpa Vadakkeeveetil Sreelatha", "Xiatian Zhu", "Ying Wang", "Yann LeCun", "Zihan Xu"],
    abstract: "Diffusion models have demonstrated the effectiveness of score-based objectives.",
    published: "2026-11-08",
    primaryCategory: "cs.LG",
    categories: ["cs.LG"],
    comment: "12 pages, 3 figures",
    journalRef: "",
    doi: "",
  },
];
const COURSE: Course = {
  id: "paper-2611-24778",
  title: PAPERS[0].title,
  instructor: "",
  path: "/tmp/paper",
  dataDir: null,
  transcriptDir: null,
  pageOffset: 0,
  kind: "paper",
};

/** 38.331 as the archive lists it: Rel-16 is the default release. */
const SPEC_PREVIEW = {
  meta: { number: "38.331", title: "NR; Radio Resource Control (RRC) protocol specification", release: 16, version: "16.22.0", code: "gm0", published: "2026/06/30", url: "https://www.3gpp.org/ftp/Specs/archive/38_series/38.331/38331-gm0.zip" },
  versions: [
    { code: "fu0", version: "15.30.0", release: 15, frozen: true, date: "2025/10/10", size: "1886,9 KB" },
    { code: "gm0", version: "16.22.0", release: 16, frozen: true, date: "2026/06/30", size: "2.1 MB" },
    { code: "gl1", version: "16.21.1", release: 16, frozen: false, date: "2026/05/01", size: "2.0 MB" },
  ],
  recommended: { code: "gm0", version: "16.22.0", release: 16, frozen: true, date: "2026/06/30", size: "2.1 MB" },
};
const SPEC_COURSE: Course = { ...COURSE, id: "spec-38-331", title: "3GPP TS 38.331 V15.30.0", kind: "spec" };

function mountView(visible = true) {
  return mount(DiscoverView, { props: { visible }, attachTo: document.body });
}

describe("DiscoverView", () => {
  beforeEach(() => {
    localStorage.clear();
    discoverPapers.mockReset().mockResolvedValue({ query: "cat:cs.LG", total: 242, papers: PAPERS });
    probePaper.mockReset().mockResolvedValue({
      arxivId: "2611.24778",
      title: PAPERS[0].title,
      authors: PAPERS[0].authors,
      abstract: PAPERS[0].abstract,
      year: 2026,
      venue: "",
      sourceUrl: "",
      hasHtml: true,
    });
    importPaper.mockReset().mockResolvedValue(COURSE);
    // the real API answers with the canonical number it was asked about
    probeSpec.mockReset().mockImplementation(async (input: string, release: number) => {
      const number = input.replace(/\s+/g, "").replace(/^TS/i, "").includes(".") ? input.trim() : `${input.slice(0, 2)}.${input.slice(2)}`;
      return { ...SPEC_PREVIEW, meta: { ...SPEC_PREVIEW.meta, number, release } };
    });
    importSpec.mockReset().mockResolvedValue(SPEC_COURSE);
  });

  it("loads the newest papers of a category when shown", async () => {
    const w = mountView();
    await flushPromises();
    expect(discoverPapers).toHaveBeenCalledWith("", "cs.LG", 24);
    const cards = w.findAll('[data-action="pick-paper"]');
    expect(cards).toHaveLength(2);
    expect(cards[0].text()).toContain("Counterfactual World Models");
    expect(cards[0].text()).toContain("Yann LeCun");
    expect(cards[0].text()).toContain("cs.LG");
    expect(cards[0].text()).toContain("2026-11-18");
    expect(w.find('[data-role="discover-meta"]').text()).toContain("共 242 篇");
    // more than four authors are folded, alphaXiv-style
    expect(cards[1].text()).toContain("等 6 人");
  });

  it("does not fetch while hidden and loads once it becomes visible", async () => {
    const w = mountView(false);
    await flushPromises();
    expect(discoverPapers).not.toHaveBeenCalled();
    await w.setProps({ visible: true });
    await flushPromises();
    expect(discoverPapers).toHaveBeenCalledTimes(1);
  });

  it("switches the category and searches by keyword or author", async () => {
    const w = mountView();
    await flushPromises();
    await w.find('[data-role="discover-category"]').setValue("cs.CV");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("", "cs.CV", 24);

    await w.find('[data-mode="search"]').trigger("click");
    await flushPromises();
    await w.find('[data-role="discover-text"]').setValue("sliding window attention");
    await w.find("form").trigger("submit");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("sliding window attention", "", 24);

    await w.find('[data-mode="author"]').trigger("click");
    await flushPromises();
    await w.find('[data-role="discover-text"]').setValue("Yann LeCun");
    await w.find('[data-action="discover-run"]').trigger("click");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("au:Yann LeCun", "", 24);
    expect(w.find('[data-role="discover-meta"]').text()).toContain("au:Yann LeCun");
  });

  it("previews a picked paper in the side pane", async () => {
    const w = mountView();
    await flushPromises();
    expect(w.find('[data-role="preview-empty"]').text()).toContain("点一篇论文");
    await w.find('[data-action="pick-paper"]').trigger("click");
    await flushPromises();
    expect(probePaper).toHaveBeenCalledWith("2611.24778v1");
    const pane = w.find('[data-role="paper-preview-pane"]');
    expect(pane.text()).toContain("Counterfactual World Models");
    expect(pane.text()).toContain("有 HTML 版");
    expect(w.find('[data-role="preview-status"]').text()).toContain("2026");
    expect(w.find('[data-paper-id="2611.24778"]').classes()).toContain("selected");
  });

  it("imports the selected paper with one large button and emits the course", async () => {
    const w = mountView();
    await flushPromises();
    await w.find('[data-action="pick-paper"]').trigger("click");
    await flushPromises();
    const button = w.find('[data-action="import-selected"]');
    expect(button.text()).toBe("导入并阅读");
    await button.trigger("click");
    await flushPromises();
    expect(importPaper).toHaveBeenCalledWith("2611.24778v1");
    expect(w.emitted("imported")?.[0]).toEqual([COURSE]);
    expect(w.find('[data-action="import-selected"]').text()).toBe("已导入 · 打开阅读");
  });

  it("saves a search or an author as a source and recalls it", async () => {
    const w = mountView();
    await flushPromises();
    expect(w.find('[data-action="save-source"]').exists()).toBe(false);
    await w.find('[data-mode="author"]').trigger("click");
    await w.find('[data-role="discover-text"]').setValue("Yann LeCun");
    await w.find('[data-action="save-source"]').trigger("click");
    const chips = w.findAll('[data-role="discover-sources"] [data-source]');
    expect(chips).toHaveLength(1);
    expect(chips[0].text()).toContain("Yann LeCun");
    // leaving and coming back via another mode, the chip restores the query
    await w.find('[data-mode="latest"]').trigger("click");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("", "cs.LG", 24);
    await chips[0].trigger("click");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("au:Yann LeCun", "", 24);
    // and the × drops it
    await w.find('[data-action="remove-source"]').trigger("click");
    expect(w.find('[data-role="discover-sources"]').exists()).toBe(false);
    expect(JSON.parse(localStorage.getItem("matrixstudy.discover.sources") ?? "[]")).toEqual([]);
  });

  it("shows the API error instead of a list", async () => {
    discoverPapers.mockRejectedValue(new Error("连接 arXiv 失败"));
    const w = mountView();
    await flushPromises();
    expect(w.find('[data-role="discover-error"]').text()).toContain("连接 arXiv 失败");
    expect(w.find('[data-role="discover-list"]').exists()).toBe(false);
  });

  it("closes on Escape unless an import is running", async () => {
    const w = mountView();
    await flushPromises();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect(w.emitted("close")).toHaveLength(1);
  });

  it("opens on 3GPP when asked, listing only the 5G common specs and probing on click", async () => {
    const w = mount(DiscoverView, { props: { visible: true, source: "spec" }, attachTo: document.body });
    await flushPromises();
    expect(discoverPapers).not.toHaveBeenCalled();
    expect(w.find('[data-source="spec"]').attributes("aria-selected")).toBe("true");
    const specs = w.findAll("[data-spec]");
    expect(specs.map((li) => li.attributes("data-spec"))).toContain("38.331");
    expect(specs.map((li) => li.attributes("data-spec") ?? "")).toEqual(
      specs.map(() => expect.stringMatching(/^38\./)),
    );
    expect(w.find('[data-role="spec-meta"]').text()).toContain("Rel-16");
    expect((w.find('[data-role="spec-release"]').element as HTMLSelectElement).value).toBe("16");

    await w.find('[data-action="pick-spec"][data-spec="38.331"], [data-spec="38.331"] [data-action="pick-spec"]').trigger("click");
    await flushPromises();
    expect(probeSpec).toHaveBeenCalledWith("38.331", 16);
    expect(w.find('[data-role="spec-preview-pane"]').text()).toContain("TS 38.331");
    expect(w.find('[data-role="spec-status"]').text()).toContain("16.22.0");
    const versions = w.findAll('[data-action="choose-version"]');
    expect(versions).toHaveLength(3);
    expect(versions[0].text()).toContain("冻结");
    // recommended on top, the rest newest first
    expect(versions.map((b) => b.attributes("data-version")).slice(0, 3)).toEqual(["gm0", "gl1", "fu0"]);
    expect(versions[1].text()).toContain("草案");
    expect(w.find('[data-action="import-spec"]').text()).toBe("导入并阅读");
  });

  it("re-probes when the release changes and imports the chosen spec version", async () => {
    const w = mount(DiscoverView, { props: { visible: true, source: "spec" }, attachTo: document.body });
    await flushPromises();
    const input = w.find('[data-role="spec-number"]');
    await input.setValue("38.321");
    await w.find("form[data-role=\"spec-search\"]").trigger("submit");
    await flushPromises();
    expect(probeSpec).toHaveBeenLastCalledWith("38.321", 16);

    await w.find('[data-role="spec-release"]').setValue("15");
    await flushPromises();
    expect(probeSpec).toHaveBeenLastCalledWith("38.321", 15);

    // an explicit draft pick wins over the recommended frozen version (the
    // chosen code is sent as-is; the release stays what the picker shows)
    await w.findAll('[data-action="choose-version"]')[1].trigger("click");
    await w.find('[data-action="import-spec"]').trigger("click");
    await flushPromises();
    expect(importSpec).toHaveBeenCalledWith("38.321", 15, "gl1");
    expect(w.emitted("imported")?.[0]).toEqual([SPEC_COURSE]);
    expect(w.find('[data-action="import-spec"]').text()).toBe("已导入 · 打开阅读");
  });

  it("shows the 3GPP error in the spec pane", async () => {
    probeSpec.mockRejectedValue(new Error("https://www.3gpp.org/ 里没有找到 99.999 的版本（规范号是否正确？）"));
    const w = mount(DiscoverView, { props: { visible: true, source: "spec" }, attachTo: document.body });
    await flushPromises();
    await w.find('[data-spec="38.300"] [data-action="pick-spec"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="spec-error"]').text()).toContain("规范号是否正确");
    expect(w.find('[data-role="spec-preview-pane"]').exists()).toBe(true);
  });
});
