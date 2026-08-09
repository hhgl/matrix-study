import { describe, it, expect } from "vitest";
import { scaledDimensions } from "./imageScale";

// Vision models (and the Anthropic-compatible image API) work best with images
// no larger than ~1568px on the long edge; larger frames waste tokens/bandwidth
// and can stall the gateway. A 2160x1080 video frame must be downscaled.

describe("scaledDimensions", () => {
  it("returns the original size when within the limit", () => {
    expect(scaledDimensions(800, 600, 1568)).toEqual({ w: 800, h: 600 });
  });

  it("scales down a landscape frame that exceeds the long edge", () => {
    expect(scaledDimensions(2160, 1080, 1568)).toEqual({ w: 1568, h: 784 });
  });

  it("scales down a portrait frame that exceeds the long edge", () => {
    expect(scaledDimensions(1080, 2160, 1568)).toEqual({ w: 784, h: 1568 });
  });

  it("rounds to whole pixels", () => {
    const d = scaledDimensions(1000, 333, 777);
    expect(Number.isInteger(d.w)).toBe(true);
    expect(Number.isInteger(d.h)).toBe(true);
    // aspect ratio preserved approximately
    expect(d.w / d.h).toBeCloseTo(1000 / 333, 1);
  });
});
