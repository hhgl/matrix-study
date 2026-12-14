// Pinia store holding the loaded index and derived queries. The loader is
// injected on `load()` so tests can pass an in-memory index without touching
// the Tauri backend.

import { defineStore } from "pinia";
import { loadIndex as defaultLoader, type Index } from "../api";
import {
  sectionLocations as computeSectionLocations,
  type SectionLocation,
} from "../lib/segmentQuery";

type IndexLoader = () => Promise<Index>;

export const useIndexStore = defineStore("index", {
  state: () => ({
    index: null as Index | null,
    loaded: false,
    courseId: undefined as string | undefined,
    loadRequest: 0,
    error: "" as string,
  }),
  getters: {
    episodes: (s) => s.index?.episodes ?? [],
    chapters: (s) => s.index?.chapters ?? [],
    sectionsFlat: (s) =>
      (s.index?.chapters ?? []).flatMap((c) => c.sections),
  },
  actions: {
    async load(loader: IndexLoader = defaultLoader, courseId?: string): Promise<boolean> {
      const request = ++this.loadRequest;
      this.error = "";
      try {
        const index = await loader();
        if (request !== this.loadRequest) return false;
        this.index = index;
        this.courseId = courseId;
        this.loaded = true;
        return true;
      } catch (e) {
        if (request !== this.loadRequest) return false;
        this.error = e instanceof Error ? e.message : String(e);
        throw e;
      }
    },
    episode(id: string) {
      return this.index?.episodes.find((e) => e.id === id);
    },
    sectionLocations(sectionNumber: string): SectionLocation[] {
      if (!this.index) return [];
      return computeSectionLocations(this.index.episodes, sectionNumber);
    },
    sectionByNumber(sectionNumber: string) {
      return this.sectionsFlat.find((s) => s.number === sectionNumber);
    },
  },
});
