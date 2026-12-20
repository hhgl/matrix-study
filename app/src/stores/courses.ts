// Course packages store. The backend library is the source of truth; this
// store keeps the list/active course for the UI and performs the switch. The
// backend adapter is injected so the store is unit-testable without Tauri.

import { defineStore } from "pinia";
import {
  listCourses as apiListCourses,
  scanCourse as apiScanCourse,
  addCourse as apiAddCourse,
  switchCourse as apiSwitchCourse,
  removeCourse as apiRemoveCourse,
  setCourseGroup as apiSetCourseGroup,
  createPaperGroup as apiCreatePaperGroup,
  renamePaperGroup as apiRenamePaperGroup,
  deletePaperGroup as apiDeletePaperGroup,
  setPaperGroup as apiSetPaperGroup,
  type Course,
  type CourseLibrary,
  type CourseScan,
  type PaperGroup,
} from "../api";

export interface CoursesBackend {
  listCourses: () => Promise<CourseLibrary>;
  scanCourse: (path: string) => Promise<CourseScan>;
  addCourse: (
    path: string,
    title?: string | null,
    instructor?: string | null,
  ) => Promise<Course>;
  switchCourse: (id: string) => Promise<Course>;
  removeCourse: (id: string) => Promise<void>;
  setCourseGroup: (courseId: string, group: string | null) => Promise<Course>;
  createPaperGroup: (name: string) => Promise<PaperGroup>;
  renamePaperGroup: (id: string, name: string) => Promise<void>;
  deletePaperGroup: (id: string) => Promise<void>;
  setPaperGroup: (paperId: string, groupId: string | null) => Promise<void>;
}

function defaultBackend(): CoursesBackend {
  return {
    listCourses: apiListCourses,
    scanCourse: apiScanCourse,
    addCourse: apiAddCourse,
    switchCourse: apiSwitchCourse,
    removeCourse: apiRemoveCourse,
    setCourseGroup: apiSetCourseGroup,
    createPaperGroup: apiCreatePaperGroup,
    renamePaperGroup: apiRenamePaperGroup,
    deletePaperGroup: apiDeletePaperGroup,
    setPaperGroup: apiSetPaperGroup,
  };
}

interface CoursesState {
  backend: CoursesBackend;
  activeCourseId: string;
  courses: Course[];
  paperGroups: PaperGroup[];
  loading: boolean;
  error: string;
}

export const useCoursesStore = defineStore("courses", {
  state: (): CoursesState => ({
    backend: defaultBackend(),
    activeCourseId: "",
    courses: [],
    paperGroups: [],
    loading: false,
    error: "",
  }),

  getters: {
    active(state): Course | undefined {
      return (
        state.courses.find((c) => c.id === state.activeCourseId) ??
        state.courses[0]
      );
    },
  },

  actions: {
    /** Replaces the backend adapter (tests call this; production leaves it). */
    bindBackend(backend: CoursesBackend) {
      this.backend = backend;
    },

    async load() {
      this.loading = true;
      try {
        const lib = await this.backend.listCourses();
        this.courses = lib.courses;
        this.paperGroups = lib.paperGroups ?? [];
        this.activeCourseId = lib.activeCourseId;
        this.error = "";
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        throw e;
      } finally {
        this.loading = false;
      }
    },

    /** Moves a course into a sidebar group (null = 未分组). */
    async setGroup(courseId: string, group: string | null): Promise<Course> {
      const course = await this.backend.setCourseGroup(courseId, group);
      const index = this.courses.findIndex((entry) => entry.id === course.id);
      if (index !== -1) this.courses[index] = course;
      return course;
    },

    /** Switches the active course; the caller reloads course content. */
    async switchTo(id: string): Promise<Course> {
      if (id === this.activeCourseId) {
        const current = this.courses.find((course) => course.id === id);
        if (current) return current;
      }
      this.loading = true;
      try {
        const course = await this.backend.switchCourse(id);
        const index = this.courses.findIndex((entry) => entry.id === course.id);
        if (index === -1) this.courses.push(course);
        else this.courses[index] = course;
        this.activeCourseId = course.id;
        this.error = "";
        return course;
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        throw e;
      } finally {
        this.loading = false;
      }
    },

    async add(
      path: string,
      title?: string | null,
      instructor?: string | null,
    ): Promise<Course> {
      const course = await this.backend.addCourse(path, title, instructor);
      await this.load();
      return course;
    },

    async remove(id: string) {
      await this.backend.removeCourse(id);
      await this.load();
    },

    async scan(path: string): Promise<CourseScan> {
      return this.backend.scanCourse(path);
    },

    async createGroup(name: string): Promise<PaperGroup> {
      const group = await this.backend.createPaperGroup(name);
      await this.load();
      return group;
    },

    async renameGroup(id: string, name: string) {
      await this.backend.renamePaperGroup(id, name);
      await this.load();
    },

    async deleteGroup(id: string) {
      await this.backend.deletePaperGroup(id);
      await this.load();
    },

    async setPaperGroup(paperId: string, groupId: string | null) {
      await this.backend.setPaperGroup(paperId, groupId);
      await this.load();
    },
  },
});
