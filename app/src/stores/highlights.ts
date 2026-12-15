// Highlights and notes for the current course. One flat list, filtered by page
// for drawing on the PDF and grouped by page for the notes tab.

import { defineStore } from "pinia";
import {
  attachAnnotation,
  attachCloseReading,
  deleteHighlight,
  listHighlights,
  saveHighlight,
  updateHighlightNote,
  type CloseReading,
  type Highlight,
  type SaveHighlightInput,
} from "../api";

export interface HighlightsBackend {
  list(courseId: string): Promise<Highlight[]>;
  save(input: SaveHighlightInput): Promise<Highlight>;
  updateNote(id: string, note: string): Promise<boolean>;
  attachAnnotation?(
    id: string,
    translation: string,
    explanation: string,
    question: string,
  ): Promise<boolean>;
  attachCloseReading?(id: string, reading: CloseReading): Promise<boolean>;
  remove(id: string): Promise<boolean>;
}

function defaultBackend(): HighlightsBackend {
  return {
    list: (courseId) => listHighlights(courseId),
    save: (input) => saveHighlight(input),
    updateNote: (id, note) => updateHighlightNote(id, note),
    attachAnnotation: (id, translation, explanation, question) =>
      attachAnnotation(id, translation, explanation, question),
    attachCloseReading: (id, reading) => attachCloseReading(id, reading),
    remove: (id) => deleteHighlight(id),
  };
}

export const useHighlightsStore = defineStore("highlights", {
  state: () => ({
    backend: defaultBackend(),
    courseId: "",
    items: [] as Highlight[],
    loading: false,
    error: "",
  }),
  getters: {
    /** Highlights of the page currently on screen. */
    forPage(state) {
      return (page: number) => state.items.filter((h) => h.pdfPage === page);
    },
    /** Grouped by page, ascending — what the notes tab renders. */
    byPage(state) {
      const groups = new Map<number, Highlight[]>();
      for (const h of [...state.items].sort((a, b) => a.pdfPage - b.pdfPage || a.createdAt - b.createdAt)) {
        const list = groups.get(h.pdfPage) ?? [];
        list.push(h);
        groups.set(h.pdfPage, list);
      }
      return groups;
    },
  },
  actions: {
    bindBackend(backend: HighlightsBackend) {
      this.backend = backend;
    },
    async load(courseId: string) {
      this.courseId = courseId;
      this.loading = true;
      this.error = "";
      try {
        this.items = await this.backend.list(courseId);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        this.items = [];
      } finally {
        this.loading = false;
      }
    },
    async add(input: SaveHighlightInput): Promise<Highlight | null> {
      this.error = "";
      try {
        const record = await this.backend.save(input);
        this.items = [...this.items, record];
        return record;
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        return null;
      }
    },
    async setNote(id: string, note: string) {
      const previous = this.items.find((h) => h.id === id)?.note ?? "";
      this.items = this.items.map((h) => (h.id === id ? { ...h, note } : h));
      try {
        await this.backend.updateNote(id, note);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        this.items = this.items.map((h) => (h.id === id ? { ...h, note: previous } : h));
      }
    },
    /** Persist the generated annotation on the highlight so it is submitted together. */
    async attachAnnotation(
      id: string,
      translation: string,
      explanation: string,
      question = "",
    ) {
      if (!translation && !explanation && !question) return;
      this.items = this.items.map((h) =>
        h.id === id ? { ...h, translation, explanation, question } : h,
      );
      try {
        await this.backend.attachAnnotation?.(id, translation, explanation, question);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      }
    },
    /** Persist a close reading on an existing highlight (高亮在前、精读在后). */
    async attachReading(id: string, reading: CloseReading) {
      this.items = this.items.map((h) => (h.id === id ? { ...h, closeReading: reading } : h));
      try {
        await this.backend.attachCloseReading?.(id, reading);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      }
    },
    async remove(id: string) {
      const before = this.items;
      this.items = this.items.filter((h) => h.id !== id);
      try {
        await this.backend.remove(id);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        this.items = before;
      }
    },
    clear() {
      this.courseId = "";
      this.items = [];
      this.error = "";
    },
  },
});
