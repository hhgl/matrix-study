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
    error: "" as string,
  }),
  getters: {
    episodes: (s) => s.index?.episodes ?? [],
    chapters: (s) => s.index?.chapters ?? [],
    sectionsFlat: (s) =>
      (s.index?.chapters ?? []).flatMap((c) => c.sections),
  },
  actions: {
    async load(loader: IndexLoader = defaultLoader): Promise<void> {
      this.error = "";
      try {
        this.index = await loader();
        this.loaded = true;
      } catch (e) {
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
