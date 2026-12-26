// Pure query functions over the index.json data model.
// No DOM, no Tauri APIs — safe to unit test in isolation.

export type Confidence = "high" | "medium" | "low";

export interface Segment {
  section: string;
  videoStart: number;
  videoEnd: number;
  bookPage: number;
  pdfPage: number;
  /** Page in extra volumes, keyed by PDF file name. */
  pages?: Record<string, number>;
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
  /** "review" for 习题课/复习课 episodes; absent for normal lectures. */
  kind?: string;
}

export interface Section {
  number: string;
  title: string;
  bookPage: number;
  pdfPage: number;
  /** Page in extra volumes, keyed by PDF file name. */
  pages?: Record<string, number>;
}

export interface Chapter {
  number: string;
  title: string;
  sections: Section[];
}

export interface TextbookInfo {
  title: string;
  author: string;
  pdfFile: string;
  pageOffset: number;
}

export interface CourseSupplement {
  name: string;
  url: string;
}

export interface Index {
  textbook: TextbookInfo;
  /** Extra volumes (lecture notes + reference book). Optional for old courses. */
  textbooks?: TextbookInfo[];
  chapters: Chapter[];
  episodes: Episode[];
  /** 课件补充：随课程保存的外部资料链接。Optional for old courses. */
  supplements?: CourseSupplement[];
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
 * location of the *nearest* taught section in the same chapter.
 *
 * Ordering: smallest section-number distance first (1.5 -> 1.4, not 1.1),
 * then the preceding section on a tie (a skipped §1.7 lands on §1.6, the
 * material taught right before it), then the earliest video start.
 *
 * Returns undefined if the chapter has no mappings at all (chapters the
 * lecture series never covered).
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
  const target = Number(sectionNumber);
  if (!Number.isFinite(target)) return undefined;

  let best: SectionLocation | undefined;
  let bestKey: [number, number, number] | undefined;
  for (const ep of episodes) {
    for (const s of ep.segments) {
      if (s.section.split(".")[0] !== chapter) continue;
      const value = Number(s.section);
      if (!Number.isFinite(value)) continue;
      const distance = Math.abs(value - target);
      const after = value > target ? 1 : 0; // 0 = preceding, preferred on ties
      const key: [number, number, number] = [distance, after, s.videoStart];
      if (!bestKey || lessKey(key, bestKey)) {
        bestKey = key;
        best = {
          episodeId: ep.id,
          videoStart: s.videoStart,
          pdfPage: s.pdfPage,
        };
      }
    }
  }
  return best;
}

function lessKey(
  a: [number, number, number],
  b: [number, number, number],
): boolean {
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return a[i] < b[i];
  }
  return false;
}
