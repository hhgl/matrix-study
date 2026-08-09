import { describe, it, expect } from "vitest";
import {
  segmentAt,
  sectionLocations,
  nearestVideoLocation,
  type Segment,
  type Episode,
} from "./segmentQuery";

const segs = (): Segment[] => [
  {
    section: "0.1",
    videoStart: 0,
    videoEnd: 100,
    bookPage: 1,
    pdfPage: 11,
    summary: "s1",
    confidence: "high",
    evidence: "e1",
  },
  {
    section: "0.2",
    videoStart: 100,
    videoEnd: 300,
    bookPage: 5,
    pdfPage: 15,
    summary: "s2",
    confidence: "high",
    evidence: "e2",
  },
  {
    section: "1.1",
    videoStart: 300,
    videoEnd: 600,
    bookPage: 19,
    pdfPage: 29,
    summary: "s3",
    confidence: "medium",
    evidence: "e3",
  },
];

describe("segmentAt", () => {
  it("returns the segment whose interval contains the time", () => {
    expect(segmentAt(segs(), 50)?.section).toBe("0.1");
    expect(segmentAt(segs(), 150)?.section).toBe("0.2");
    expect(segmentAt(segs(), 599)?.section).toBe("1.1");
  });

  it("treats a boundary time as the start of the later segment", () => {
    expect(segmentAt(segs(), 100)?.section).toBe("0.2");
    expect(segmentAt(segs(), 300)?.section).toBe("1.1");
  });

  it("returns undefined when time is before the first segment", () => {
    expect(segmentAt(segs(), -1)).toBeUndefined();
  });

  it("returns undefined when time is at or after the last segment's end", () => {
    expect(segmentAt(segs(), 600)).toBeUndefined();
    expect(segmentAt(segs(), 9999)).toBeUndefined();
  });

  it("returns undefined for an empty segment list", () => {
    expect(segmentAt([], 10)).toBeUndefined();
  });
});

describe("sectionLocations", () => {
  const episodes = (): Episode[] => [
    {
      id: "p01",
      title: "ep1",
      videoFile: "p01.mp4",
      transcriptFile: "p01.json",
      durationSec: 600,
      segments: [
        {
          section: "1.1",
          videoStart: 0,
          videoEnd: 200,
          bookPage: 19,
          pdfPage: 29,
          summary: "",
          confidence: "high",
          evidence: "",
        },
      ],
    },
    {
      id: "p02",
      title: "ep2",
      videoFile: "p02.mp4",
      transcriptFile: "p02.json",
      durationSec: 800,
      segments: [
        {
          section: "1.1",
          videoStart: 50,
          videoEnd: 300,
          bookPage: 19,
          pdfPage: 29,
          summary: "",
          confidence: "high",
          evidence: "",
        },
        {
          section: "1.2",
          videoStart: 300,
          videoEnd: 500,
          bookPage: 23,
          pdfPage: 33,
          summary: "",
          confidence: "high",
          evidence: "",
        },
      ],
    },
  ];

  it("aggregates every (episode,start) where a section is taught", () => {
    const locs = sectionLocations(episodes(), "1.1");
    expect(locs).toHaveLength(2);
    expect(locs).toEqual([
      { episodeId: "p01", videoStart: 0, pdfPage: 29 },
      { episodeId: "p02", videoStart: 50, pdfPage: 29 },
    ]);
  });

  it("returns the single location for a section taught once", () => {
    expect(sectionLocations(episodes(), "1.2")).toEqual([
      { episodeId: "p02", videoStart: 300, pdfPage: 33 },
    ]);
  });

  it("returns empty array for a section not present", () => {
    expect(sectionLocations(episodes(), "9.9")).toEqual([]);
  });
});

describe("nearestVideoLocation", () => {
  // Tiny index mirroring the structure of the real app: only a handful of
  // sections have explicit video mappings, the rest are unmapped.
  const episodes = (): Episode[] => [
    {
      id: "p02",
      title: "ep2",
      videoFile: "p02.mp4",
      transcriptFile: "p02.json",
      durationSec: 9000,
      segments: [
        {
          section: "0.1",
          videoStart: 0,
          videoEnd: 1000,
          bookPage: 1,
          pdfPage: 11,
          summary: "",
          confidence: "high",
          evidence: "",
        },
        {
          section: "1.1",
          videoStart: 4078,
          videoEnd: 5000,
          bookPage: 19,
          pdfPage: 29,
          summary: "",
          confidence: "high",
          evidence: "",
        },
      ],
    },
    {
      id: "p05",
      title: "ep5",
      videoFile: "p05.mp4",
      transcriptFile: "p05.json",
      durationSec: 9000,
      segments: [
        {
          section: "1.1",
          videoStart: 0,
          videoEnd: 600,
          bookPage: 19,
          pdfPage: 29,
          summary: "",
          confidence: "high",
          evidence: "",
        },
        {
          section: "1.4",
          videoStart: 600,
          videoEnd: 1500,
          bookPage: 45,
          pdfPage: 55,
          summary: "",
          confidence: "high",
          evidence: "",
        },
      ],
    },
  ];

  it("returns the closest mapping in the same chapter even if the target has its own entry", () => {
    // 1.1 has its own mapping in both p02@4078 and p05@0. The function picks
    // the one with the smallest videoStart (p05@0), so callers get a useful
    // "back to the start of the chapter" jump rather than the late spot.
    const loc = nearestVideoLocation(episodes(), "1.1");
    expect(loc).toEqual({ episodeId: "p05", videoStart: 0, pdfPage: 29 });
  });

  it("falls back to the closest mapped section within the same chapter", () => {
    // 1.2 is unmapped; the closest in chapter 1 is 1.1 in p05 (videoStart=0).
    const loc = nearestVideoLocation(episodes(), "1.2");
    expect(loc).toEqual({ episodeId: "p05", videoStart: 0, pdfPage: 29 });
  });

  it("picks the nearest start time when multiple chapters have candidates", () => {
    // 1.5 unmapped: chapter 1 has 0.1 (p02@0) and 1.1 (p05@0). Both at 0; first wins.
    const loc = nearestVideoLocation(episodes(), "1.5");
    expect(["p02", "p05"]).toContain(loc!.episodeId);
    expect(loc!.videoStart).toBe(0);
  });

  it("returns undefined when the entire chapter has no video mappings", () => {
    // Chapter 6 has no mappings at all in this fixture.
    expect(nearestVideoLocation(episodes(), "6.1")).toBeUndefined();
  });

  it("returns undefined for an empty episode list", () => {
    expect(nearestVideoLocation([], "1.2")).toBeUndefined();
  });
});
