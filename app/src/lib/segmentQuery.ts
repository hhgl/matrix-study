// Pure query functions over the index.json data model.
// No DOM, no Tauri APIs — safe to unit test in isolation.

export type Confidence = "high" | "medium" | "low";

export interface Segment {
  section: string;
  videoStart: number;
  videoEnd: number;
  bookPage: number;
  pdfPage: number;
  summary: string;
  confidence: Confidence;
  evidence: string;
}

export interface Episode {
  id: string;
  title: string;
  videoFile: string;
  transcriptFile: string;
  durationSec: number;
  segments: Segment[];
}

export interface Section {
  number: string;
  title: string;
  bookPage: number;
  pdfPage: number;
}

export interface Chapter {
  number: string;
  title: string;
  sections: Section[];
}

export interface Index {
  textbook: {
    title: string;
    author: string;
    pdfFile: string;
    pageOffset: number;
  };
  chapters: Chapter[];
  episodes: Episode[];
}

export interface SectionLocation {
  episodeId: string;
  videoStart: number;
  pdfPage: number;
}

/**
 * Returns the segment whose half-open interval [videoStart, videoEnd) contains
 * `timeSec`, or undefined if no segment covers it (before the first segment,
 * at/past the end of the last segment, or an empty list).
 */
export function segmentAt(
  segments: Segment[],
  timeSec: number,
): Segment | undefined {
  return segments.find(
    (s) => timeSec >= s.videoStart && timeSec < s.videoEnd,
  );
}

/**
 * Aggregates every (episode, start) location where `sectionNumber` is taught,
 * across all episodes. Used to build multi-entry links for cross-episode
 * sections.
 */
export function sectionLocations(
  episodes: Episode[],
  sectionNumber: string,
): SectionLocation[] {
  const out: SectionLocation[] = [];
  for (const ep of episodes) {
    for (const s of ep.segments) {
      if (s.section === sectionNumber) {
        out.push({
          episodeId: ep.id,
          videoStart: s.videoStart,
          pdfPage: s.pdfPage,
        });
      }
    }
  }
  return out;
}

/**
 * Fallback when `sectionNumber` has no direct video mapping: return the
 * video location closest to it within the same chapter. Returns undefined if
 * the chapter itself has no mappings at all (e.g. chapters the lecture series
 * never covered).
 *
 * Caller should still call `sectionLocations` first; this is only used when
 * the user clicks an unmapped section and we don't want to silently do
 * nothing.
 */
export function nearestVideoLocation(
  episodes: Episode[],
  sectionNumber: string,
): SectionLocation | undefined {
  const chapter = sectionNumber.split(".")[0];
  let best: SectionLocation | undefined;
  for (const ep of episodes) {
    for (const s of ep.segments) {
      if (s.section.split(".")[0] !== chapter) continue;
      const candidate: SectionLocation = {
        episodeId: ep.id,
        videoStart: s.videoStart,
        pdfPage: s.pdfPage,
      };
      if (!best || candidate.videoStart < best.videoStart) {
        best = candidate;
      }
    }
  }
  return best;
}
