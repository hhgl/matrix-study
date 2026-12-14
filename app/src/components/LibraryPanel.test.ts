import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import LibraryPanel from "./LibraryPanel.vue";
import { useCoursesStore, type CoursesBackend } from "../stores/courses";
import type { Course, CourseStatus } from "../api";

const courseStatuses = vi.fn();
vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return { ...actual, courseStatuses: (...a: unknown[]) => courseStatuses(...a) };
});

const COURSES: Course[] = [
  { id: "matrix", title: "工程矩阵理论", instructor: "", path: "/a", dataDir: null, transcriptDir: null, pageOffset: 0 },
  { id: "ocw", title: "通訊高等機率（NYCU OCW）", instructor: "陳伯寧", path: "/b", dataDir: null, transcriptDir: null, pageOffset: 0 },
];
const PAPERS: Course[] = [
  { id: "paper-mistral", title: "Mistral 7B", instructor: "", path: "/c", dataDir: null, transcriptDir: null, pageOffset: 0, kind: "paper" },
  { id: "paper-attn", title: "Attention Is All You Need", instructor: "", path: "/d", dataDir: null, transcriptDir: null, pageOffset: 0, kind: "paper" },
];
const SPECS: Course[] = [
  { id: "spec-38-331", title: "3GPP TS 38.331 V15.30.0", instructor: "3GPP", path: "/e", dataDir: null, transcriptDir: null, pageOffset: 0, kind: "spec" },
];
const STATUSES: Record<string, CourseStatus> = {
  "spec-38-331": { videos: 0, transcripts: 0, episodes: 0, chapters: 16, sections: 676, hasIndex: true, placeholderIndex: false, textbook: null, textbookPages: null },
  matrix: { videos: 16, transcripts: 17, episodes: 16, chapters: 7, sections: 31, hasIndex: true, placeholderIndex: false, textbook: "t.pdf", textbookPages: 222 },
  ocw: { videos: 14, transcripts: 14, episodes: 14, chapters: 1, sections: 17, hasIndex: true, placeholderIndex: false, textbook: "textbook.pdf", textbookPages: 603 },
  "paper-mistral": { videos: 0, transcripts: 0, episodes: 0, chapters: 0, sections: 0, hasIndex: true, placeholderIndex: false, textbook: "paper.pdf", textbookPages: 9 },
};

let backend: { switchCourse: ReturnType<typeof vi.fn>; removeCourse: ReturnType<typeof vi.fn> };

type PanelProps = Partial<{ open: boolean; focus: "course" | "paper" | "spec" }>;
function mountPanel(props: PanelProps = {}) {
  return mount(LibraryPanel, {
    props: { open: true, focus: "course", ...props },
    attachTo: document.body,
  });
}

