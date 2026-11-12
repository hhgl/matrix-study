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

const openFolder = vi.fn();

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...a: unknown[]) => openFolder(...a),
}));

const listCourses = vi.fn();
const scanCourse = vi.fn();
const addCourse = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    listCourses: (...a: unknown[]) => listCourses(...a),
    scanCourse: (...a: unknown[]) => scanCourse(...a),
    addCourse: (...a: unknown[]) => addCourse(...a),
  };
});

let pinia: ReturnType<typeof createPinia>;

beforeEach(() => {
  pinia = createPinia();
  setActivePinia(pinia);
  openFolder.mockReset().mockResolvedValue("/media/physics");
  listCourses.mockReset().mockResolvedValue({ activeCourseId: "", courses: [] });
  scanCourse.mockReset().mockResolvedValue(SCAN);
  addCourse.mockReset().mockResolvedValue(COURSE);
});

function mountDialog(visible = true) {
  return mount(AddCourseDialog, {
    props: { visible },
    global: { plugins: [pinia] },
  });
}

describe("AddCourseDialog", () => {
  it("renders nothing when hidden", () => {
    const w = mountDialog(false);
    expect(w.find("[data-add-course-dialog]").exists()).toBe(false);
  });

  it("scans a directory and shows what it found", async () => {
    const w = mountDialog();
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
    openFolder.mockResolvedValue(null);
    await w.find("[data-action='pick-course-dir']").trigger("click");
    await flushPromises();

    const input = w.find("[data-role='course-path']").element as HTMLInputElement;
    expect(input.value).toBe("");
    expect(scanCourse).not.toHaveBeenCalled();
  });

  it("emits close from the cancel button", async () => {
    const w = mountDialog();
    await w.find('[data-action="cancel-add-course"]').trigger("click");
    expect(w.emitted("close")).toHaveLength(1);
  });
});
