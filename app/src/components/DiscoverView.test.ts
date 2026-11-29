import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import DiscoverView from "./DiscoverView.vue";
import type { Course, FeedPaper } from "../api";
import { createPinia, setActivePinia } from "pinia";
import { useCoursesStore, type CoursesBackend } from "../stores/courses";

const discoverPapers = vi.fn();
const probePaper = vi.fn();
const importPaper = vi.fn();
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

function mountView(visible = true) {
  return mount(DiscoverView, { props: { visible }, attachTo: document.body });
}

/** The papers page lists what the library already holds, newest import first. */
function primeLibrary() {
  setActivePinia(createPinia());
  const store = useCoursesStore();
  const fake: CoursesBackend = {
    listCourses: vi.fn(async () => ({
      activeCourseId: COURSE.id,
      courses: [
        { id: "course-matrix", title: "工程矩阵理论", instructor: "", path: "/m", dataDir: null, transcriptDir: null, pageOffset: 0 },
        { id: "paper-attn", title: "Attention Is All You Need", instructor: "", path: "/a", dataDir: null, transcriptDir: null, pageOffset: 0, kind: "paper" },
        { ...COURSE, instructor: "Albert Q. Jiang" }, // imported last → shown first
      ],
    })),
    scanCourse: vi.fn(),
    addCourse: vi.fn(),
    switchCourse: vi.fn(async () => COURSE),
    removeCourse: vi.fn(async () => undefined),
  };
  store.bindBackend(fake);
  return store.load();
}

describe("DiscoverView", () => {
  beforeEach(async () => {
    localStorage.clear();
    await primeLibrary();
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

  it("shows the papers already imported above the arXiv feed and opens one in the reader", async () => {
    const w = mountView();
    await flushPromises();
    const mine = w.findAll("[data-my-paper]");
    // only papers, never courses; newest import first
    expect(mine.map((m) => m.attributes("data-my-paper"))).toEqual([COURSE.id, "paper-attn"]);
    expect(w.find('[data-role="my-papers"]').text()).toContain("我导入的论文 2");
    await w.find(`[data-my-paper="${COURSE.id}"] [data-action="open-my-paper"]`).trigger("click");
    expect(w.emitted("open")?.[0]).toEqual([expect.objectContaining({ id: COURSE.id })]);
    // the active paper cannot be removed from here; the other one can
    expect(w.find(`[data-my-paper="${COURSE.id}"] [data-action="remove-my-paper"]`).exists()).toBe(false);
    expect(w.find(`[data-my-paper="paper-attn"] [data-action="remove-my-paper"]`).exists()).toBe(true);
  });

  it("closes on Escape unless an import is running", async () => {
    const w = mountView();
    await flushPromises();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect(w.emitted("close")).toHaveLength(1);
  });
});
