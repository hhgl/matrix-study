import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import AddCourseDialog from "./AddCourseDialog.vue";
import type { Course, CourseScan } from "../api";

const COURSE: Course = {
  id: "new-course",
  title: "大学物理",
  instructor: "张三",
  path: "/media/physics",
  dataDir: null,
  transcriptDir: null,
  pageOffset: 0,
};
const SCAN: CourseScan = {
  path: "/media/physics",
  title: "大学物理",
  videos: ["p01.mp4", "p02.mp4", "p03.mp4"],
  pdf: "book.pdf",
  transcriptFiles: 3,
  hasIndex: false,
  hasCourseware: false,
};

const OCW = {
  title: "通訊高等機率",
  instructor: "陳伯寧",
  handouts: [
    { label: "Syllabus", url: "https://v.example/1.pdf" },
    { label: "Handout 1", url: "https://v.example/2.pdf" },
  ],
  lectures: [{ title: "Lec01", pageUrl: "https://ocw.example/?p=1" }],
  sourceUrl: "https://ocw.example/?p=9",
};

const openFolder = vi.fn();

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...a: unknown[]) => openFolder(...a),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: (...a: unknown[]) => openUrl(...a),
}));

const listCourses = vi.fn();
const probePaper = vi.fn();
const importPaper = vi.fn();
const onPaperProgress = vi.fn();
const discoverPapers = vi.fn();
const FEED_PAPERS = [
  {
    arxivId: "2611.24778v1",
    version: "2611.24778",
    title: "Counterfactual World Models",
    authors: ["Randall Balestriero", "Yann LeCun", "Kerda Varaku"],
    abstract: "Learning a world model from what-if questions.",
    published: "2026-11-18",
    primaryCategory: "cs.LG",
    categories: ["cs.LG"],
    comment: "12 pages",
    journalRef: "",
    doi: "",
  },
  {
    arxivId: "2610.39302v1",
    version: "2610.39302",
    title: "Platonic Representation Hypothesis",
    authors: ["Randall Balestriero", "Yann LeCun"],
    abstract: "Proving the hypothesis.",
    published: "2026-10-29",
    primaryCategory: "cs.LG",
    categories: ["cs.LG"],
    comment: "",
    journalRef: "Nature",
    doi: "",
  },
];

const PAPER = {
  arxivId: "2310.06825",
  title: "Mistral 7B",
  authors: ["Jiang, Albert Q.", "Sablayre", "Mensch, Arthur", "Bamford, Chris"],
  abstract: "We introduce Mistral 7B.",
  year: 2023,
  venue: "",
  sourceUrl: "https://arxiv.org/abs/2310.06825",
  hasHtml: true,
};

const PREVIEW = {
  title: "矩阵论 2022 春",
  episodes: [
    { index: 1, title: "第1讲", durationSec: 3600 },
    { index: 2, title: "第2讲", durationSec: 3000 },
  ],
  description: "教材：《工程矩阵理论》第二版",
  textbookHints: ["教材：《工程矩阵理论》第二版"],
  links: ["https://pan.example.com/s/abc"],
  accessCodes: ["ab12"],
  commentsScanned: 12,
  series: true,
};
const probeBilibili = vi.fn();
const importBilibili = vi.fn();
const attachTextbook = vi.fn();
const downloadTextbook = vi.fn();
const openUrl = vi.fn();
const onBilibiliProgress = vi.fn();
const probeOcw = vi.fn();
const importOcw = vi.fn();
const onOcwProgress = vi.fn();
const cancelTask = vi.fn();
const scanCourse = vi.fn();
const courseStatus = vi.fn();
const addCourse = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    listCourses: (...a: unknown[]) => listCourses(...a),
    scanCourse: (...a: unknown[]) => scanCourse(...a),
    courseStatus: (...a: unknown[]) => courseStatus(...a),
    addCourse: (...a: unknown[]) => addCourse(...a),
    probeBilibili: (...a: unknown[]) => probeBilibili(...a),
    importBilibili: (...a: unknown[]) => importBilibili(...a),
    attachTextbook: (...a: unknown[]) => attachTextbook(...a),
    downloadTextbook: (...a: unknown[]) => downloadTextbook(...a),
    onBilibiliProgress: (...a: unknown[]) => onBilibiliProgress(...a),
    probeOcw: (...a: unknown[]) => probeOcw(...a),
    importOcw: (...a: unknown[]) => importOcw(...a),
    onOcwProgress: (...a: unknown[]) => onOcwProgress(...a),
    cancelTask: (...a: unknown[]) => cancelTask(...a),
    discoverPapers: (...a: unknown[]) => discoverPapers(...a),
    probePaper: (...a: unknown[]) => probePaper(...a),
    importPaper: (...a: unknown[]) => importPaper(...a),
    onPaperProgress: (...a: unknown[]) => onPaperProgress(...a),
  };
});

