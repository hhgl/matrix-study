import { describe, it, expect, beforeEach, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { useHighlightsStore, type HighlightsBackend } from "./highlights";
import type { Highlight } from "../api";

function sample(overrides: Partial<Highlight> = {}): Highlight {
  return {
    id: "h-1",
    courseId: "paper",
    pdfPage: 2,
    section: "2.1",
    text: "Sliding Window Attention",
    note: "",
    color: "yellow",
    rect: { x: 0.1, y: 0.2, width: 0.3, height: 0.05 },
    createdAt: 10,
    ...overrides,
  };
}

function fakeBackend(overrides: Partial<HighlightsBackend> = {}): HighlightsBackend {
  return {
    list: vi.fn().mockResolvedValue([sample()]),
    save: vi.fn().mockResolvedValue(sample({ id: "h-2", pdfPage: 3 })),
    updateNote: vi.fn().mockResolvedValue(true),
    attachAnnotation: vi.fn().mockResolvedValue(true),
    remove: vi.fn().mockResolvedValue(true),
    ...overrides,
  };
}

beforeEach(() => {
  setActivePinia(createPinia());
});

describe("highlights store", () => {
  it("loads highlights for a course", async () => {
    const backend = fakeBackend();
    const store = useHighlightsStore();
    store.bindBackend(backend);
    await store.load("paper");
    expect(backend.list).toHaveBeenCalledWith("paper");
    expect(store.items).toHaveLength(1);
    expect(store.loading).toBe(false);
  });

  it("filters highlights by page and groups them for the notes tab", async () => {
    const store = useHighlightsStore();
    store.bindBackend(fakeBackend());
    await store.load("paper");
    store.items = [sample({ id: "a", pdfPage: 3 }), sample({ id: "b", pdfPage: 1 }), sample({ id: "c", pdfPage: 3 })];

    expect(store.forPage(3).map((h) => h.id)).toEqual(["a", "c"]);
    expect([...store.byPage.keys()]).toEqual([1, 3]);
    expect(store.byPage.get(3)).toHaveLength(2);
  });

  it("appends a new highlight", async () => {
    const store = useHighlightsStore();
    store.bindBackend(fakeBackend());
    await store.load("paper");

    const created = await store.add({
      courseId: "paper",
      pdfPage: 3,
      text: "new",
      rect: { x: 0.1, y: 0.1, width: 0.2, height: 0.05 },
    });

    expect(created?.id).toBe("h-2");
    expect(store.items.map((h) => h.id)).toEqual(["h-1", "h-2"]);
  });

  it("rolls the note back when saving fails", async () => {
    const store = useHighlightsStore();
    store.bindBackend(
      fakeBackend({ updateNote: vi.fn().mockRejectedValue(new Error("db is locked")) }),
    );
    await store.load("paper");

    await store.setNote("h-1", "重点");

    expect(store.error).toContain("db is locked");
    expect(store.items[0].note).toBe("");
  });

  it("restores the list when deleting fails", async () => {
    const store = useHighlightsStore();
    store.bindBackend(fakeBackend({ remove: vi.fn().mockRejectedValue(new Error("nope")) }));
    await store.load("paper");

    await store.remove("h-1");

    expect(store.items).toHaveLength(1);
    expect(store.error).toContain("nope");
  });

  it("submits the generated annotation together with the note", async () => {
    const attach = vi.fn().mockResolvedValue(true);
    const store = useHighlightsStore();
    store.bindBackend(fakeBackend({ attachAnnotation: attach }));
    await store.load("paper");
    const target = store.items[0];
    await store.setNote(target.id, "我的理解");
    await store.attachAnnotation(target.id, "滑动窗口注意力", "限制注意力范围。", "为什么截断？");
    expect(attach).toHaveBeenCalledWith(
      target.id,
      "滑动窗口注意力",
      "限制注意力范围。",
      "为什么截断？",
    );
    expect(store.items[0].translation).toBe("滑动窗口注意力");
    expect(store.items[0].explanation).toBe("限制注意力范围。");
  });
});
