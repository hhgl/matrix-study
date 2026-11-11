// Subtitle timing helpers. Kept pure so the "which line is speaking now"
// decision is unit-testable without a <video> element.

export interface SubtitleLine {
  start: number;
  end: number;
  text: string;
}

/** How long a line stays on screen after it ends (covers pauses/gaps). */
export const LINGER_SECONDS = 2.5;

/**
 * The line to display at `time`: the last line that has started, as long as it
 * did not end more than LINGER_SECONDS ago. Returns null when nothing should be
 * shown (before the first line, long silence, or after the transcript ends).
 */
export function lineAt(lines: SubtitleLine[], time: number): SubtitleLine | null {
  if (!lines.length || !Number.isFinite(time)) return null;
  let lo = 0;
  let hi = lines.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].start <= time) {
      found = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  if (found < 0) return null;
  const line = lines[found];
  if (time - line.end > LINGER_SECONDS) return null;
  return line;
}
