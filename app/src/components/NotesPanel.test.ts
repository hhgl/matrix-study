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
