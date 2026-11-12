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

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    listCourses: (...a: unknown[]) => listCourses(...a),
    switchCourse: (...a: unknown[]) => switchCourse(...a),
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
});
