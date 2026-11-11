import { describe, it, expect } from "vitest";
import { lineAt, LINGER_SECONDS, type SubtitleLine } from "./subtitles";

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
