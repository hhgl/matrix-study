import { describe, it, expect } from "vitest";
import {
  todayIso,
  monthOf,
  shiftDay,
  daysInMonth,
  localMidnightMs,
  computeStreak,
  imageExtForMime,
  blobToBase64,
  extractImageRefs,
} from "./diary";

describe("todayIso", () => {
  it("formats the local date as yyyy-mm-dd", () => {
    // 2026-12-21 22:30 local → that same local day.
    const d = new Date(2026, 11, 21, 22, 30, 0);
    expect(todayIso(d)).toBe("2026-12-21");
  });
  it("rolls over at local midnight", () => {
    const d = new Date(2026, 11, 21, 23, 59, 59);
    expect(todayIso(d)).toBe("2026-12-21");
    expect(todayIso(new Date(2026, 11, 22, 0, 0, 0))).toBe("2026-12-22");
  });
});

describe("monthOf", () => {
  it("returns yyyy-MM", () => {
    expect(monthOf("2026-12-21")).toBe("2026-12");
    expect(monthOf("2027-01-02")).toBe("2027-01");
  });
});

describe("shiftDay", () => {
  it("steps across month and year boundaries", () => {
    expect(shiftDay("2026-12-01", -1)).toBe("2026-11-30");
    expect(shiftDay("2026-12-31", 1)).toBe("2027-01-01");
    expect(shiftDay("2028-03-01", -1)).toBe("2028-02-29"); // leap year
    expect(shiftDay("2026-03-01", -1)).toBe("2026-02-28");
  });
});

describe("daysInMonth", () => {
  it("handles leap years", () => {
    expect(daysInMonth(2026, 2)).toBe(28);
    expect(daysInMonth(2028, 2)).toBe(29);
    expect(daysInMonth(2026, 12)).toBe(31);
    expect(daysInMonth(2026, 4)).toBe(30);
  });
});

describe("localMidnightMs", () => {
  it("is the epoch ms of that date's 00:00 local", () => {
    expect(localMidnightMs("2026-12-21")).toBe(new Date(2026, 11, 21).getTime());
  });
});

describe("computeStreak", () => {
  it("is 0 with no entries", () => {
    expect(computeStreak([], "2026-12-21")).toBe(0);
  });

  it("counts consecutive days ending today", () => {
    expect(
      computeStreak(["2026-12-19", "2026-12-20", "2026-12-21"], "2026-12-21"),
    ).toBe(3);
  });

  it("counts from yesterday when today is not written yet", () => {
    expect(computeStreak(["2026-12-19", "2026-12-20"], "2026-12-21")).toBe(2);
  });

  it("stops at a gap", () => {
    expect(
      computeStreak(["2026-12-18", "2026-12-20", "2026-12-21"], "2026-12-21"),
    ).toBe(2);
  });

  it("crosses month boundaries", () => {
    expect(computeStreak(["2026-11-29", "2026-11-30", "2026-12-01"], "2026-12-01")).toBe(3);
  });

  it("crosses year boundaries", () => {
    expect(computeStreak(["2025-12-31", "2026-01-01"], "2026-01-01")).toBe(2);
  });

  it("ignores future dates", () => {
    expect(
      computeStreak(["2026-12-21", "2026-12-22", "2026-12-23"], "2026-12-21"),
    ).toBe(1);
  });
});

describe("image paste helpers", () => {
  it("maps image mime types to extensions with a png fallback", () => {
    expect(imageExtForMime("image/png")).toBe("png");
    expect(imageExtForMime("image/jpeg")).toBe("jpeg");
    expect(imageExtForMime("image/webp")).toBe("webp");
    expect(imageExtForMime("image/")).toBe("png");
    expect(imageExtForMime("text/plain")).toBe("plain");
  });

  it("reads a blob as bare base64", async () => {
    const blob = new Blob([new Uint8Array([104, 105])], { type: "image/png" });
    await expect(blobToBase64(blob)).resolves.toBe(btoa("hi"));
  });
});

describe("extractImageRefs", () => {
  it("collects unique relative assets references in order", () => {
    const body = [
      "开头",
      "![](assets/2026-12-21-a.png)",
      "文字",
      "![截图](assets/2026-12-21-b.webp)",
      "![](assets/2026-12-21-a.png)",
      "![](https://example.com/x.png)",
      "![](/abs/path.png)",
    ].join("\n");
    expect(extractImageRefs(body)).toEqual([
      "assets/2026-12-21-a.png",
      "assets/2026-12-21-b.webp",
    ]);
  });

  it("returns an empty list for bodies without images", () => {
    expect(extractImageRefs("只有文字")).toEqual([]);
  });
});
