import { describe, expect, it } from "vitest";
import { textbookLabel, textbookList } from "./textbooks";
import type { Index } from "./segmentQuery";

function index(partial: Partial<Index>): Index {
  return {
    textbook: { title: "T", author: "A", pdfFile: "book.pdf", pageOffset: 0 },
    chapters: [],
    episodes: [],
    ...partial,
  };
}

describe("textbookList", () => {
  it("falls back to the single textbook of an old course", () => {
    expect(textbookList(index({})).map((book) => book.pdfFile)).toEqual(["book.pdf"]);
  });

  it("returns nothing when the course has no PDF", () => {
    expect(textbookList(index({ textbook: { title: "", author: "", pdfFile: "", pageOffset: 0 } }))).toEqual([]);
    expect(textbookList(null)).toEqual([]);
  });

  it("lists the primary textbook first, then extra volumes", () => {
    const books = textbookList(
      index({
        textbooks: [
          { title: "Reference", author: "", pdfFile: "ref.pdf", pageOffset: 0 },
          { title: "Duplicate", author: "", pdfFile: "book.pdf", pageOffset: 0 },
          { title: "Broken", author: "", pdfFile: "", pageOffset: 0 },
        ],
      }),
    );
    expect(books.map((book) => book.pdfFile)).toEqual(["book.pdf", "ref.pdf"]);
  });
});

describe("textbookLabel", () => {
  it("keeps short titles and trims long ones from both ends", () => {
    const book = (title: string, pdfFile = "x.pdf") => ({ title, author: "", pdfFile, pageOffset: 0 });
    expect(textbookLabel(book("Lecture Notes"))).toBe("Lecture Notes");
    expect(textbookLabel(book("A".repeat(40)), 10)).toBe("AAAAA…AAAA");
    // Sibling decks differ at the tail, so the cut must keep it.
    const s1 = book("Ch8 Plane Electromagnetic Waves-2026_S1");
    const s2 = book("Ch8 Plane Electromagnetic Waves-2026_S2(1)");
    expect(textbookLabel(s1)).toContain("_S1");
    expect(textbookLabel(s2)).toContain("_S2(1)");
    expect(textbookLabel(book("", "fallback.pdf"))).toBe("fallback");
  });
});
