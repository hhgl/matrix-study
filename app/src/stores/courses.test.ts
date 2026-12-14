import { describe, it, expect, beforeEach, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { useCoursesStore, type CoursesBackend } from "./courses";
import type { Course, CourseScan } from "../api";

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

function fakeBackend(overrides: Partial<CoursesBackend> = {}): CoursesBackend {
  return {
    listCourses: vi.fn().mockResolvedValue({
      activeCourseId: MATRIX.id,
      courses: [MATRIX, PHYSICS],
    }),
    scanCourse: vi.fn().mockResolvedValue({
      path: "/media/new",
      title: "新课程",
      videos: ["p01.mp4"],
      pdf: "book.pdf",
      transcriptFiles: 0,
      hasIndex: false,
      hasCourseware: false,
    } satisfies CourseScan),
    addCourse: vi.fn().mockResolvedValue({ ...PHYSICS, id: "new", title: "新课程" }),
    switchCourse: vi.fn().mockResolvedValue(PHYSICS),
    removeCourse: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

beforeEach(() => {
  setActivePinia(createPinia());
});

describe("courses store", () => {
  it("loads the library and exposes the active course", async () => {
    const store = useCoursesStore();
    store.bindBackend(fakeBackend());
    await store.load();
    expect(store.courses.map((c) => c.id)).toEqual(["matrix-theory", "physics"]);
    expect(store.active?.title).toBe("工程矩阵理论");
    expect(store.loading).toBe(false);
  });

  it("switches the active course and returns it", async () => {
    const backend = fakeBackend();
    const store = useCoursesStore();
    store.bindBackend(backend);
    await store.load();
    const course = await store.switchTo("physics");
    expect(backend.switchCourse).toHaveBeenCalledWith("physics");
    expect(course.id).toBe("physics");
    expect(store.activeCourseId).toBe("physics");
    expect(store.active?.title).toBe("大学物理");
  });

  it("adds a newly imported spec to the cached library when opening it", async () => {
    const imported: Course = { ...PHYSICS, id: "spec-38300", kind: "spec", title: "3GPP TS 38.300" };
    const store = useCoursesStore();
    store.bindBackend(fakeBackend({ switchCourse: vi.fn().mockResolvedValue(imported) }));
    await store.load();
    await store.switchTo(imported.id);
    expect(store.courses.filter(course => course.kind === "spec")).toEqual([imported]);
    expect(store.active?.id).toBe(imported.id);
  });

  it("switching to the active course is a no-op", async () => {
    const backend = fakeBackend();
    const store = useCoursesStore();
    store.bindBackend(backend);
    await store.load();
    await store.switchTo("matrix-theory");
    expect(backend.switchCourse).not.toHaveBeenCalled();
  });

  it("records backend errors and rethrows on switch", async () => {
    const backend = fakeBackend({
      switchCourse: vi.fn().mockRejectedValue(new Error("课程目录不存在")),
    });
    const store = useCoursesStore();
    store.bindBackend(backend);
    await store.load();
    await expect(store.switchTo("physics")).rejects.toThrow("课程目录不存在");
    expect(store.error).toBe("课程目录不存在");
    expect(store.activeCourseId).toBe("matrix-theory");
    expect(store.loading).toBe(false);
  });

  it("adds a course then reloads the library", async () => {
    const backend = fakeBackend();
    (backend.listCourses as ReturnType<typeof vi.fn>)
      .mockResolvedValueOnce({ activeCourseId: MATRIX.id, courses: [MATRIX] })
      .mockResolvedValueOnce({ activeCourseId: MATRIX.id, courses: [MATRIX, PHYSICS] });
    const store = useCoursesStore();
    store.bindBackend(backend);
    await store.load();
    const course = await store.add("/media/physics", "大学物理", "张三");
    expect(backend.addCourse).toHaveBeenCalledWith("/media/physics", "大学物理", "张三");
    expect(course.id).toBe("new");
    expect(store.courses).toHaveLength(2);
  });

  it("removes a course then reloads the library", async () => {
    const backend = fakeBackend();
    (backend.listCourses as ReturnType<typeof vi.fn>)
      .mockResolvedValueOnce({ activeCourseId: MATRIX.id, courses: [MATRIX, PHYSICS] })
      .mockResolvedValueOnce({ activeCourseId: MATRIX.id, courses: [MATRIX] });
    const store = useCoursesStore();
    store.bindBackend(backend);
    await store.load();
    await store.remove(PHYSICS.id);
    expect(backend.removeCourse).toHaveBeenCalledWith("physics");
    expect(store.courses.map((c) => c.id)).toEqual(["matrix-theory"]);
  });
});
