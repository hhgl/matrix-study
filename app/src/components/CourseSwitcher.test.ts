import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import CourseSwitcher from "./CourseSwitcher.vue";
import { useCoursesStore } from "../stores/courses";
import type { Course } from "../api";

const MATRIX: Course = {
  id: "matrix-theory",
  title: "工程矩阵理论",
  instructor: "周建华",
  path: "/media/matrix",
  dataDir: null,
  transcriptDir: null,
  pageOffset: 0,
};
const PHYSICS: Course = {
  id: "physics",
  title: "大学物理",
  instructor: "",
  path: "/media/physics",
  dataDir: null,
  transcriptDir: null,
  pageOffset: 0,
};

const listCourses = vi.fn();
const switchCourse = vi.fn();
const removeCourse = vi.fn();
const courseStatuses = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    listCourses: (...a: unknown[]) => listCourses(...a),
    switchCourse: (...a: unknown[]) => switchCourse(...a),
    removeCourse: (...a: unknown[]) => removeCourse(...a),
    courseStatuses: (...a: unknown[]) => courseStatuses(...a),
  };
});

let pinia: ReturnType<typeof createPinia>;

beforeEach(async () => {
  pinia = createPinia();
  setActivePinia(pinia);
  listCourses.mockReset().mockResolvedValue({
    activeCourseId: "matrix-theory",
    courses: [MATRIX, PHYSICS],
  });
  switchCourse.mockReset().mockResolvedValue(PHYSICS);
  removeCourse.mockReset().mockResolvedValue(undefined);
  courseStatuses.mockReset().mockResolvedValue([
    {
      courseId: "matrix-theory",
      status: {
        videos: 16,
        transcripts: 17,
        episodes: 16,
        chapters: 2,
        sections: 31,
        hasIndex: true,
        placeholderIndex: false,
        textbook: "工程矩阵理论第二版.pdf",
        textbookPages: 222,
      },
    },
    {
      courseId: "physics",
      status: {
        videos: 0,
        transcripts: 0,
        episodes: 0,
        chapters: 0,
        sections: 0,
        hasIndex: false,
        placeholderIndex: false,
        textbook: null,
        textbookPages: null,
      },
    },
  ]);
  delete (globalThis as { confirm?: unknown }).confirm;
  await useCoursesStore().load();
});

function mountSwitcher() {
  return mount(CourseSwitcher, { global: { plugins: [pinia] } });
}

describe("CourseSwitcher", () => {
  it("shows the active course title", () => {
    const w = mountSwitcher();
    expect(w.find('[data-action="open-course-picker"]').text()).toContain("工程矩阵理论");
  });

  it("lists every course and marks the active one", async () => {
    const w = mountSwitcher();
    await w.find('[data-action="open-course-picker"]').trigger("click");
    const items = w.findAll("[data-course-id]");
    expect(items.map((i) => i.attributes("data-course-id"))).toEqual([
      "matrix-theory",
      "physics",
    ]);
    expect(items[0].text()).toContain("✓");
    expect(items[1].text()).not.toContain("✓");
  });

  it("switches course and emits switched", async () => {
    const w = mountSwitcher();
    await w.find('[data-action="open-course-picker"]').trigger("click");
    await w.find('[data-course-id="physics"]').trigger("click");
    await flushPromises();
    expect(switchCourse).toHaveBeenCalledWith("physics");
    expect(w.emitted("switched")).toHaveLength(1);
    expect(w.find("[data-course-menu]").exists()).toBe(false);
  });

  it("removes a non-active course from the list", async () => {
    const confirm = vi.fn().mockReturnValue(true);
    (globalThis as { confirm?: unknown }).confirm = confirm;
    const w = mountSwitcher();
    await w.find('[data-action="open-course-picker"]').trigger("click");
    await w.find('[data-course-remove="physics"]').trigger("click");
    await flushPromises();
    expect(removeCourse).toHaveBeenCalledWith("physics");
  });

  it("hides the remove button for the active course", async () => {
    const w = mountSwitcher();
    await w.find('[data-action="open-course-picker"]').trigger("click");
    expect(w.find('[data-course-remove="matrix-theory"]').exists()).toBe(false);
    expect(w.find('[data-course-remove="physics"]').exists()).toBe(true);
  });

  it("does nothing when removal is cancelled", async () => {
    const confirm = vi.fn().mockReturnValue(false);
    (globalThis as { confirm?: unknown }).confirm = confirm;
    const w = mountSwitcher();
    await w.find('[data-action="open-course-picker"]').trigger("click");
    await w.find('[data-course-remove="physics"]').trigger("click");
    await flushPromises();
    expect(removeCourse).not.toHaveBeenCalled();
  });

  it("asks the parent to open the add dialog", async () => {
    const w = mountSwitcher();
    await w.find('[data-action="open-course-picker"]').trigger("click");
    await w.find('[data-action="add-course"]').trigger("click");
    expect(w.emitted("add")).toHaveLength(1);
    expect(w.find("[data-course-menu]").exists()).toBe(false);
  });

  it("closes the menu on Escape", async () => {
    const w = mountSwitcher();
    await w.find('[data-action="open-course-picker"]').trigger("click");
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await flushPromises();
    expect(w.find("[data-course-menu]").exists()).toBe(false);
  });

  it("shows what each course contains next to its name", async () => {
    const w = mountSwitcher();
    await w.find('[data-action="open-course-picker"]').trigger("click");
    await flushPromises();
    const matrix = w.find('[data-course-status="matrix-theory"]');
    expect(matrix.text()).toContain("16 集");
    expect(matrix.text()).toContain("字幕 17");
    expect(matrix.text()).toContain("教材 ✓");
    expect(w.find('[data-course-status="physics"]').text()).toContain("空目录");
  });

  it("hands off to the discover page from the menu", async () => {
    const w = mount(CourseSwitcher, { props: {}, attachTo: document.body });
    await w.find('[data-action="open-course-picker"]').trigger("click");
    await w.find('[data-action="open-discover"]').trigger("click");
    expect(w.emitted("discover")).toHaveLength(1);
    // the menu closes behind the page
    expect(w.find('[data-course-menu]').exists()).toBe(false);
  });
});
