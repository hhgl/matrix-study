import { describe, it, expect, beforeEach, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { useDerivationsStore, type DerivationsBackend } from "./derivations";
import type { Derivation } from "../api";

function sample(overrides: Partial<Derivation> = {}): Derivation {
  return {
    id: "d-1",
    courseId: "demo",
    episodeId: "p01",
    videoTime: 12.5,
    section: "0.2",
    pdfPage: 4,
    imagePath: "data/derivations/d-1.png",
    imageFingerprint: "abc",
    title: "切比雪夫不等式",
    summary: "用马尔可夫不等式",
    steps: [{ text: "对非负数用马尔可夫", latex: "P \\le 1" }],
    symbols: [{ name: "\\mu", meaning: "期望" }],
    result: "P \\le 1",
    confidence: "high",
    model: "vision-model",
    createdAt: 1,
    ...overrides,
  };
}

function fakeBackend(overrides: Partial<DerivationsBackend> = {}): DerivationsBackend {
  return {
    analyzeFrame: vi.fn().mockResolvedValue(sample()),
    listDerivations: vi.fn().mockResolvedValue([sample()]),
    deleteDerivation: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  };
}

const input = {
  courseId: "demo",
  episodeId: "p01",
  videoTime: 12.5,
  imageBase64: "cG5n",
};

describe("derivations store", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("loads the stored derivations of a course", async () => {
    const store = useDerivationsStore();
    store.bindBackend(fakeBackend());
    await store.load("demo");
    expect(store.items).toHaveLength(1);
    expect(store.items[0].title).toBe("切比雪夫不等式");
    expect(store.courseId).toBe("demo");
  });

  it("records an analysis at the top of the list", async () => {
    const store = useDerivationsStore();
    store.bindBackend(
      fakeBackend({
        analyzeFrame: vi.fn().mockResolvedValue(sample({ id: "d-2", title: "柯西不等式" })),
      }),
    );
    const record = await store.analyze(input);
    expect(record?.id).toBe("d-2");
    expect(store.items[0].title).toBe("柯西不等式");
    expect(store.pending).toBeNull();
    expect(store.error).toBe("");
  });

  it("does not duplicate a cached record", async () => {
    const store = useDerivationsStore();
    store.bindBackend(fakeBackend());
    await store.analyze(input);
    await store.analyze(input);
    expect(store.items).toHaveLength(1);
  });

  it("surfaces the backend error instead of throwing", async () => {
    const store = useDerivationsStore();
    store.bindBackend(
      fakeBackend({
        analyzeFrame: vi.fn().mockRejectedValue(new Error("上一帧还在识别中，请稍候")),
      }),
    );
    const record = await store.analyze(input);
    expect(record).toBeNull();
    expect(store.error).toContain("识别中");
    expect(store.pending).toBeNull();
  });

  it("removes a record and clears on course switch", async () => {
    const store = useDerivationsStore();
    store.bindBackend(fakeBackend());
    await store.load("demo");
    await store.remove("d-1");
    expect(store.items).toHaveLength(0);

    await store.load("demo");
    store.clear();
    expect(store.items).toHaveLength(0);
    expect(store.courseId).toBe("");
  });

  it("forwards merged/cropped capture options to the backend", async () => {
    const store = useDerivationsStore();
    const backend = fakeBackend();
    store.bindBackend(backend);
    await store.analyze({
      ...input,
      previousImageBase64: "b2xk",
      cropped: true,
    });
    expect(backend.analyzeFrame).toHaveBeenCalledWith({
      ...input,
      previousImageBase64: "b2xk",
      cropped: true,
    });
  });

  it("analyses a cropped figure and puts it on top", async () => {
    const figure = sample({ id: "f-9", kind: "figure", episodeId: "", pdfPage: 2, videoTime: 0 });
    const backend = fakeBackend({
      analyzeFigure: vi.fn().mockResolvedValue(figure),
    });
    const store = useDerivationsStore();
    store.bindBackend(backend);
    store.items = [sample()];

    const record = await store.analyzeFigure("demo", 2, "BASE64");

    expect(backend.analyzeFigure).toHaveBeenCalledWith("demo", 2, "BASE64");
    expect(record?.id).toBe("f-9");
    expect(store.items.map((d) => d.id)).toEqual(["f-9", "d-1"]);
    expect(store.pending).toBeNull();
  });
});
