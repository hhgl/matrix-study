// Captured frames and their analysed derivations.
//
// The backend owns persistence; this store keeps the list for the active
// course plus the "recognising…" placeholder so the panel can show progress
// immediately. The adapter is injected so tests run without Tauri.

import { defineStore } from "pinia";
import {
  cancelAnalysis,
  analyzeFrame as apiAnalyzeFrame,
  analyzeFigure as apiAnalyzeFigure,
  listDerivations as apiListDerivations,
  deleteDerivation as apiDeleteDerivation,
  type AnalyzeFrameInput,
  type Derivation,
} from "../api";

export interface DerivationsBackend {
  analyzeFrame: (input: AnalyzeFrameInput) => Promise<Derivation>;
  analyzeFigure?: (courseId: string, pdfPage: number, imageBase64: string) => Promise<Derivation>;
  listDerivations: (courseId?: string, limit?: number) => Promise<Derivation[]>;
  deleteDerivation: (id: string) => Promise<void>;
}

function defaultBackend(): DerivationsBackend {
  return {
    analyzeFrame: apiAnalyzeFrame,
    analyzeFigure: apiAnalyzeFigure,
    listDerivations: apiListDerivations,
    deleteDerivation: apiDeleteDerivation,
  };
}

export interface PendingFrame {
  episodeId: string;
  videoTime: number;
  /** Object URL of the captured PNG, for the placeholder thumbnail. */
  previewUrl: string;
  startedAt: number;
}

interface DerivationsState {
  backend: DerivationsBackend;
  courseId: string;
  items: Derivation[];
  pending: PendingFrame | null;
  error: string;
  loading: boolean;
}

export const useDerivationsStore = defineStore("derivations", {
  state: (): DerivationsState => ({
    backend: defaultBackend(),
    courseId: "",
    items: [],
    pending: null,
    error: "",
    loading: false,
  }),

  actions: {
    bindBackend(backend: DerivationsBackend) {
      this.backend = backend;
    },

    async load(courseId: string) {
      this.courseId = courseId;
      this.loading = true;
      try {
        this.items = await this.backend.listDerivations(courseId, 200);
        this.error = "";
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      } finally {
        this.loading = false;
      }
    },

    /** Analyses one frame; inserts the result at the top of the list. */
    async analyze(input: AnalyzeFrameInput): Promise<Derivation | null> {
      this.error = "";
      this.pending = {
        episodeId: input.episodeId,
        videoTime: input.videoTime,
        previewUrl: "",
        startedAt: Date.now(),
      };
      try {
        const record = await this.backend.analyzeFrame(input);
        this.items = [record, ...this.items.filter((d) => d.id !== record.id)];
        this.courseId = record.courseId;
        return record;
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        return null;
      } finally {
        this.pending = null;
      }
    },

    /** Analyses a figure cropped out of a PDF page. */
    /** Aborts the in-flight frame/figure analysis (the backend drops the request). */
    async cancel() {
      this.pending = null;
      this.error = "";
      try {
        await cancelAnalysis();
      } catch {
        /* backend already idle */
      }
    },
    async analyzeFigure(courseId: string, pdfPage: number, imageBase64: string): Promise<Derivation | null> {
      this.error = "";
      this.pending = {
        episodeId: "",
        videoTime: 0,
        previewUrl: "",
        startedAt: Date.now(),
      };
      try {
        const analyze = this.backend.analyzeFigure ?? apiAnalyzeFigure;
        const record = await analyze(courseId, pdfPage, imageBase64);
        this.items = [record, ...this.items.filter((d) => d.id !== record.id)];
        return record;
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        return null;
      } finally {
        this.pending = null;
      }
    },

    async remove(id: string) {
      try {
        await this.backend.deleteDerivation(id);
        this.items = this.items.filter((d) => d.id !== id);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      }
    },

    /** Shows a local error (e.g. a capture with no episode loaded). */
    setError(message: string) {
      this.error = message;
    },
    clear() {
      this.items = [];
      this.pending = null;
      this.error = "";
      this.courseId = "";
    },
  },
});
