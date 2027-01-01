import { describe, it, expect, beforeEach } from "vitest";
import { setActivePinia, createPinia } from "pinia";
import { useLinkageStore } from "./linkage";

// Two episodes, each split into two chapter-level segments across sections.
const INDEX = {
  textbook: { title: "T", author: "A", pdfFile: "b.pdf", pageOffset: 8 },
  chapters: [],
  episodes: [
    {
      id: "p03",
      title: "P03",
      videoFile: "p03.mp4",
      transcriptFile: "t.json",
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
} as const;

describe("useLinkageStore", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("defaults: no episode, no page, not suspended", () => {
    const s = useLinkageStore();
    expect(s.currentEpisodeId).toBe("");
    expect(s.pdfPage).toBe(0);
    expect(s.followSuspended).toBe(false);
    expect(s.currentTime).toBe(0);
  });

  it("bindIndex clears a stale playhead from the previous course", () => {
    const s = useLinkageStore();
    s.bindIndex(INDEX as never);
    s.jumpTo("p03", 600, 45);
    expect(s.currentEpisodeId).toBe("p03");
    // 切到另一门课（如论文课程）：旧集号必须清掉，否则提问附带 unknown episode。
    s.bindIndex({ episodes: [] } as never);
    expect(s.currentEpisodeId).toBe("");
    expect(s.currentTime).toBe(0);
    expect(s.pdfPage).toBe(0);
    expect(s.activeSection).toBe("");
    expect(s.followSuspended).toBe(false);
  });

  it("jumpTo sets episode, seeks time, and sets the PDF page from the segment", () => {
    const s = useLinkageStore();
    s.bindIndex(INDEX as never);
    s.jumpTo("p03", 600);
    expect(s.currentEpisodeId).toBe("p03");
    expect(s.currentTime).toBe(600);
    expect(s.pdfPage).toBe(45); // segment 1.4
    expect(s.activeSection).toBe("1.4");
    // a jump resumes follow
    expect(s.followSuspended).toBe(false);
  });

  it("jumpTo a time in the first segment sets the first segment's page", () => {
    const s = useLinkageStore();
    s.bindIndex(INDEX as never);
    s.jumpTo("p03", 100);
    expect(s.pdfPage).toBe(27);
    expect(s.activeSection).toBe("1.1");
  });

  it("updateTime follows the video: moves PDF page when the segment changes", () => {
    const s = useLinkageStore();
    s.bindIndex(INDEX as never);
    s.jumpTo("p03", 100);
    expect(s.pdfPage).toBe(27);
    // advance within the same segment -> page unchanged
    s.updateTime(400);
    expect(s.pdfPage).toBe(27);
    // cross into the next segment -> page follows
    s.updateTime(600);
    expect(s.pdfPage).toBe(45);
    expect(s.activeSection).toBe("1.4");
  });

  it("does not move the PDF page when follow is suspended (manual page flip)", () => {
    const s = useLinkageStore();
    s.bindIndex(INDEX as never);
    s.jumpTo("p03", 100);
    s.suspendFollow(); // user manually flipped/scrolled the PDF
    s.updateTime(600); // would otherwise move to page 45
    expect(s.pdfPage).toBe(27);
  });

  it("a new jumpTo resumes follow after a suspension", () => {
    const s = useLinkageStore();
    s.bindIndex(INDEX as never);
    s.jumpTo("p03", 100);
    s.suspendFollow();
    expect(s.followSuspended).toBe(true);
    s.jumpTo("p03", 600);
    expect(s.followSuspended).toBe(false);
    expect(s.pdfPage).toBe(45);
  });

  it("setPdfPage records a manual page and suspends follow", () => {
    const s = useLinkageStore();
    s.bindIndex(INDEX as never);
    s.jumpTo("p03", 100);
    s.setPdfPage(99);
    expect(s.pdfPage).toBe(99);
    expect(s.followSuspended).toBe(true);
  });

  it("handles an unknown episode/time without throwing", () => {
    const s = useLinkageStore();
    s.bindIndex(INDEX as never);
    s.jumpTo("nope", 5);
    expect(s.currentEpisodeId).toBe("nope");
    expect(s.pdfPage).toBe(0);
    s.updateTime(-100);
    expect(s.pdfPage).toBe(0);
  });
});
