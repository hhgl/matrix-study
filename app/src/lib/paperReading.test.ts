import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { CloseReading } from "../api";
import {
  PAPER_READINGS_KEY,
  forgetReading,
  loadPaperReadings,
  readingFor,
  recordReading,
  savePaperReadings,
} from "./paperReading";

const root = process.cwd();

function reading(translation = "我们提出一种方法。"): CloseReading {
  return {
    structure: ["主干：We propose a method."],
    words: [],
    translation,
    writing: { technique: "", pattern: "", rewrite: "", tip: "" },
  };
}

const passage = (sentence: string, page = 3) => ({ sentence, context: "", page });

function fakeStorage(initial: Record<string, string> = {}) {
  const data = { ...initial };
  return {
    data,
    getItem: (key: string) => data[key] ?? null,
    setItem: (key: string, value: string) => {
      data[key] = value;
    },
  };
}

describe("paperReading", () => {
  it("keeps each paper's reading under that paper only", () => {
    let map = recordReading({}, "p1", passage("We propose X."), reading("甲"));
    map = recordReading(map, "p2", passage("It was a coup."), reading("乙"));
    expect(readingFor(map, "p1")?.passage.sentence).toBe("We propose X.");
    expect(readingFor(map, "p1")?.reading.translation).toBe("甲");
    expect(readingFor(map, "p2")?.reading.translation).toBe("乙");
    expect(readingFor(map, "p3")).toBeNull();
    expect(readingFor(map, "")).toBeNull();
  });

  it("forgets only the paper asked about", () => {
    let map = recordReading({}, "p1", passage("A."), reading("甲"));
    map = recordReading(map, "p2", passage("B."), reading("乙"));
    const next = forgetReading(map, "p1");
    expect(readingFor(next, "p1")).toBeNull();
    expect(readingFor(next, "p2")?.reading.translation).toBe("乙");
    expect(map && readingFor(map, "p1")).not.toBeNull();
  });

  it("round-trips the saved readings and tolerates damaged or foreign storage", () => {
    const storage = fakeStorage();
    let map = recordReading({}, "p1", passage("We propose X.", 7), reading("甲"));
    savePaperReadings(map, storage);
    expect(storage.data[PAPER_READINGS_KEY]).toContain("We propose X.");
    expect(loadPaperReadings(storage)).toEqual(map);
    expect(loadPaperReadings(fakeStorage())).toEqual({});
    expect(loadPaperReadings(fakeStorage({ [PAPER_READINGS_KEY]: "{broken" }))).toEqual({});
    expect(loadPaperReadings(fakeStorage({ [PAPER_READINGS_KEY]: "[]" }))).toEqual({});
    const mixed = JSON.stringify({
      ok: { passage: passage("Fine."), reading: reading() },
      odd: { passage: { page: 1 }, reading: reading() },
    });
    expect(Object.keys(loadPaperReadings(fakeStorage({ [PAPER_READINGS_KEY]: mixed })))).toEqual(["ok"]);
    map = { ...map };
    expect(readingFor(map, "p1")?.passage.page).toBe(7);
    // A storage that refuses to write must not break the reading on screen.
    expect(() =>
      savePaperReadings(map, {
        setItem: () => {
          throw new Error("quota");
        },
      }),
    ).not.toThrow();
  });
});

describe("精读 is bound to its paper", () => {
  const app = readFileSync(join(root, "src/App.vue"), "utf8");

  it("selecting text or opening a highlight no longer wipes the reading", () => {
    const select = app.slice(app.indexOf("async function onPdfTextSelect"), app.indexOf("// ── Highlights & notes"));
    expect(select).not.toContain("closeSelectionReading");
    const open = app.slice(app.indexOf("async function onHighlightOpen"), app.indexOf("async function onPdfTextSelect"));
    expect(open).not.toContain("closeSelectionReading");
  });

  it("the tab follows the paper that is open and keeps what was read", () => {
    expect(app).toContain("restorePaperReading");
    expect(app).toContain("recordReading");
    expect(app).toMatch(/watch\(\s*\(\) => courses\.active\?\.id/);
    expect(app).not.toMatch(/watch\(pdfSrc, closeSelectionReading\)/);
  });

  it("a saved highlight only borrows the reading of its own sentence", () => {
    const save = app.slice(app.indexOf("async function saveSelectionHighlight"), app.indexOf("type PickedPassage"));
    expect(save).toContain("readingPassage");
    expect(save).toMatch(/payload\.text/);
  });
});
