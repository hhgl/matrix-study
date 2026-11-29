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
const STATUSES: Record<string, CourseStatus> = {
  matrix: { videos: 16, transcripts: 17, episodes: 16, chapters: 7, sections: 31, hasIndex: true, placeholderIndex: false, textbook: "t.pdf", textbookPages: 222 },
  ocw: { videos: 14, transcripts: 14, episodes: 14, chapters: 1, sections: 17, hasIndex: true, placeholderIndex: false, textbook: "textbook.pdf", textbookPages: 603 },
  "paper-mistral": { videos: 0, transcripts: 0, episodes: 0, chapters: 0, sections: 0, hasIndex: true, placeholderIndex: false, textbook: "paper.pdf", textbookPages: 9 },
};

let backend: { switchCourse: ReturnType<typeof vi.fn>; removeCourse: ReturnType<typeof vi.fn> };

function mountPanel(props: Partial<{ open: boolean; focus: "all" | "paper" }> = {}) {
  return mount(LibraryPanel, {
    props: { open: true, focus: "all", ...props },
    attachTo: document.body,
  });
}

describe("LibraryPanel", () => {
  beforeEach(() => {
    localStorage.clear();
    setActivePinia(createPinia());
    const store = useCoursesStore();
    const fake: CoursesBackend = {
      listCourses: vi.fn(async () => ({ activeCourseId: "matrix", courses: [...COURSES, ...PAPERS] })),
      scanCourse: vi.fn(),
      addCourse: vi.fn(),
      switchCourse: vi.fn(async (id: string) => [...COURSES, ...PAPERS].find((c) => c.id === id)!),
      removeCourse: vi.fn(async () => undefined),
    };
    store.bindBackend(fake);
    backend = { switchCourse: fake.switchCourse as never, removeCourse: fake.removeCourse as never };
    courseStatuses.mockReset().mockResolvedValue(
      Object.entries(STATUSES).map(([courseId, status]) => ({ courseId, status })),
    );
  });

  it("groups courses and papers and marks the active one", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel();
    await flushPromises();
    const groups = w.findAll(".group").map((g) => g.text());
    expect(groups).toEqual(["课程", "论文"]);
    const courseIds = w.findAll('[data-kind="course"]').map((b) => b.attributes("data-course-id"));
    expect(courseIds).toEqual(["matrix", "ocw"]);
    const paperIds = w.findAll('[data-kind="paper"]').map((b) => b.attributes("data-course-id"));
    expect(paperIds).toEqual(["paper-mistral", "paper-attn"]);
    const active = w.find('[data-course-id="matrix"]');
    expect(active.classes()).toContain("active");
    expect(active.attributes("aria-current")).toBe("page");
    expect(active.text()).toContain("当前");
    // the active course cannot be removed; the others can
    expect(active.find('[data-action="remove-course"]').exists()).toBe(false);
    expect(w.find('[data-course-id="ocw"] [data-action="remove-course"]').exists()).toBe(true);
    // status lines come from the backend probe
    expect(active.text()).toContain("16 集 · 字幕 17 · 教材 ✓");
    expect(w.find('[data-course-id="paper-mistral"]').text()).toContain("0 集 · 教材 ✓");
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

  it("removes a non-active entry after a confirm", async () => {
    const store = useCoursesStore();
    await store.load();
    const confirm = vi.fn(() => true);
    Object.defineProperty(globalThis, "confirm", { value: confirm, configurable: true });
    const w = mountPanel();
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
    await w.find('[data-role="library-filter"]').setValue("attention");
    expect(w.findAll('[data-course-id]').map((b) => b.attributes("data-course-id"))).toEqual(["paper-attn"]);
    await w.find('[data-role="library-filter"]').setValue("nothing-here");
    expect(w.find('[data-role="library-empty"]').text()).toContain("没有匹配");
  });

  it("focus=paper lists only the papers", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel({ focus: "paper" });
    expect(w.findAll(".group").map((g) => g.text())).toEqual(["论文"]);
    expect(w.findAll('[data-kind="course"]')).toHaveLength(0);
    expect(w.findAll('[data-kind="paper"]')).toHaveLength(2);
  });

  it("forwards the add / add-paper / discover actions", async () => {
    const store = useCoursesStore();
    await store.load();
    const w = mountPanel();
    await w.find('[data-action="library-add-course"]').trigger("click");
    await w.find('[data-action="library-add-paper"]').trigger("click");
    await w.find('[data-action="library-discover"]').trigger("click");
    await w.find('[data-action="collapse-library"]').trigger("click");
    expect(w.emitted("add")).toHaveLength(1);
    expect(w.emitted("add-paper")).toHaveLength(1);
    expect(w.emitted("discover")).toHaveLength(1);
    expect(w.emitted("close")).toHaveLength(1);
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
});
