import { describe, it, expect } from "vitest";
import { scaleCropRect } from "./cropFrame";

describe("scaleCropRect", () => {
  it("maps a selection 1:1 when the picture fills the element", () => {
    expect(scaleCropRect({ x: 10, y: 20, w: 100, h: 50 }, 640, 360, 1920, 1080)).toEqual({
      x: 30,
      y: 60,
      w: 300,
      h: 150,
    });
  });

  it("compensates for letterbox bars above and below the picture", () => {
    // Element 800x600, video 16:9 → rendered 800x450, bars of 75px top/bottom.
    // Selecting y=0..75 is pure bar, so the crop starts at the picture's top
    // edge and keeps the full height of the selection.
    expect(scaleCropRect({ x: 0, y: 75, w: 800, h: 450 }, 800, 600, 1600, 900)).toEqual({
      x: 0,
      y: 0,
      w: 1600,
      h: 900,
    });
    // A box that starts inside the top bar is clamped to 0 instead of going
    // negative.
    const clamped = scaleCropRect({ x: 0, y: 0, w: 400, h: 150 }, 800, 600, 1600, 900);
    expect(clamped.y).toBe(0);
    expect(clamped.h).toBeGreaterThan(0);
  });

  it("never returns a zero-sized crop", () => {
    const rect = scaleCropRect({ x: 5, y: 5, w: 1, h: 1 }, 800, 600, 800, 600);
    expect(rect.w).toBeGreaterThanOrEqual(1);
    expect(rect.h).toBeGreaterThanOrEqual(1);
  });

  it("rejects an empty element or an undecoded video", () => {
    expect(() => scaleCropRect({ x: 0, y: 0, w: 10, h: 10 }, 0, 0, 100, 100)).toThrow();
    expect(() => scaleCropRect({ x: 0, y: 0, w: 10, h: 10 }, 100, 100, 0, 0)).toThrow();
  });
});