describe("LibraryPanel", () => {
  beforeEach(() => {
    localStorage.clear();
    setActivePinia(createPinia());
    const store = useCoursesStore();
    const fake: CoursesBackend = {
      listCourses: vi.fn(async () => ({ activeCourseId: "matrix", courses: [...COURSES, ...PAPERS, ...SPECS] })),
      scanCourse: vi.fn(),
      addCourse: vi.fn(),
      switchCourse: vi.fn(async (id: string) => [...COURSES, ...PAPERS, ...SPECS].find((c) => c.id === id)!),
      removeCourse: vi.fn(async () => undefined),
    };
    store.bindBackend(fake);
    backend = { switchCourse: fake.switchCourse as never, removeCourse: fake.removeCourse as never };
    courseStatuses.mockReset().mockResolvedValue(
      Object.entries(STATUSES).map(([courseId, status]) => ({ courseId, status })),
    );
  });

  it("the courses column lists courses only and marks the active one", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel();
    await flushPromises();
    expect(w.find('[data-role="library-panel"]').attributes("data-focus")).toBe("course");
    expect(w.findAll(".group").map((g) => g.text())).toEqual(["课程"]);
    expect(w.findAll('[data-course-id]').map((b) => b.attributes("data-course-id"))).toEqual(["matrix", "ocw"]);
    expect(w.find('[data-kind="paper"]').exists()).toBe(false);
    // the courses column offers adding a course, never a paper
    expect(w.find('[data-action="library-add-course"]').exists()).toBe(true);
    expect(w.find('[data-action="library-add-paper"]').exists()).toBe(false);
    expect(w.find('[data-role="library-filter"]').attributes("placeholder")).toBe("筛选课程");
    const active = w.find('[data-course-id="matrix"]');
    expect(active.classes()).toContain("active");
    expect(active.attributes("aria-current")).toBe("page");
    expect(active.text()).toContain("当前");
    // the active entry cannot be removed; the others can
    expect(active.find('[data-action="remove-course"]').exists()).toBe(false);
    expect(w.find('[data-course-id="ocw"] [data-action="remove-course"]').exists()).toBe(true);
    // status lines come from the backend probe
    expect(active.text()).toContain("16 集 · 字幕 17 · 教材 ✓");
  });

  it("finds a protocol by its undotted number", async () => {
    await useCoursesStore().load();
    const w = mountPanel({ focus: "spec" });
    await w.get('[data-role="library-filter"]').setValue("38331");
    expect(w.get('[data-course-id="spec-38-331"]').text()).toContain("38.331");
    w.unmount();
  });

  it("the papers column lists papers only, newest import first", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel({ focus: "paper" });
    await flushPromises();
    const panel = w.find('[data-role="library-panel"]');
    expect(panel.attributes("data-focus")).toBe("paper");
    expect(panel.attributes("aria-label")).toBe("我的论文");
    expect(w.findAll(".group").map((g) => g.text())).toEqual(["论文"]);
    expect(w.findAll('[data-course-id]').map((b) => b.attributes("data-course-id"))).toEqual(["paper-attn", "paper-mistral"]);
    expect(w.find('[data-kind="course"]').exists()).toBe(false);
    // the papers column offers adding a paper, never a course
    expect(w.find('[data-action="library-add-paper"]').exists()).toBe(true);
    expect(w.find('[data-action="library-add-course"]').exists()).toBe(false);
    expect(w.find('[data-role="library-filter"]').attributes("placeholder")).toBe("筛选论文");
    expect(w.find('[data-course-id="paper-mistral"]').text()).toContain("9 页 · 论文 ✓");
    expect(w.find('[data-course-id="paper-attn"] [data-action="remove-course"]').exists()).toBe(true);
    // switching from the papers column picks the paper and reports it
    await w.find('[data-course-id="paper-mistral"]').trigger("click");
    await flushPromises();
    expect(backend.switchCourse).toHaveBeenCalledWith("paper-mistral");
    expect(w.emitted("switched")).toHaveLength(1);
  });

  it("switching focus swaps the column in place", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel();
    await flushPromises();
    expect(w.find('[data-action="library-add-paper"]').exists()).toBe(false);
    await w.setProps({ focus: "paper" });
    expect(w.findAll(".group").map((g) => g.text())).toEqual(["论文"]);
    expect(w.find('[data-action="library-add-paper"]').exists()).toBe(true);
    expect(w.find('[data-action="library-add-course"]').exists()).toBe(false);
    await w.setProps({ focus: "course" });
    expect(w.findAll(".group").map((g) => g.text())).toEqual(["课程"]);
  });

  it("switches course on click and emits switched", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel();
    await w.find('[data-course-id="ocw"]').trigger("click");
    await flushPromises();
    expect(backend.switchCourse).toHaveBeenCalledWith("ocw");
    expect(store.activeCourseId).toBe("ocw");
    expect(w.emitted("switched")).toHaveLength(1);
  });

  it("clicking the active course just closes the column", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel();
    await w.find('[data-course-id="matrix"]').trigger("click");
    await flushPromises();
    expect(backend.switchCourse).not.toHaveBeenCalled();
    expect(w.emitted("close")).toHaveLength(1);
  });

  it("removes a non-active paper from the papers column after a confirm", async () => {
    const store = useCoursesStore();
    await store.load();
    const confirm = vi.fn(() => true);
    Object.defineProperty(globalThis, "confirm", { value: confirm, configurable: true });
    const w = mountPanel({ focus: "paper" });
    await w.find('[data-course-id="paper-attn"] [data-action="remove-course"]').trigger("click");
    await flushPromises();
    expect(confirm).toHaveBeenCalledTimes(1);
    expect(backend.removeCourse).toHaveBeenCalledWith("paper-attn");
    delete (globalThis as { confirm?: unknown }).confirm;
  });

  it("filters by title and instructor", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel();
    await w.find('[data-role="library-filter"]').setValue("陳伯寧");
    expect(w.findAll('[data-course-id]').map((b) => b.attributes("data-course-id"))).toEqual(["ocw"]);
    await w.find('[data-role="library-filter"]').setValue("矩阵");
    expect(w.findAll('[data-course-id]').map((b) => b.attributes("data-course-id"))).toEqual(["matrix"]);
    // a paper title is not a course: the courses column filters it out
    await w.find('[data-role="library-filter"]').setValue("attention");
    expect(w.findAll('[data-course-id]')).toHaveLength(0);
    expect(w.find('[data-role="library-empty"]').text()).toContain("没有匹配的课程");
    await w.setProps({ focus: "paper" });
    await w.find('[data-role="library-filter"]').setValue("attention");
    expect(w.findAll('[data-course-id]').map((b) => b.attributes("data-course-id"))).toEqual(["paper-attn"]);
    await w.find('[data-role="library-filter"]').setValue("nothing-here");
    expect(w.find('[data-role="library-empty"]').text()).toContain("没有匹配的论文");
  });

  it("forwards discover and close from either column", async () => {
    const store = useCoursesStore();
    await store.load();
    const courses = mountPanel();
    await courses.find('[data-action="library-discover"]').trigger("click");
    await courses.find('[data-action="collapse-library"]').trigger("click");
    // the course column explores B 站 courses, not arXiv
    expect(courses.emitted("discover-bili")).toHaveLength(1);
    expect(courses.emitted("discover")).toBeUndefined();
    expect(courses.emitted("close")).toHaveLength(1);
    expect(courses.emitted("add-paper")).toBeUndefined();
    const papers = mountPanel({ focus: "paper" });
    await papers.find('[data-action="library-add-paper"]').trigger("click");
    await papers.find('[data-action="library-discover"]').trigger("click");
    expect(papers.emitted("add-paper")).toHaveLength(1);
    expect(papers.emitted("discover")).toHaveLength(1);
    expect(papers.emitted("add")).toBeUndefined();
  });

  it("is hidden when open=false and probes statuses only when shown", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel({ open: false });
    expect(w.find('[data-role="library-panel"]').isVisible()).toBe(false);
    expect(courseStatuses).not.toHaveBeenCalled();
    await w.setProps({ open: true });
    await flushPromises();
    expect(courseStatuses).toHaveBeenCalledTimes(1);
  });

  it("the specs column lists 3GPP specs only, with a section count and its own actions", async () => {
    await useCoursesStore().load();
    const w = mountPanel({ focus: "spec" });
    await flushPromises();
    expect(w.attributes("aria-label")).toBe("我的协议");
    expect(w.find('[data-role="library-filter"]').attributes("placeholder")).toBe("筛选协议");
    expect(w.findAll('[data-kind="course"]')).toHaveLength(0);
    expect(w.findAll('[data-kind="paper"]')).toHaveLength(0);
    const item = w.find('[data-kind="spec"]');
    expect(item.text()).toContain("3GPP TS 38.331");
    expect(item.text()).toContain("676 节 · 协议 ✓");
    expect(w.find('[data-action="library-add-spec"]').text()).toContain("查找并导入协议");
    expect(w.find('[data-action="library-add-course"]').exists()).toBe(false);
    expect(w.find('[data-action="library-add-paper"]').exists()).toBe(false);
    expect(w.find('[data-action="library-discover"]').exists()).toBe(false);
    await w.find('[data-action="library-add-spec"]').trigger("click");
    expect(w.emitted("add-spec")).toHaveLength(1);
    // courses and papers columns must not show the spec
    w.unmount();
    const courses = mountPanel({ focus: "course" });
    await flushPromises();
    expect(courses.findAll('[data-kind="spec"]')).toHaveLength(0);
    courses.unmount();
    const papers = mountPanel({ focus: "paper" });
    await flushPromises();
    expect(papers.findAll('[data-kind="spec"]')).toHaveLength(0);
  });
});