let pinia: ReturnType<typeof createPinia>;

beforeEach(() => {
  discoverPapers.mockReset().mockResolvedValue({ query: "cat:cs.LG", total: 242, papers: FEED_PAPERS });
  pinia = createPinia();
  setActivePinia(pinia);
  localStorage.clear();
  probePaper.mockReset().mockResolvedValue(PAPER);
  importPaper.mockReset().mockResolvedValue({ ...COURSE, id: "paper-1", title: "Mistral 7B", kind: "paper" });
  onPaperProgress.mockReset().mockResolvedValue(() => {});
  openFolder.mockReset().mockResolvedValue("/media/physics");
  listCourses.mockReset().mockResolvedValue({ activeCourseId: "", courses: [] });
  scanCourse.mockReset().mockResolvedValue(SCAN);
  courseStatus.mockReset().mockResolvedValue({
    videos: 2,
    transcripts: 1,
    episodes: 2,
    chapters: 1,
    sections: 2,
    hasIndex: true,
    placeholderIndex: false,
    textbook: "textbook.pdf",
    textbookPages: 603,
  });
  addCourse.mockReset().mockResolvedValue(COURSE);
  probeBilibili.mockReset().mockResolvedValue(PREVIEW);
  importBilibili.mockReset().mockResolvedValue(COURSE);
  attachTextbook.mockReset().mockResolvedValue(COURSE);
  downloadTextbook.mockReset().mockResolvedValue(null);
  onOcwProgress.mockReset().mockResolvedValue(() => {});
  probeOcw.mockReset().mockResolvedValue(OCW);
  openUrl.mockReset().mockResolvedValue(undefined);
  onBilibiliProgress.mockReset().mockResolvedValue(() => {});
  cancelTask.mockReset().mockResolvedValue(undefined);
});

function mountDialog(visible = true, initialTab: "course" | "paper" = "course") {
  return mount(AddCourseDialog, {
    props: { visible, initialTab },
    global: { plugins: [pinia] },
  });
}

/** v-show sets `display: none` inline; jsdom has no layout, so `isVisible()`
 *  would miss a hidden ancestor. This walks up to the pane instead. */
function shown(w: ReturnType<typeof mountDialog>, selector: string): boolean {
  const el = w.find(selector);
  if (!el.exists()) return false;
  for (let node = el.element as HTMLElement | null; node; node = node.parentElement) {
    if (node.style?.display === "none") return false;
    if (node.classList?.contains("dialog")) break;
  }
  return true;
}

/** Switch the visible form the way a user would (course → source / paper). */
async function showSource(w: ReturnType<typeof mountDialog>, id: "bili" | "ocw" | "local") {
  await w.find(`[data-source="${id}"]`).trigger("click");
}

async function showPaper(w: ReturnType<typeof mountDialog>) {
  await w.find('[data-action="import-tab-paper"]').trigger("click");
}

