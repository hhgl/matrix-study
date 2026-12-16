// 精读 belongs to the paper it was asked about: one reading per paper, kept in
// memory while the app runs and on disk across restarts, so selecting another
// passage, filing a highlight, adding a paper or coming back to the paper never
// wipes what the reader was studying.
import type { CloseReading } from "../api";

export interface ReadingPassage {
  sentence: string;
  context: string;
  page: number;
}

export interface PaperReading {
  passage: ReadingPassage;
  reading: CloseReading;
}

export type PaperReadingMap = Record<string, PaperReading>;

export const PAPER_READINGS_KEY = "matrixstudy.paper-readings";

function isPaperReading(value: unknown): value is PaperReading {
  if (!value || typeof value !== "object") return false;
  const { passage, reading } = value as { passage?: unknown; reading?: unknown };
  if (!passage || typeof passage !== "object") return false;
  const p = passage as Partial<ReadingPassage>;
  if (typeof p.sentence !== "string" || typeof p.page !== "number") return false;
  if (!p.sentence.trim()) return false;
  if (typeof p.context !== "string") return false;
  if (!reading || typeof reading !== "object") return false;
  const r = reading as Partial<CloseReading>;
  return (
    Array.isArray(r.structure) &&
    Array.isArray(r.words) &&
    typeof r.translation === "string" &&
    !!r.writing &&
    typeof r.writing === "object"
  );
}

/** What an earlier session kept per paper; anything malformed is ignored. */
export function loadPaperReadings(
  storage: Pick<Storage, "getItem"> = localStorage,
): PaperReadingMap {
  try {
    const raw = storage.getItem(PAPER_READINGS_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: PaperReadingMap = {};
    for (const [courseId, value] of Object.entries(parsed as Record<string, unknown>)) {
      if (isPaperReading(value)) out[courseId] = value;
    }
    return out;
  } catch {
    return {};
  }
}

/** A storage that refuses the write (quota) must not break the reading on screen. */
export function savePaperReadings(
  map: PaperReadingMap,
  storage: Pick<Storage, "setItem"> = localStorage,
): void {
  try {
    storage.setItem(PAPER_READINGS_KEY, JSON.stringify(map));
  } catch {
    /* the reading is still shown for this session */
  }
}

/** Files a finished reading under the paper it was asked about. */
export function recordReading(
  map: PaperReadingMap,
  courseId: string,
  passage: ReadingPassage,
  reading: CloseReading,
): PaperReadingMap {
  if (!courseId) return map;
  return { ...map, [courseId]: { passage: { ...passage }, reading } };
}

/** Drops one paper's reading; every other paper keeps its own. */
export function forgetReading(map: PaperReadingMap, courseId: string): PaperReadingMap {
  if (!courseId || !(courseId in map)) return map;
  const next = { ...map };
  delete next[courseId];
  return next;
}

export function readingFor(map: PaperReadingMap, courseId: string): PaperReading | null {
  return courseId ? (map[courseId] ?? null) : null;
}
