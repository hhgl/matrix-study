import { describe, it, expect } from "vitest";
import {
  lineAt,
  LINGER_SECONDS,
  subtitleRowHeight,
  subtitleRowShare,
  clampRowPx,
  rowPxAfterDrag,
  rowRatioForStorage,
  rowPxFromRatio,
  SUBTITLE_ROW_MIN_PX,
  type SubtitleLine,
} from "./subtitles";

const lines: SubtitleLine[] = [
  { start: 0, end: 5, text: "第一句" },
  { start: 5, end: 10, text: "第二句" },
  { start: 20, end: 25, text: "第三句" },
];

describe("lineAt", () => {
  it("returns the line covering the given time", () => {
    expect(lineAt(lines, 0)?.text).toBe("第一句");
    expect(lineAt(lines, 4.9)?.text).toBe("第一句");
    expect(lineAt(lines, 5)?.text).toBe("第二句");
    expect(lineAt(lines, 22)?.text).toBe("第三句");
  });

  it("lingers briefly after a line ends instead of blinking", () => {
    expect(lineAt(lines, 10.5)?.text).toBe("第二句");
    expect(lineAt(lines, 10 + LINGER_SECONDS + 0.1)).toBeNull();
  });

  it("shows nothing before the transcript starts", () => {
    expect(lineAt([{ start: 5, end: 9, text: "x" }], 1)).toBeNull();
  });

  it("shows nothing after the transcript ends", () => {
    expect(lineAt(lines, 10_000)).toBeNull();
  });

  it("handles empty input and non-finite times", () => {
    expect(lineAt([], 3)).toBeNull();
    expect(lineAt(lines, NaN)).toBeNull();
  });
});

describe("subtitleRowHeight", () => {
  it("uses the letterbox area when the stage is taller than the video", () => {
    // 800x600 stage, 16:9 video -> 450px picture, 150px letterbox
    expect(subtitleRowHeight(800, 600, 16 / 9)).toBe(150);
  });

  it("takes only a ~3-line slice when the picture is height-bound", () => {
    // 800x400 stage, 16:9 video -> width-bound 450 > 400, so every row pixel
    // costs video; keep the slice small (~3 lines) so the picture stays big.
    expect(subtitleRowHeight(800, 400, 16 / 9)).toBe(96);
    // Tiny stage: the slice still yields to the 45% cap.
    expect(subtitleRowHeight(300, 200, 16 / 9)).toBe(90);
  });

  it("never exceeds the cap on very tall stages", () => {
    // 400x1400 stage: huge letterbox, but the row is capped
    const row = subtitleRowHeight(400, 1400, 16 / 9);
    expect(row).toBeLessThanOrEqual(340);
    expect(row).toBeGreaterThanOrEqual(96);
  });

  it("returns zero for degenerate input", () => {
    expect(subtitleRowHeight(0, 500, 1.7)).toBe(0);
    expect(subtitleRowHeight(500, 0, 1.7)).toBe(0);
    expect(subtitleRowHeight(500, 500, 0)).toBe(0);
  });
});

describe("subtitleRowShare", () => {
  it("reports the fraction of the stage", () => {
    expect(subtitleRowShare(150, 600)).toBeCloseTo(0.25);
    expect(subtitleRowShare(150, 0)).toBe(0);
  });
});

describe("user-resizable row", () => {
  it("clamps the dragged height into range", () => {
    expect(clampRowPx(200, 400)).toBe(200);
    expect(clampRowPx(10, 400)).toBe(SUBTITLE_ROW_MIN_PX);
    expect(clampRowPx(5000, 400)).toBe(300); // 0.75 * 400
    expect(clampRowPx(200, 0)).toBe(SUBTITLE_ROW_MIN_PX);
  });

  it("grows when dragged up and shrinks when dragged down", () => {
    expect(rowPxAfterDrag(96, 500, 440, 800)).toBe(156);
    expect(rowPxAfterDrag(96, 500, 560, 800)).toBe(SUBTITLE_ROW_MIN_PX); // clamped
  });

  it("stores a ratio and restores it against a resized stage", () => {
    const ratio = rowRatioForStorage(160, 800);
    expect(ratio).toBe(0.2);
    expect(rowPxFromRatio(ratio!, 600)).toBe(120);
    expect(rowPxFromRatio(0, 600)).toBeNull();
    expect(rowRatioForStorage(0, 600)).toBeNull();
  });
});
