import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import DiscoverView from "./DiscoverView.vue";
import { abstractHead } from "../lib/abstractHead";
import type { BilibiliHit, Course, FeedPaper } from "../api";
import { resetLlmConfigState } from "../composables/useLlmConfig";

const discoverPapers = vi.fn();
const loadPaperNotebooks = vi.fn();
const queueNotebookPapers = vi.fn();
const probePaper = vi.fn();
const importPaper = vi.fn();
const probeSpec = vi.fn();
const importSpec = vi.fn();
const searchBilibili = vi.fn();
const probeBilibili = vi.fn();
const importBilibili = vi.fn();
const bilibiliThumb = vi.fn();
const translateMany = vi.fn();
const getLlmConfig = vi.fn();
// Only the four functions this view calls go through the api module; the
// library store is given a fake backend in beforeEach, so `...actual` is kept
// for the types/consts without ever reaching for Tauri's invoke().
vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    listCourses: vi.fn(async () => ({ activeCourseId: "", courses: [] })),
    discoverPapers: (...a: unknown[]) => discoverPapers(...a),
    loadPaperNotebooks: () => loadPaperNotebooks(),
    queueNotebookPapers: (...a: unknown[]) => queueNotebookPapers(...a),
    probePaper: (...a: unknown[]) => probePaper(...a),
    importPaper: (...a: unknown[]) => importPaper(...a),
    onPaperProgress: vi.fn(() => Promise.resolve(() => undefined)),
    probeSpec: (...a: unknown[]) => probeSpec(...a),
    importSpec: (...a: unknown[]) => importSpec(...a),
    searchBilibili: (...a: unknown[]) => searchBilibili(...a),
    bilibiliThumb: (...a: unknown[]) => bilibiliThumb(...a),
    translateMany: (...a: unknown[]) => translateMany(...a),
    getLlmConfig: (...a: unknown[]) => getLlmConfig(...a),
    probeBilibili: (...a: unknown[]) => probeBilibili(...a),
    importBilibili: (...a: unknown[]) => importBilibili(...a),
    onBilibiliProgress: vi.fn(() => Promise.resolve(() => undefined)),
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
// 宋浩老师's 39-part course: 105,121 s in total, reported by the API as "1752:1".
const BILI_HITS: BilibiliHit[] = [
  { bvid: "BV1d7wAzsE8V", title: "《线性代数》教学视频 3.0版｜宋浩老师", author: "宋浩老师官方", durationSec: 105121, play: 9615525, pic: "//i2.hdslb.com/a.jpg", pubdate: 1617891782, description: "" },
  { bvid: "BV1Ey4y147xn", title: "《线性代数》4小时速成课（不挂科）", author: "框框老师课堂", durationSec: 17584, play: 28077712, pic: "", pubdate: 1617891782, description: "" },
];
const BILI_PREVIEW = {
  title: "《线性代数》教学视频 3.0版｜宋浩老师",
  episodes: [
    { index: 1, title: "第1讲 行列式", durationSec: 1800 },
    { index: 2, title: "第2讲 矩阵", durationSec: 2400 },
  ],
  description: "配套讲义见评论区",
  textbookHints: ["配套电子讲义"],
  links: [],
  accessCodes: [],
  commentsScanned: 20,
  series: true,
};
const BILI_COURSE: Course = { ...COURSE, id: "bili-songhao", title: "《线性代数》教学视频 3.0版｜宋浩老师" };

function mountView(visible = true) {
  return mount(DiscoverView, { props: { visible }, attachTo: document.body });
}

