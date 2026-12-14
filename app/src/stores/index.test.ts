import { describe, it, expect, beforeEach } from "vitest";
import { setActivePinia, createPinia } from "pinia";
import { useIndexStore } from "./index";
import type { Index } from "../lib/segmentQuery";

const SAMPLE: Index = {
  textbook: {
    title: "T",
    author: "A",
    pdfFile: "book.pdf",
    pageOffset: 8,
  },
  chapters: [
    {
      number: "1",
      title: "C1",
      sections: [
        { number: "1.1", title: "S1.1", bookPage: 19, pdfPage: 27 },
        { number: "1.4", title: "S1.4", bookPage: 37, pdfPage: 45 },
      ],
    },
  ],
  episodes: [
    {
      id: "p03",
      title: "P03",
      videoFile: "p03.mp4",
      transcriptFile: "transcripts/p03_result.json",
      durationSec: 1000,
      segments: [
        {
          section: "1.1",
          videoStart: 0,
          videoEnd: 500,
          bookPage: 19,
          pdfPage: 27,
          summary: "",
          confidence: "high",
          evidence: "",
        },
        {
          section: "1.4",
          videoStart: 500,
          videoEnd: 1000,
          bookPage: 37,
          pdfPage: 45,
          summary: "",
          confidence: "high",
          evidence: "",
        },
      ],
    },
  ],
};

describe("useIndexStore", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("starts empty and unloaded", () => {
    const store = useIndexStore();
    expect(store.loaded).toBe(false);
    expect(store.index).toBeNull();
    expect(store.episodes).toEqual([]);
  });

  it("loads the index via the provided loader and marks loaded", async () => {
    const store = useIndexStore();
    await store.load(async () => SAMPLE);
    expect(store.loaded).toBe(true);
    expect(store.index?.textbook.pdfFile).toBe("book.pdf");
    expect(store.episodes).toHaveLength(1);
  });

  it("keeps the current document index when a slower previous request finishes", async () => {
    const store = useIndexStore();
    let resolvePrevious!: (value: Index) => void;
    const previous = store.load(() => new Promise(resolve => { resolvePrevious = resolve; }), "course");
    const paper = { ...SAMPLE, chapters: [] };
    await store.load(async () => paper, "paper");
    resolvePrevious(SAMPLE);
    expect(await previous).toBe(false);
    expect(store.courseId).toBe("paper");
    expect(store.chapters).toEqual([]);
  });

  it("sectionsFlat flattens every section across chapters", async () => {
    const store = useIndexStore();
    await store.load(async () => SAMPLE);
    expect(store.sectionsFlat.map((s) => s.number)).toEqual(["1.1", "1.4"]);
  });

  it("sectionLocations aggregates every (episode,start,page) for a section", async () => {
    const store = useIndexStore();
    await store.load(async () => SAMPLE);
    const locs = store.sectionLocations("1.4");
    expect(locs).toEqual([
      { episodeId: "p03", videoStart: 500, pdfPage: 45 },
    ]);
  });

  it("episode(id) returns the matching episode", async () => {
    const store = useIndexStore();
    await store.load(async () => SAMPLE);
    expect(store.episode("p03")?.id).toBe("p03");
    expect(store.episode("nope")).toBeUndefined();
  });

  it("surfaces a loader error without marking loaded", async () => {
    const store = useIndexStore();
    await expect(
      store.load(async () => {
        throw new Error("boom");
      }),
    ).rejects.toThrow("boom");
    expect(store.loaded).toBe(false);
    expect(store.error).toContain("boom");
  });
});