describe("AddCourseDialog", () => {
  it("renders nothing when hidden", () => {
    const w = mountDialog(false);
    expect(w.find("[data-add-course-dialog]").exists()).toBe(false);
  });

  it("scans a directory and shows what it found", async () => {
    const w = mountDialog();
    await showSource(w, "local");
    await w.find('[data-role="course-path"]').setValue("/media/physics");
    await w.find('[data-action="scan-course"]').trigger("click");
    await flushPromises();
    expect(scanCourse).toHaveBeenCalledWith("/media/physics");
    const summary = w.find('[data-role="scan-summary"]');
    expect(summary.exists()).toBe(true);
    expect(summary.text()).toContain("3 个");
    expect(summary.text()).toContain("book.pdf");
    expect((w.find('[data-role="course-title"]').element as HTMLInputElement).value).toBe(
      "大学物理",
    );
    expect(w.find('[data-action="confirm-add-course"]').attributes("disabled")).toBeUndefined();
  });

  it("adds the course with the edited title and emits it", async () => {
    const w = mountDialog();
    await showSource(w, "local");
    await w.find('[data-role="course-path"]').setValue("/media/physics");
    await w.find('[data-action="scan-course"]').trigger("click");
    await flushPromises();
    await w.find('[data-role="course-title"]').setValue("大学物理（上）");
    await w.find('[data-action="confirm-add-course"]').trigger("click");
    await flushPromises();
    expect(addCourse).toHaveBeenCalledWith("/media/physics", "大学物理（上）", null);
    expect(w.emitted("added")?.[0]).toEqual([COURSE]);
  });

  it("disables adding before a scan succeeds", async () => {
    const w = mountDialog();
    await showSource(w, "local");
    expect(w.find('[data-action="confirm-add-course"]').attributes("disabled")).toBeDefined();
  });

  it("shows the backend error when scanning fails", async () => {
    scanCourse.mockRejectedValue(new Error("目录不存在：/nope"));
    const w = mountDialog();
    await w.find('[data-role="course-path"]').setValue("/nope");
    await w.find('[data-action="scan-course"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="course-error"]').text()).toContain("目录不存在");
    expect(w.find('[data-role="scan-summary"]').exists()).toBe(false);
  });

  it("lets the user pick a folder and scans it right away", async () => {
    const w = mountDialog();
    await showSource(w, "local");
    openFolder.mockResolvedValue("/media/physics");
    await w.find("[data-action='pick-course-dir']").trigger("click");
    await flushPromises();

    expect(openFolder).toHaveBeenCalledWith(
      expect.objectContaining({ directory: true, multiple: false }),
    );
    const input = w.find("[data-role='course-path']").element as HTMLInputElement;
    expect(input.value).toBe("/media/physics");
    expect(scanCourse).toHaveBeenCalledWith("/media/physics");
    expect(w.find("[data-role='scan-videos']").text()).toBe("3 个");
  });

  it("does nothing when the folder picker is cancelled", async () => {
    const w = mountDialog();
    await showSource(w, "local");
    openFolder.mockResolvedValue(null);
    await w.find("[data-action='pick-course-dir']").trigger("click");
    await flushPromises();

    const input = w.find("[data-role='course-path']").element as HTMLInputElement;
    expect(input.value).toBe("");
    expect(scanCourse).not.toHaveBeenCalled();
  });

  it("probes a Bilibili URL and shows the episode count", async () => {
    const w = mountDialog();
    await w.find("[data-role='bilibili-url']").setValue("https://www.bilibili.com/video/BV1xx");
    await w.find("[data-action='probe-bilibili']").trigger("click");
    await flushPromises();

    expect(probeBilibili).toHaveBeenCalledWith("https://www.bilibili.com/video/BV1xx");
    const preview = w.find("[data-role='bilibili-preview']").text();
    expect(preview).toContain("系列课");
    expect(w.find("[data-role='bilibili-comments']").text()).toContain("12");
    expect(preview).toContain("矩阵论 2022 春");
    expect(preview).toContain("2 集");
    expect(preview).toContain("110 分钟");
    const title = w.find("[data-role='bilibili-title']").element as HTMLInputElement;
    expect(title.value).toBe("矩阵论 2022 春");
  });

  it("downloads a Bilibili course and emits it", async () => {
    const w = mountDialog();
    await w.find("[data-role='bilibili-url']").setValue("https://www.bilibili.com/video/BV1xx");
    await w.find("[data-action='probe-bilibili']").trigger("click");
    await flushPromises();
    await w.find("[data-role='bilibili-base']").setValue("/media/courses");
    await w.find("[data-action='import-bilibili']").trigger("click");
    await flushPromises();

    expect(importBilibili).toHaveBeenCalledWith(
      "https://www.bilibili.com/video/BV1xx",
      "/media/courses",
      "矩阵论 2022 春",
    );
    const summary = w.find('[data-role="import-summary"]');
    expect(summary.exists()).toBe(true);
    expect(summary.text()).toContain("2 集");
    expect(summary.text()).toContain("textbook.pdf");
    expect(summary.text()).toContain("603 页");
    await w.find('[data-action="open-imported-course"]').trigger("click");
    expect(w.emitted("added")?.[0]).toEqual([COURSE]);
  });

  it("keeps the import button disabled until a URL is probed", async () => {
    const w = mountDialog();
    const button = w.find("[data-action='import-bilibili']");
    expect(button.attributes("disabled")).toBeDefined();
  });

  it("shows the textbook the description mentions and searches for it", async () => {
    const w = mountDialog();
    await w.find("[data-role='bilibili-url']").setValue("https://www.bilibili.com/video/BV1xx");
    await w.find("[data-action='probe-bilibili']").trigger("click");
    await flushPromises();

    const hints = w.find("[data-role='bilibili-hints']").text();
    expect(hints).toContain("工程矩阵理论");

    await w.find("[data-action='search-textbook']").trigger("click");
    expect(openUrl).toHaveBeenCalledWith(
      expect.stringContaining("bing.com/search"),
    );
  });

  it("attaches a chosen textbook PDF after downloading", async () => {
    const w = mountDialog();
    await w.find("[data-role='bilibili-url']").setValue("https://www.bilibili.com/video/BV1xx");
    await w.find("[data-action='probe-bilibili']").trigger("click");
    await flushPromises();

    openFolder.mockResolvedValue("/media/book.pdf");
    await w.find("[data-action='pick-bilibili-pdf']").trigger("click");
    await flushPromises();
    const pdf = w.find("[data-role='bilibili-pdf']").element as HTMLInputElement;
    expect(pdf.value).toBe("/media/book.pdf");

    await w.find("[data-action='import-bilibili']").trigger("click");
    await flushPromises();
    expect(attachTextbook).toHaveBeenCalledWith("new-course", "/media/book.pdf");
  });

  it("shows the cloud-drive code from the description", async () => {
    const w = mountDialog();
    await w.find("[data-role='bilibili-url']").setValue("https://www.bilibili.com/video/BV1xx");
    await w.find("[data-action='probe-bilibili']").trigger("click");
    await flushPromises();
    expect(w.find("[data-role='bilibili-codes']").text()).toContain("ab12");
  });

  it("downloads the textbook from the description links automatically", async () => {
    const w = mountDialog();
    await w.find("[data-role='bilibili-url']").setValue("https://www.bilibili.com/video/BV1xx");
    await w.find("[data-action='probe-bilibili']").trigger("click");
    await flushPromises();

    downloadTextbook.mockResolvedValue({ ...COURSE, title: "带教材" });
    await w.find("[data-action='import-bilibili']").trigger("click");
    await flushPromises();

    expect(downloadTextbook).toHaveBeenCalledWith("new-course", PREVIEW.links);
    await w.find('[data-action="open-imported-course"]').trigger("click");
    expect(w.emitted("added")?.[0]).toEqual([{ ...COURSE, title: "带教材" }]);
  });

  it("probes an OCW page and previews its handouts", async () => {
    const w = mountDialog();
    await showSource(w, "ocw");
    await w.find("[data-role='ocw-url']").setValue("https://ocw.example/?p=9");
    await w.find("[data-action='probe-ocw']").trigger("click");
    await flushPromises();
    expect(probeOcw).toHaveBeenCalledWith("https://ocw.example/?p=9", "");
    const preview = w.find("[data-role='ocw-preview']");
    expect(preview.text()).toContain("通訊高等機率");
    expect(preview.text()).toContain("2 份讲义");
  });


  it("cancels a running OCW import", async () => {
    let finish: (course: Course) => void = () => {};
    importOcw.mockImplementation(
      () => new Promise<Course>((resolve) => {
        finish = resolve;
      }),
    );
    const w = mountDialog();
    await w.find("[data-role='ocw-url']").setValue("https://ocw.example/?p=9");
    await w.find("[data-action='probe-ocw']").trigger("click");
    await flushPromises();
    await w.find("[data-action='import-ocw']").trigger("click");
    await flushPromises();

    const cancel = w.find("[data-action='cancel-import']");
    expect(cancel.exists()).toBe(true);
    await cancel.trigger("click");
    await flushPromises();
    expect(cancelTask).toHaveBeenCalledTimes(1);

    finish(COURSE);
    await flushPromises();
    await w.find('[data-action="open-imported-course"]').trigger("click");
    expect(w.emitted("added")?.[0]).toEqual([COURSE]);
  });

  it("imports an OCW course with the proxy and title", async () => {
    const w = mountDialog();
    await showSource(w, "ocw");
    await w.find("[data-role='ocw-url']").setValue("https://ocw.example/?p=9");
    await w.find("[data-action='probe-ocw']").trigger("click");
    await flushPromises();
    importOcw.mockResolvedValue({ ...COURSE, title: "OCW 课程" });
    await w.find("[data-role='ocw-proxy']").setValue("http://127.0.0.1:7890");
    await w.find("[data-action='import-ocw']").trigger("click");
    await flushPromises();
    expect(importOcw).toHaveBeenCalledWith(
      "https://ocw.example/?p=9",
      null,
      "http://127.0.0.1:7890",
      "通訊高等機率",
      true,
      true,
      "",
    );
    await w.find('[data-action="open-imported-course"]').trigger("click");
    expect(w.emitted("added")?.[0]).toEqual([{ ...COURSE, title: "OCW 课程" }]);

    await w.find("[data-role='ocw-videos']").setValue(false);
    await w.find("[data-action='import-ocw']").trigger("click");
    await flushPromises();
    expect(importOcw).toHaveBeenLastCalledWith(
      "https://ocw.example/?p=9",
      null,
      "http://127.0.0.1:7890",
      "通訊高等機率",
      false,
      true,
      "",
    );
  });

  it("downloads the videos from a Bilibili mirror when one is given", async () => {
    const w = mountDialog();
    await showSource(w, "ocw");
    await w.find("[data-role='ocw-url']").setValue("https://ocw.example/?p=9");
    await w.find("[data-action='probe-ocw']").trigger("click");
    await flushPromises();
    importOcw.mockResolvedValue(COURSE);
    await w.find("[data-role='ocw-bilibili']").setValue("https://www.bilibili.com/video/BV1v94y1x7gx");
    await w.find("[data-action='import-ocw']").trigger("click");
    await flushPromises();
    expect(importOcw).toHaveBeenLastCalledWith(
      "https://ocw.example/?p=9",
      null,
      "",
      "通訊高等機率",
      true,
      true,
      "https://www.bilibili.com/video/BV1v94y1x7gx",
    );
  });

  it("opens on the course tab with only the Bilibili form visible", () => {
    const w = mountDialog();
    expect(w.find('[data-action="import-tab-course"]').attributes("aria-selected")).toBe("true");
    expect(shown(w, '[data-role="bilibili-url"]')).toBe(true);
    expect(shown(w, '[data-role="ocw-url"]')).toBe(false);
    expect(shown(w, '[data-role="course-path"]')).toBe(false);
    expect(shown(w, '[data-role="paper-input"]')).toBe(false);
  });

  it("opens on the paper tab when asked to and hides every course form", () => {
    const w = mountDialog(true, "paper");
    expect(w.find('[data-action="import-tab-paper"]').attributes("aria-selected")).toBe("true");
    expect(w.find("h2").text()).toBe("添加论文");
    expect(shown(w, '[data-role="paper-input"]')).toBe(true);
    expect(shown(w, '[data-role="bilibili-url"]')).toBe(false);
    expect(shown(w, '[data-role="ocw-url"]')).toBe(false);
    expect(shown(w, '[data-role="course-path"]')).toBe(false);
  });

  it("switches between the three course sources without showing the others", async () => {
    const w = mountDialog();
    await showSource(w, "ocw");
    expect(shown(w, '[data-role="ocw-url"]')).toBe(true);
    expect(shown(w, '[data-role="bilibili-url"]')).toBe(false);
    await showSource(w, "local");
    expect(shown(w, '[data-role="course-path"]')).toBe(true);
    expect(shown(w, '[data-action="confirm-add-course"]')).toBe(true);
    expect(shown(w, '[data-role="ocw-url"]')).toBe(false);
    // the local form's footer must not appear under a URL source
    await showSource(w, "bili");
    expect(shown(w, '[data-action="confirm-add-course"]')).toBe(false);
  });

  it("lists the newest papers of a category when the paper tab opens", async () => {
    const w = mountDialog();
    await showPaper(w);
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("", "cs.LG", 20);
    const rows = w.findAll('[data-role="feed-list"] .feed-item');
    expect(rows).toHaveLength(2);
    expect(rows[0].text()).toContain("Counterfactual World Models");
    expect(rows[0].text()).toContain("Randall Balestriero, Yann LeCun, Kerda Varaku");
    expect(rows[0].text()).toContain("cs.LG");
    expect(rows[0].text()).toContain("2026-11-18");
    expect(rows[0].text()).toContain("12 pages");
    expect(w.find('[data-role="feed-meta"]').text()).toContain("共 242 篇");
  });

  it("switches the category and reloads the listing", async () => {
    const w = mountDialog();
    await showPaper(w);
    await flushPromises();
    await w.find('[data-role="feed-category"]').setValue("cs.CV");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("", "cs.CV", 20);
  });

  it("searches by keyword and by author from the feed bar", async () => {
    const w = mountDialog();
    await showPaper(w);
    await flushPromises();
    await w.find('[data-feed="search"]').trigger("click");
    await flushPromises();
    await w.find('[data-role="feed-text"]').setValue("sliding window attention");
    await w.find('[data-action="feed-refresh"]').trigger("click");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("sliding window attention", "cs.LG", 20);
    await w.find('[data-feed="author"]').trigger("click");
    await flushPromises();
    await w.find('[data-role="feed-text"]').setValue("Yann LeCun");
    await w.find('[data-action="feed-refresh"]').trigger("click");
    await flushPromises();
    expect(discoverPapers).toHaveBeenLastCalledWith("au:Yann LeCun", "cs.LG", 20);
  });

  it("picks a listed paper, probes it and enables the import button", async () => {
    probePaper.mockResolvedValue({ ...PAPER, arxivId: "2611.24778" });
    const w = mountDialog();
    await showPaper(w);
    await flushPromises();
    await w.find('[data-action="feed-pick"]').trigger("click");
    await flushPromises();
    expect(probePaper).toHaveBeenCalledWith("2611.24778");
    expect((w.find('[data-role="paper-input"]').element as HTMLInputElement).value).toBe("2611.24778");
    expect(w.find('[data-action="import-paper"]').attributes("disabled")).toBeUndefined();
  });

  it("shows the feed error instead of a list when arXiv fails", async () => {
    discoverPapers.mockRejectedValue(new Error("连接 arXiv 失败"));
    const w = mountDialog();
    await showPaper(w);
    await flushPromises();
    expect(w.find('[data-role="feed-error"]').text()).toContain("连接 arXiv 失败");
    expect(w.find('[data-role="feed-list"]').exists()).toBe(false);
  });

  it("emits close from the cancel button", async () => {
    const w = mountDialog();
    await w.find('[data-action="cancel-add-course"]').trigger("click");
    expect(w.emitted("close")).toHaveLength(1);
  });

  it("summarises what the import produced and warns about gaps", async () => {
    courseStatus.mockResolvedValue({
      videos: 14,
      transcripts: 9,
      episodes: 14,
      chapters: 1,
      sections: 17,
      hasIndex: true,
      placeholderIndex: false,
      textbook: null,
      textbookPages: null,
    });
    const w = mountDialog();
    await w.find("[data-role='ocw-url']").setValue("https://ocw.example/?p=9");
    await w.find("[data-action='probe-ocw']").trigger("click");
    await flushPromises();
    await w.find("[data-action='import-ocw']").trigger("click");
    await flushPromises();

    const summary = w.find('[data-role="import-summary"]');
    expect(summary.text()).toContain("14 集");
    expect(summary.text()).toContain("9 集");
    expect(summary.text()).toContain("未附教材");
    expect(summary.text()).toContain("1 章 17 节");
    const warnings = w.find('[data-role="summary-warnings"]').text();
    expect(warnings).toContain("9/14");
    expect(warnings).toContain("没有教材 PDF");
  });

  it("previews an arXiv paper before importing it", async () => {
    const w = mountDialog();
    await showPaper(w);
    await flushPromises();
    await w.find("[data-role='paper-input']").setValue("2310.06825");
    await w.find("[data-action='probe-paper']").trigger("click");
    await flushPromises();

    expect(probePaper).toHaveBeenCalledWith("2310.06825");
    const preview = w.find("[data-role='paper-preview']");
    expect(preview.text()).toContain("Mistral 7B");
    expect(preview.text()).toContain("2023");
    expect(preview.text()).toContain("HTML");
  });

  it("imports a paper with the chosen folder", async () => {
    const w = mountDialog();
    await showPaper(w);
    await w.find("[data-role='paper-input']").setValue("https://arxiv.org/abs/2310.06825");
    await w.find("[data-action='probe-paper']").trigger("click");
    await flushPromises();
    await w.find("[data-role='paper-base']").setValue("/papers");
    await w.find("[data-action='import-paper']").trigger("click");
    await flushPromises();

    expect(importPaper).toHaveBeenCalledWith(
      "https://arxiv.org/abs/2310.06825",
      "/papers",
    );
    expect(w.find('[data-role="import-summary"]').exists()).toBe(true);
  });
});