describe("DiscoverView", () => {
  beforeEach(() => {
    localStorage.clear();
    resetLlmConfigState();
    getLlmConfig.mockReset().mockResolvedValue({ providerName: "GLM", baseUrl: "https://x/api", model: "glm-5.3-Flash", hasToken: true, vision: true });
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
    searchBilibili.mockReset().mockResolvedValue(BILI_HITS);
    bilibiliThumb.mockReset().mockResolvedValue("data:image/jpeg;base64,/9j/");
    translateMany.mockReset().mockImplementation(async (texts: string[]) =>
      texts.map((text) =>
        text.startsWith("Counterfactual") ? "反事实世界模型：会推理\"如果\"的 JEPA"
        : text.startsWith("Kevin") || text.startsWith("Randall") ? "兰德尔·巴莱斯特里耶罗，杨立昆"
        : "译文",
      ),
    );
    probeBilibili.mockReset().mockResolvedValue(BILI_PREVIEW);
    importBilibili.mockReset().mockResolvedValue(BILI_COURSE);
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

  it("searches a typed Chinese topic directly from the newest listing", async () => {
    const w = mountView();
    await flushPromises();
    await w.get('[data-role="discover-text"]').setValue("无线电地图相关的论文");
    await w.get('[data-role="discover-search"]').trigger("submit");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("无线电地图相关的论文", "", 24);
    expect(w.get('[data-role="discover-meta"]').text()).toContain("按相关性排序");
    w.unmount();
  });

  it("keeps selections across searches and queues the selected versions into an existing topic", async () => {
    const notebook = { id: "topic", title: "已有专题", question: "", sources: [], notes: [] };
    loadPaperNotebooks.mockResolvedValue([notebook]);
    queueNotebookPapers.mockResolvedValue(notebook);
    const w = mountView();
    await flushPromises();
    await w.findAll("button").find(button => button.text() === "批量选择")!.trigger("click");
    await w.get('input.batch-select').setValue(true);
    discoverPapers.mockResolvedValueOnce({ query: "all:entropy", total: 1, papers: [PAPERS[1]] });
    await w.get('[data-role="discover-text"]').setValue("entropy");
    await w.get('[data-role="discover-search"]').trigger("submit");
    await flushPromises();
    await w.get('input.batch-select').setValue(true);
    await w.findAll("button").find(button => button.text() === "加入专题")!.trigger("click");
    await flushPromises();
    await w.get("form.batch-actions select").setValue("topic");
    await w.get("form.batch-actions").trigger("submit");
    await flushPromises();
    const picks = PAPERS.map(paper => ({ arxivId: paper.version, title: paper.title }));
    expect(queueNotebookPapers).toHaveBeenCalledWith("topic", null, picks);
    expect(w.emitted("notebook-queued")).toEqual([[notebook, PAPERS.map(paper => paper.version)]]);
    expect(importPaper).not.toHaveBeenCalled();
    w.unmount();
  });

  it("adds a Chinese echo under titles and authors when translation is on", async () => {
    localStorage.setItem("matrixstudy.discover.translate", "1");
    const w = mountView();
    await flushPromises();
    await flushPromises();
    // titles and author lines of both papers go in one request; each abstract
    // (a paragraph) is a request of its own
    expect(translateMany).toHaveBeenCalledTimes(2);
    const sent = translateMany.mock.calls[0][0] as string[];
    expect(sent).toContain(PAPERS[0].title);
    expect(sent).toContain(PAPERS[0].authors.join(", "));
    expect(sent).toContain(PAPERS[1].title);
    expect(sent).toHaveLength(4);
    // a card clamps the abstract to two lines: only the first sentences are sent
    expect(translateMany.mock.calls[1][0]).toEqual([abstractHead(PAPERS[0].abstract), abstractHead(PAPERS[1].abstract)]);
    expect(translateMany.mock.calls[1][0][0].length).toBeLessThan(PAPERS[0].abstract.length + 1);
    expect(w.find('[data-role="card-abstract-zh"]').text()).toBe("译文");
    const card = w.find('[data-paper-id="2611.24778"]');
    expect(card.find('[data-role="card-title-zh"]').text()).toBe("反事实世界模型：会推理\"如果\"的 JEPA");
    expect(card.find('[data-role="card-authors-zh"]').text()).toBe("兰德尔·巴莱斯特里耶罗，杨立昆");
    // the English line is still there
    expect(card.find(".card-title").text()).toContain("Counterfactual World Models");
    expect(w.find('[data-action="toggle-translate"]').attributes("aria-pressed")).toBe("true");
    // the preview pane echoes the same translations
    await w.find('[data-action="pick-paper"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="preview-title-zh"]').text()).toContain("反事实世界模型");
    expect(w.find('[data-role="preview-abstract-zh"]').text()).toBe("译文");
    // the preview pane shows the whole paragraph: it is translated once the paper is picked
    expect(translateMany.mock.calls[2][0]).toEqual([PAPERS[0].abstract]);
    expect(translateMany).toHaveBeenCalledTimes(3);
  });

  it("does not translate by default and stops when toggled off", async () => {
    const w = mountView();
    await flushPromises();
    await flushPromises();
    expect(translateMany).not.toHaveBeenCalled();
    expect(w.find('[data-role="card-title-zh"]').exists()).toBe(false);
    await w.find('[data-action="toggle-translate"]').trigger("click");
    await flushPromises();
    await flushPromises();
    expect(translateMany).toHaveBeenCalledTimes(2);
    expect(w.find('[data-role="card-title-zh"]').exists()).toBe(true);
    await w.find('[data-action="toggle-translate"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="card-title-zh"]').exists()).toBe(false);
    expect(localStorage.getItem("matrixstudy.discover.translate")).toBe("0");
  });

  it("sends a long listing in small batches so a reasoning model can answer", async () => {
    localStorage.setItem("matrixstudy.discover.translate", "1");
    const many = Array.from({ length: 12 }, (_, i) => ({ ...PAPERS[0], arxivId: `2611.2500${i}`, title: `Paper number ${i} on a long listing` }));
    discoverPapers.mockReset().mockResolvedValue({ query: "cat:cs.LG", total: 12, papers: many });
    const w = mountView();
    await flushPromises();
    await flushPromises();
    await flushPromises();
    // 12 papers: titles + author lines (24) go 10 + 10 + 4, then each abstract alone
    const sizes = translateMany.mock.calls.map((call) => (call[0] as string[]).length);
    expect(sizes).toEqual([10, 10, 4, 3, 3, 3, 3]);
    expect(w.findAll('[data-role="card-title-zh"]')).toHaveLength(12);
    expect(w.findAll('[data-role="card-abstract-zh"]')).toHaveLength(12);
  });

  it("shows a title echo that the model ended with a newline", async () => {
    localStorage.setItem("matrixstudy.discover.translate", "1");
    // the real backend keeps the line break the model appended to the last line
    translateMany.mockReset().mockImplementation(async (texts: string[]) =>
      texts.map((text) => (text === PAPERS[0].title ? "反事实世界模型：会推理\"如果\"的 JEPA\n" : text)),
    );
    const w = mountView();
    await flushPromises();
    await flushPromises();
    await flushPromises();
    const first = w.find('[data-paper-id="2611.24778"]');
    expect(first.find('[data-role="card-title-zh"]').text()).toBe("反事实世界模型：会推理\"如果\"的 JEPA");
    expect(first.find('[data-role="card-authors-zh"]').exists()).toBe(false);
  });

  it("accepts a translation that keeps many English terms in brackets", async () => {
    localStorage.setItem("matrixstudy.discover.translate", "1");
    // 2 CJK runs around 3 English terms: under a third of the letters, still a translation
    translateMany.mockReset().mockImplementation(async (texts: string[]) =>
      texts.map((text) => (text === PAPERS[0].title ? "分词（Tokenisation）不在 APX 类中" : text)),
    );
    const w = mountView();
    await flushPromises();
    await flushPromises();
    await flushPromises();
    expect(w.find('[data-role="card-title-zh"]').text()).toBe("分词（Tokenisation）不在 APX 类中");
  });

  it("does not print an unchanged name list twice", async () => {
    localStorage.setItem("matrixstudy.discover.translate", "1");
    // the model sends the second paper's author line back verbatim (no established Chinese names)
    translateMany.mockReset().mockImplementation(async (texts: string[]) =>
      texts.map((text) => (text.includes("Kappiyath") ? text : "中文译文")),
    );
    const w = mountView();
    await flushPromises();
    await flushPromises();
    const first = w.find('[data-paper-id="2611.24778"]');
    const second = w.find('[data-paper-id="2611.11379"]');
    expect(first.find('[data-role="card-authors-zh"]').text()).toBe("中文译文");
    // unchanged English is not a translation: no echo, no duplicate
    expect(second.find('[data-role="card-authors-zh"]').exists()).toBe(false);
    expect(second.text().match(/Kappiyath/g)?.length).toBe(1);
  });

  it("keeps the listing when translation fails", async () => {
    localStorage.setItem("matrixstudy.discover.translate", "1");
    translateMany.mockReset().mockRejectedValue(new Error("模型离线"));
    const w = mountView();
    await flushPromises();
    await flushPromises();
    expect(w.findAll('[data-action="pick-paper"]')).toHaveLength(2);
    expect(w.find('[data-role="discover-error"]').exists()).toBe(false);
    expect(w.find('[data-role="card-title-zh"]').exists()).toBe(false);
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

  it("ignores a late result after changing search mode", async () => {
    let finish!: (result: { query: string; total: number; papers: FeedPaper[] }) => void;
    discoverPapers.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
      .mockResolvedValueOnce({ query: "new", total: 1, papers: [PAPERS[1]] });
    const w = mountView();
    await w.get('[data-mode="author"]').trigger("click");
    await flushPromises();
    finish({ query: "old", total: 1, papers: [PAPERS[0]] });
    await flushPromises();
    expect(w.find('[data-paper-id="2611.11379"]').exists()).toBe(true);
    expect(w.find('[data-paper-id="2611.24778"]').exists()).toBe(false);
    w.unmount();
  });

  it("imports the clicked card even if another card is previewed", async () => {
    const w = mountView();
    await flushPromises();
    await w.get('[data-paper-id="2611.24778"] [data-action="import-paper"]').trigger("click");
    await w.get('[data-paper-id="2611.11379"] [data-action="pick-paper"]').trigger("click");
    await flushPromises();
    expect(importPaper).toHaveBeenCalledExactlyOnceWith("2611.24778v1");
    w.unmount();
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

  it("searches B 站 courses, previews the parts and imports the series", async () => {
    const w = mount(DiscoverView, { props: { visible: true, source: "bilibili" }, attachTo: document.body });
    await flushPromises();
    expect(discoverPapers).not.toHaveBeenCalled();
    expect(searchBilibili).not.toHaveBeenCalled(); // nothing searched until the user asks
    // no catalogue tabs: the entry point decides which catalogue is shown
    expect(w.find('[role="tablist"]').exists()).toBe(false);
    expect(w.find('[data-role="discover-kind"]').text()).toBe("B 站课程");
    expect(w.find('[data-role="preview-empty"]').text()).toContain("搜索后点一个视频");

    // an empty keyword is explained instead of firing a request
    await w.find('[data-action="bili-search"]').trigger("click");
    await flushPromises();
    expect(searchBilibili).not.toHaveBeenCalled();
    expect(w.find('[data-role="bili-error"]').text()).toContain("输入课程关键词");

    await w.find('[data-role="bili-text"]').setValue("线性代数 宋浩");
    await w.find('[data-action="bili-search"]').trigger("submit");
    await flushPromises();
    expect(searchBilibili).toHaveBeenCalledWith("线性代数 宋浩", 1, "totalrank");
    const cards = w.findAll("[data-bvid]");
    expect(cards.map((li) => li.attributes("data-bvid"))).toEqual(["BV1d7wAzsE8V", "BV1Ey4y147xn"]);
    // total length, not the API's "1752:1" minutes:seconds
    expect(cards[0].text()).toContain("29:12:01");
    expect(cards[0].text()).toContain("962 万");
    // The page cannot load the CDN directly: the cover goes through the backend and comes back as a data URL.
    expect(bilibiliThumb).toHaveBeenCalledWith("https://i2.hdslb.com/a.jpg");
    await flushPromises();
    expect(cards[0].find("img.thumb").attributes("src")).toBe("data:image/jpeg;base64,/9j/");
    // one page of 20 is "more"; two hits are not
    expect(w.find('[data-action="bili-more"]').exists()).toBe(false);

    // sort order is passed through
    await w.find('[data-role="bili-order"]').setValue("click");
    await flushPromises();
    expect(searchBilibili).toHaveBeenLastCalledWith("线性代数 宋浩", 1, "click");

    await cards[0].find('[data-action="pick-bili"]').trigger("click");
    await flushPromises();
    expect(probeBilibili).toHaveBeenCalledWith("https://www.bilibili.com/video/BV1d7wAzsE8V");
    const pane = w.find('[data-role="bili-preview-pane"]');
    expect(pane.text()).toContain("合集 2 P");
    // the pane totals the parts it lists (30:00 + 40:00)
    expect(pane.text()).toContain("共 1:10:00");
    expect(pane.text()).toContain("已扫描评论 20");
    expect(pane.text()).toContain("P1");
    expect(pane.text()).toContain("第1讲 行列式");
    expect(pane.text()).toContain("配套电子讲义");

    await w.find('[data-action="import-bili"]').trigger("click");
    await flushPromises();
    expect(importBilibili).toHaveBeenCalledWith("https://www.bilibili.com/video/BV1d7wAzsE8V");
    expect(w.emitted("imported")?.[0]).toEqual([BILI_COURSE]);
    expect(w.find('[data-action="import-bili"]').text()).toContain("已导入");
  });

  it("shows a B 站 search failure in the pane", async () => {
    searchBilibili.mockRejectedValueOnce(new Error("B 站搜索失败：请求错误"));
    const w = mount(DiscoverView, { props: { visible: true, source: "bilibili" }, attachTo: document.body });
    await flushPromises();
    await w.find('[data-role="bili-text"]').setValue("x");
    await w.find('[data-action="bili-search"]').trigger("submit");
    await flushPromises();
    expect(w.find('[data-role="bili-error"]').text()).toContain("请求错误");
    expect(w.find('[data-role="bili-empty"]').exists()).toBe(false);
  });

  it("opens on 3GPP when asked, listing only the 5G common specs and probing on click", async () => {
    const w = mount(DiscoverView, { props: { visible: true, source: "spec" }, attachTo: document.body });
    await flushPromises();
    expect(discoverPapers).not.toHaveBeenCalled();
    expect(w.find('[data-role="discover-kind"]').text()).toBe("3GPP 规范");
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
