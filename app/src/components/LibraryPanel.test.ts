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

let backend: {
  listCourses: ReturnType<typeof vi.fn>;
  switchCourse: ReturnType<typeof vi.fn>;
  removeCourse: ReturnType<typeof vi.fn>;
  createPaperGroup: ReturnType<typeof vi.fn>;
  renamePaperGroup: ReturnType<typeof vi.fn>;
  deletePaperGroup: ReturnType<typeof vi.fn>;
  setPaperGroup: ReturnType<typeof vi.fn>;
  setCourseGroup: ReturnType<typeof vi.fn>;
};

const ALL_COURSES = [...COURSES, ...PAPERS, ...SPECS];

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
      listCourses: vi.fn(async () => ({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [] })),
      scanCourse: vi.fn(),
      addCourse: vi.fn(),
      switchCourse: vi.fn(async (id: string) => ALL_COURSES.find((c) => c.id === id)!),
      removeCourse: vi.fn(async () => undefined),
      createPaperGroup: vi.fn(async (name: string) => ({ id: "g-1", name, paperIds: [] })),
      renamePaperGroup: vi.fn(async () => undefined),
      deletePaperGroup: vi.fn(async () => undefined),
      setPaperGroup: vi.fn(async () => undefined),
      setCourseGroup: vi.fn(async (courseId: string, group: string | null) => ({
        ...ALL_COURSES.find((c) => c.id === courseId)!,
        group,
      })),
    };
    store.bindBackend(fake);
    backend = {
      listCourses: fake.listCourses as never,
      switchCourse: fake.switchCourse as never,
      removeCourse: fake.removeCourse as never,
      createPaperGroup: fake.createPaperGroup as never,
      renamePaperGroup: fake.renamePaperGroup as never,
      deletePaperGroup: fake.deletePaperGroup as never,
      setPaperGroup: fake.setPaperGroup as never,
      setCourseGroup: fake.setCourseGroup as never,
    };
    courseStatuses.mockReset().mockResolvedValue(
      Object.entries(STATUSES).map(([courseId, status]) => ({ courseId, status })),
    );
  });

  it("groups the course list and can collapse a group", async () => {
    const store = useCoursesStore();
    await store.load();
    store.courses = store.courses.map((c) => ({ ...c }));
    store.courses[0].group = "数学";
    store.courses[1].group = "通信";
    store.courses.push({
      id: "ee261", title: "斯坦福 EE261 · 傅里叶方法", instructor: "", path: "/x",
      dataDir: null, transcriptDir: null, pageOffset: 0,
    });
    const w = mountPanel();
    await flushPromises();
    // named groups keep first-seen order; ungrouped courses fall into 未分组
    const heads = w.findAll("[data-course-group-head]");
    expect(heads.map((h) => h.attributes("data-course-group-head"))).toEqual(["数学", "通信", "未分组"]);
    expect(w.find('[data-course-id="matrix"]').exists()).toBe(true);
    expect(w.find('[data-course-id="ee261"]').exists()).toBe(true);

    // collapsing 数学 hides only that group's rows
    await heads[0].trigger("click");
    expect(w.find('[data-course-id="matrix"]').exists()).toBe(false);
    expect(w.find('[data-course-id="ocw"]').exists()).toBe(true);
    // the collapse survives a remount (localStorage)
    expect(JSON.parse(localStorage.getItem("matrixstudy-course-groups-collapsed") ?? "[]")).toContain("数学");
    w.unmount();
    const w2 = mountPanel();
    await flushPromises();
    expect(w2.find('[data-course-id="matrix"]').exists()).toBe(false);
    w2.unmount();
  });

  it("moves a course into a group via the group select", async () => {
    const store = useCoursesStore();
    await store.load();
    store.courses = store.courses.map((c) => ({ ...c }));
    const w = mountPanel();
    await flushPromises();
    // no groups yet → flat list, no headers
    expect(w.find("[data-course-group-head]").exists()).toBe(false);
    // ＋ 新建分组… swaps the select for an inline input
    await w.find('[data-course-group-select="ocw"]').setValue("__new__");
    const input = w.find('[data-course-group-new-input="ocw"]');
    expect(input.exists()).toBe(true);
    await input.setValue("数学");
    await w.find('[data-action="course-group-confirm"]').trigger("click");
    await flushPromises();
    expect(backend.setCourseGroup).toHaveBeenCalledWith("ocw", "数学");
    expect(store.courses.find((c) => c.id === "ocw")?.group).toBe("数学");
    const head = w.find('[data-course-group-head="数学"]');
    expect(head.exists()).toBe(true);
    expect(head.text()).toContain("1");

    // once the group exists, another course can select it directly
    await w.find('[data-course-group-select="matrix"]').setValue("数学");
    await flushPromises();
    expect(backend.setCourseGroup).toHaveBeenCalledWith("matrix", "数学");
    expect(store.courses.find((c) => c.id === "matrix")?.group).toBe("数学");
    expect(w.find('[data-course-group-head="数学"]').text()).toContain("2");

    // moving back to 未分组 clears the group
    await w.find('[data-course-group-select="matrix"]').setValue("");
    await flushPromises();
    expect(backend.setCourseGroup).toHaveBeenCalledWith("matrix", null);
    expect(store.courses.find((c) => c.id === "matrix")?.group ?? null).toBeNull();
    w.unmount();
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
    expect(w.find('[data-action="library-add-spec"]').text()).toContain("添加协议");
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

  it("creates a paper group from the papers column", async () => {
    const store = useCoursesStore();
    backend.listCourses
      .mockResolvedValueOnce({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [] })
      .mockResolvedValueOnce({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [{ id: "g-1", name: "必读", paperIds: [] }] });
    await store.load();
    const w = mountPanel({ focus: "paper" });
    await flushPromises();
    await w.find('[data-action="library-new-group"]').trigger("click");
    await w.find('[data-role="new-group-name"]').setValue(" 必读 ");
    await w.find('[data-role="new-group-form"]').trigger("submit");
    await flushPromises();
    expect(backend.createPaperGroup).toHaveBeenCalledWith("必读");
    expect(w.find('[data-group-id="g-1"]').text()).toContain("必读");
    expect(w.find('[data-group-analyze="g-1"]').attributes("disabled")).toBeDefined();
  });

  it("assigns papers to a group and starts a group analysis with at least two papers", async () => {
    const store = useCoursesStore();
    const ONE = { id: "g-1", name: "必读", paperIds: ["paper-attn"] };
    const BOTH = { ...ONE, paperIds: ["paper-attn", "paper-mistral"] };
    backend.listCourses
      .mockResolvedValueOnce({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [ONE] })
      .mockResolvedValueOnce({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [BOTH] });
    await store.load();
    const w = mountPanel({ focus: "paper" });
    await flushPromises();
    expect(w.find('[data-group-analyze="g-1"]').attributes("disabled")).toBeDefined();
    expect(w.find('[data-group-id="g-1"] [data-course-id="paper-attn"]').exists()).toBe(true);
    await w.find('[data-paper-group="paper-mistral"]').setValue("g-1");
    await flushPromises();
    expect(backend.setPaperGroup).toHaveBeenCalledWith("paper-mistral", "g-1");
    expect(w.find('[data-group-analyze="g-1"]').attributes("disabled")).toBeUndefined();
    expect(w.find('[data-group-id="g-1"] [data-course-id="paper-mistral"]').exists()).toBe(true);
    await w.find('[data-group-analyze="g-1"]').trigger("click");
    expect(w.emitted("analyze-group")).toEqual([[["paper-attn", "paper-mistral"], "必读", "g-1"]]);
  });

  it("renames and deletes a paper group", async () => {
    const store = useCoursesStore();
    const group = { id: "g-1", name: "旧名", paperIds: [] as string[] };
    backend.listCourses
      .mockResolvedValueOnce({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [group] })
      .mockResolvedValueOnce({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [{ ...group, name: "新名" }] })
      .mockResolvedValueOnce({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [] });
    await store.load();
    const confirm = vi.fn(() => true);
    Object.defineProperty(globalThis, "confirm", { value: confirm, configurable: true });
    const w = mountPanel({ focus: "paper" });
    await flushPromises();
    await w.find('[data-group-rename="g-1"]').trigger("click");
    await w.find('[data-role="rename-group-input"]').setValue("新名");
    await w.find('[data-role="rename-group-input"]').trigger("keydown", { key: "Enter" });
    await flushPromises();
    expect(backend.renamePaperGroup).toHaveBeenCalledWith("g-1", "新名");
    expect(w.find('[data-group-id="g-1"]').text()).toContain("新名");
    await w.find('[data-group-delete="g-1"]').trigger("click");
    await flushPromises();
    expect(confirm).toHaveBeenCalledTimes(1);
    expect(backend.deletePaperGroup).toHaveBeenCalledWith("g-1");
    expect(w.find('[data-group-id="g-1"]').exists()).toBe(false);
    delete (globalThis as { confirm?: unknown }).confirm;
  });

  it("collapses and expands paper groups like a tree", async () => {
    const store = useCoursesStore();
    const group = { id: "g-1", name: "必读", paperIds: ["paper-attn"] };
    backend.listCourses.mockResolvedValueOnce({ activeCourseId: "matrix", courses: ALL_COURSES, paperGroups: [group] });
    await store.load();
    const w = mountPanel({ focus: "paper" });
    await flushPromises();
    expect(w.find('[data-course-id="paper-attn"]').exists()).toBe(true);
    expect(w.find('[data-course-id="paper-mistral"]').exists()).toBe(true);
    await w.find('[data-group-toggle="g-1"]').trigger("click");
    expect(w.find('[data-group-toggle="g-1"]').attributes("aria-expanded")).toBe("false");
    expect(w.find('[data-course-id="paper-attn"]').exists()).toBe(false);
    expect(w.find('[data-course-id="paper-mistral"]').exists()).toBe(true);
    await w.find('[data-group-toggle="__ungrouped__"]').trigger("click");
    expect(w.find('[data-course-id="paper-mistral"]').exists()).toBe(false);
    await w.find('[data-group-toggle="g-1"]').trigger("click");
    expect(w.find('[data-course-id="paper-attn"]').exists()).toBe(true);
    await w.find('[data-role="library-filter"]').setValue("attention");
    await flushPromises();
    expect(w.find('[data-course-id="paper-attn"]').exists()).toBe(true);
    await w.find('[data-role="library-filter"]').setValue("");
    await flushPromises();
    expect(w.find('[data-course-id="paper-attn"]').exists()).toBe(true);
    expect(w.find('[data-course-id="paper-mistral"]').exists()).toBe(false);
  });

  it("collapses the whole papers tree from its root", async () => {
    const store = useCoursesStore();
    backend.listCourses.mockResolvedValueOnce({
      activeCourseId: "matrix",
      courses: ALL_COURSES,
      paperGroups: [{ id: "g-1", name: "必读", paperIds: ["paper-attn"] }],
    });
    await store.load();
    const w = mountPanel({ focus: "paper" });
    await flushPromises();
    await w.find('[data-role="papers-root-toggle"]').trigger("click");
    expect(w.find('[data-role="papers-root-toggle"]').attributes("aria-expanded")).toBe("false");
    expect(w.find('[data-course-id]').exists()).toBe(false);
    expect(w.find('[data-group-id="g-1"]').exists()).toBe(false);
    await w.find('[data-role="papers-root-toggle"]').trigger("click");
    expect(w.find('[data-course-id="paper-attn"]').exists()).toBe(true);
  });
});
