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

/**
 * Height (px) for the subtitle row, derived from the video area.
 *
 * The video is `object-fit: contain`, so with a stage of stageW x stageH it
 * renders at `min(stageH, stageW / aspect)`. Whatever vertical space is left
 * over is letterbox — the subtitle row may use that without shrinking the
 * picture. When there is no letterbox the picture is height-bound, so every
 * row pixel costs video: the row stays a small ~3-line slice instead.
 */
export function subtitleRowHeight(
  stageW: number,
  stageH: number,
  aspect: number,
): number {
  if (!(stageW > 0) || !(stageH > 0) || !(aspect > 0)) return 0;
  const renderedH = Math.min(stageH, stageW / aspect);
  const letterbox = Math.max(0, stageH - renderedH);
  const minRow = 96;
  const maxRow = Math.min(340, stageH * 0.45);
  if (letterbox >= minRow) return Math.round(Math.min(letterbox, maxRow));
  return Math.round(Math.min(minRow, maxRow));
}

/** Fraction of the stage the subtitles may occupy (used by the panel layout). */
export function subtitleRowShare(row: number, stageH: number): number {
  if (!(stageH > 0)) return 0;
  return Math.min(1, Math.max(0, row / stageH));
}
