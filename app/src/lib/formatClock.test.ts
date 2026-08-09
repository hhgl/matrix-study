import { describe, it, expect } from "vitest";
import { formatClock } from "./formatClock";

describe("formatClock", () => {
  it("formats seconds as mm:ss under an hour", () => {
    expect(formatClock(0)).toBe("00:00");
    expect(formatClock(65)).toBe("01:05");
    expect(formatClock(599)).toBe("09:59");
  });

  it("uses hh:mm:ss at or above one hour", () => {
    expect(formatClock(3600)).toBe("1:00:00");
    expect(formatClock(3661)).toBe("1:01:01");
  });

  it("rounds fractional seconds to the nearest whole second", () => {
    expect(formatClock(64.7)).toBe("01:05");
    expect(formatClock(0.4)).toBe("00:00");
  });

  it("treats negative/NaN as 00:00 rather than rendering nonsense", () => {
    expect(formatClock(-10)).toBe("00:00");
    expect(formatClock(Number.NaN)).toBe("00:00");
  });
});
