import { defineStore } from "pinia";
import {
  cancelAnalysis,
  explainFormula as apiExplainFormula,
  listFormulas as apiListFormulas,
  deleteFormula as apiDeleteFormula,
  type FormulaExplanation,
} from "../api";

export interface FormulasBackend {
  explain(
    courseId: string,
    pdfPage: number,
    imageBase64: string,
    context: string,
    level: string,
    force?: boolean,
  ): Promise<FormulaExplanation>;
  list(courseId: string, limit?: number): Promise<FormulaExplanation[]>;
  remove(id: string): Promise<void>;
}

const defaultBackend: FormulasBackend = {
  explain: (courseId, pdfPage, imageBase64, context, level, force) =>
    apiExplainFormula(courseId, pdfPage, imageBase64, context, level, force),
  list: (courseId, limit) => apiListFormulas(courseId, limit),
  remove: (id) => apiDeleteFormula(id),
};

export const useFormulasStore = defineStore("formulas", {
  state: () => ({
    backend: defaultBackend as FormulasBackend,
    courseId: "",
    items: [] as FormulaExplanation[],
    current: null as FormulaExplanation | null,
    pending: null as { pdfPage: number; level: string } | null,
    error: "",
    loading: false,
  }),
  actions: {
    bindBackend(backend: FormulasBackend) {
      this.backend = backend;
    },
    async load(courseId: string, limit = 100) {
      this.courseId = courseId;
      this.loading = true;
      this.error = "";
      try {
        this.items = await this.backend.list(courseId, limit);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      } finally {
        this.loading = false;
      }
    },
    /** Returns the explanation, or null when the request failed (error is set). */
    async explain(
      courseId: string,
      pdfPage: number,
      imageBase64: string,
      context: string,
      level: string,
      force = false,
    ): Promise<FormulaExplanation | null> {
      this.pending = { pdfPage, level };
      this.error = "";
      try {
        const record = await this.backend.explain(
          courseId,
          pdfPage,
          imageBase64,
          context,
          level,
          force,
        );
        this.current = record;
        this.items = [record, ...this.items.filter((f) => f.id !== record.id)];
        return record;
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        return null;
      } finally {
        this.pending = null;
      }
    },
    /** Aborts the in-flight explanation (the backend drops the request). */
    async cancel() {
      this.pending = null;
      this.error = "";
      try {
        await cancelAnalysis();
      } catch {
        /* backend already idle */
      }
    },
    /** Re-explains the current crop at another depth level (cached on the backend). */
    async switchLevel(level: string) {
      const current = this.current;
      if (!current || current.level === level) return;
      this.current = this.items.find((f) => f.level === level && f.pdfPage === current.pdfPage) ?? current;
    },
    async remove(id: string) {
      this.items = this.items.filter((f) => f.id !== id);
      if (this.current?.id === id) this.current = null;
      try {
        await this.backend.remove(id);
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
      }
    },
    clear() {
      this.courseId = "";
      this.items = [];
      this.current = null;
      this.pending = null;
      this.error = "";
    },
  },
});
