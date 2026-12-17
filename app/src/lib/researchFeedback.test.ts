import { describe, it, expect, beforeEach, vi } from "vitest";
import { feedbackKey, loadFeedback, saveFeedback, toggleFeedback } from "./researchFeedback";

function memoryStorage() {
  const map = new Map<string, string>();
  return {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => { map.set(key, value); },
  };
}

beforeEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

describe("researchFeedback", () => {
  it("round-trips feedback through storage", () => {
    const storage = memoryStorage();
    let map = loadFeedback(storage);
    map = toggleFeedback(map, "conv-1", "turn-1", "up");
    saveFeedback(map, storage);
    expect(loadFeedback(storage)).toEqual({ "conv-1/turn-1": "up" });
  });

  it("clicking the active thumb clears it", () => {
    let map = loadFeedback();
    map = toggleFeedback(map, "c", "t", "down");
    expect(map[feedbackKey("c", "t")]).toBe("down");
    map = toggleFeedback(map, "c", "t", "down");
    expect(map[feedbackKey("c", "t")]).toBeUndefined();
  });

  it("ignores corrupted storage and invalid values", () => {
    localStorage.setItem("matrixstudy.research-feedback.v1", "{not json");
    expect(loadFeedback()).toEqual({});
    localStorage.setItem("matrixstudy.research-feedback.v1", JSON.stringify({ "c/t": "sideways", ok: "up" }));
    expect(loadFeedback()).toEqual({ ok: "up" });
  });

  it("swallows storage failures", () => {
    const failing = { getItem: () => null, setItem: () => { throw new Error("quota"); } };
    expect(() => saveFeedback({ "c/t": "up" }, failing)).not.toThrow();
    expect(loadFeedback(failing)).toEqual({});
  });
});
