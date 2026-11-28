import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useFormulasStore, type FormulasBackend } from "./formulas";
import type { FormulaExplanation } from "../api";

function record(id: string, level: string, pdfPage = 3): FormulaExplanation {
  return {
    id,
    courseId: "paper-mistral-7b",
    pdfPage,
    fingerprint: `${id}-fp`,
    level,
    imagePath: `data/formulas/${id}.png`,
    title: "收敛速度",
    latex: "x",
    intuition: "直觉",
    symbols: [],
    steps: [],
    prerequisites: [],
    pitfalls: [],
    check: { question: "", answer: "" },
    confidence: "high",
    model: "m",
    createdAt: 1,
  };
}

function backend(overrides: Partial<FormulasBackend> = {}): FormulasBackend {
  return {
    explain: vi.fn().mockResolvedValue(record("fx-1", "intuition")),
    list: vi.fn().mockResolvedValue([record("fx-old", "intuition", 2)]),
    remove: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

describe("formulas store", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("loads the cached explanations for the course", async () => {
    const b = backend();
    const store = useFormulasStore();
    store.bindBackend(b);
    await store.load("paper-mistral-7b");
    expect(b.list).toHaveBeenCalledWith("paper-mistral-7b", 100);
    expect(store.items.map((f) => f.id)).toEqual(["fx-old"]);
    expect(store.courseId).toBe("paper-mistral-7b");
  });

  it("puts a new explanation on top and keeps the current one", async () => {
    const b = backend();
    const store = useFormulasStore();
    store.bindBackend(b);
    await store.load("paper-mistral-7b");
    const got = await store.explain("paper-mistral-7b", 3, "AAAA", "上下文句子", "intuition");
    expect(got?.id).toBe("fx-1");
    expect(b.explain).toHaveBeenCalledWith("paper-mistral-7b", 3, "AAAA", "上下文句子", "intuition", false);
    expect(store.items.map((f) => f.id)).toEqual(["fx-1", "fx-old"]);
    expect(store.current?.id).toBe("fx-1");
    expect(store.pending).toBeNull();
  });

  it("does not duplicate a record that the backend already had (cache hit)", async () => {
    const existing = record("fx-old", "intuition", 3);
    const b = backend({ explain: vi.fn().mockResolvedValue(existing) });
    const store = useFormulasStore();
    store.bindBackend(b);
    await store.load("paper-mistral-7b");
    await store.explain("paper-mistral-7b", 3, "AAAA", "", "intuition");
    expect(store.items.map((f) => f.id)).toEqual(["fx-old"]);
  });

  it("turns a failure into error without throwing", async () => {
    const b = backend({ explain: vi.fn().mockRejectedValue(new Error("当前模型不支持图片识别")) });
    const store = useFormulasStore();
    store.bindBackend(b);
    const got = await store.explain("paper-mistral-7b", 3, "AAAA", "", "intuition");
    expect(got).toBeNull();
    expect(store.error).toBe("当前模型不支持图片识别");
    expect(store.pending).toBeNull();
  });

  it("switches to the cached record of another level on the same page", async () => {
    const b = backend({ list: vi.fn().mockResolvedValue([record("fx-u", "undergraduate"), record("fx-i", "intuition")]) });
    const store = useFormulasStore();
    store.bindBackend(b);
    await store.load("paper-mistral-7b");
    store.current = store.items[1];
    await store.switchLevel("undergraduate");
    expect(store.current?.id).toBe("fx-u");
    await store.switchLevel("rigorous");
    expect(store.current?.id).toBe("fx-u");
  });

  it("removes an item and clears the current one when it was deleted", async () => {
    const b = backend();
    const store = useFormulasStore();
    store.bindBackend(b);
    await store.load("paper-mistral-7b");
    store.current = store.items[0];
    await store.remove("fx-old");
    expect(b.remove).toHaveBeenCalledWith("fx-old");
    expect(store.items).toHaveLength(0);
    expect(store.current).toBeNull();
  });
});
