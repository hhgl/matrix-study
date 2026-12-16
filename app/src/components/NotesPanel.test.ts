import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import NotesPanel from "./NotesPanel.vue";
import { useHighlightsStore, type HighlightsBackend } from "../stores/highlights";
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
    createdAt: 1,
    ...overrides,
  };
}

function backend(overrides: Partial<HighlightsBackend> = {}): HighlightsBackend {
  return {
    list: vi.fn().mockResolvedValue([]),
    save: vi.fn(),
    updateNote: vi.fn().mockResolvedValue(true),
    remove: vi.fn().mockResolvedValue(true),
    ...overrides,
  };
}

beforeEach(() => {
  setActivePinia(createPinia());
});

describe("NotesPanel", () => {
  it("shows the saved close reading under its highlight, folded by default", async () => {
    const store = useHighlightsStore();
    store.bindBackend(backend());
    store.items = [
      sample({
        text: "We propose X, in which Y.",
        closeReading: {
          structure: ["主干：We propose X", "in which 从句修饰 X"],
          words: [{ w: "hedge", pos: "v.", meaning: "规避" }],
          translation: "我们提出 X，其中 Y。",
          writing: { technique: "先结论后展开", pattern: "We propose X, in which Y", rewrite: "", tip: "" },
        },
      }),
    ];
    const w = mount(NotesPanel);

    const head = w.find('[data-action="toggle-reading"]');
    expect(head.exists()).toBe(true);
    expect(head.text()).toContain("精读");
    expect(w.find('[data-role="reading-body"]').exists()).toBe(false);

    await head.trigger("click");
    const body = w.find('[data-role="reading-body"]');
    expect(body.text()).toContain("主干：We propose X");
    expect(body.text()).toContain("hedge");
    expect(body.text()).toContain("译文：我们提出 X，其中 Y。");
    expect(body.text()).toContain("We propose X, in which Y");
  });

  it("invites the user to highlight something when the list is empty", () => {
    const w = mount(NotesPanel);
    expect(w.find('[data-role="notes-empty"]').exists()).toBe(true);
    expect(w.find('[data-action="export-notes"]').attributes("disabled")).toBeDefined();
  });

  it("groups highlights by page and jumps to the page", async () => {
    const store = useHighlightsStore();
    store.bindBackend(backend());
    store.items = [sample({ id: "a", pdfPage: 2 }), sample({ id: "b", pdfPage: 5 })];
    const w = mount(NotesPanel);

    expect(w.findAll(".notes-group")).toHaveLength(2);
    expect(w.text()).toContain("Sliding Window Attention");
    await w.find('[data-action="jump-page"]').trigger("click");
    expect(w.emitted("jump")).toEqual([[2]]);
  });

  it("saves the note when the textarea loses focus", async () => {
    const updateNote = vi.fn().mockResolvedValue(true);
    const store = useHighlightsStore();
    store.bindBackend(backend({ updateNote }));
    store.items = [sample()];
    const w = mount(NotesPanel);

    const textarea = w.find('[data-role="note-input"]');
    await textarea.setValue("这一步是关键");
    await textarea.trigger("blur");

    expect(updateNote).toHaveBeenCalledWith("h-1", "这一步是关键");
    expect(store.items[0].note).toBe("这一步是关键");
  });

  it("shows the question and the AI's answer under the passage, and says when none was filed", () => {
    const store = useHighlightsStore();
    store.bindBackend(backend());
    store.items = [
      sample({ id: "a", question: "为何只用注意力？", answer: "因为序列可以并行。" }),
      sample({ id: "b", pdfPage: 3, question: "那并行呢？" }),
    ];
    const w = mount(NotesPanel);
    const first = w.find('[data-note-id="a"]');
    expect(first.find('[data-role="note-question"]').text()).toContain("为何只用注意力？");
    expect(first.find('[data-role="note-answer"]').text()).toContain("因为序列可以并行。");
    const second = w.find('[data-note-id="b"]');
    expect(second.find('[data-role="note-answer"]').exists()).toBe(false);
    expect(second.find('[data-role="note-answer-missing"]').exists()).toBe(true);
    // A passage nobody asked about shows no Q&A block at all.
    expect(w.find('[data-note-id="b"] [data-role="note-qa"]').exists()).toBe(true);
  });

  it("recolours a highlight from the list, and shows nothing picked for a colour it does not know", async () => {
    const setColor = vi.fn().mockResolvedValue(true);
    const store = useHighlightsStore();
    store.bindBackend(backend({ setColor }));
    store.items = [sample({ color: "yellow" }), sample({ id: "h-2", pdfPage: 3, color: "neon" })];
    const w = mount(NotesPanel);
    const item = w.find('[data-note-id="h-1"]');
    expect(item.find('[data-role="highlight-colors"] [aria-checked="true"]').attributes("data-color")).toBe("yellow");
    await item.find('[data-role="highlight-colors"] [data-color="purple"]').trigger("click");
    expect(setColor).toHaveBeenCalledWith("h-1", "purple");
    expect(store.items[0].color).toBe("purple");
    const odd = w.find('[data-note-id="h-2"]');
    expect(odd.findAll('[data-role="color-dot"][aria-checked="true"]')).toHaveLength(0);
  });

  it("leaves the Q&A block out for a passage nobody asked about", () => {
    const store = useHighlightsStore();
    store.bindBackend(backend());
    store.items = [sample()];
    const w = mount(NotesPanel);
    expect(w.find('[data-role="note-qa"]').exists()).toBe(false);
  });

  it("deletes a highlight", async () => {
    const remove = vi.fn().mockResolvedValue(true);
    const store = useHighlightsStore();
    store.bindBackend(backend({ remove }));
    store.items = [sample()];
    const w = mount(NotesPanel);

    await w.find('[data-action="delete-highlight"]').trigger("click");
    expect(remove).toHaveBeenCalledWith("h-1");
    expect(store.items).toHaveLength(0);
  });
});
