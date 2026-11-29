import { describe, expect, it } from "vitest";
import { fitScale } from "./pdfFit";

describe("fitScale", () => {
  it("width mode fills the column, whatever the height", () => {
    // US letter at scale 1 is 612 × 792 pt
    expect(fitScale({ width: 700, height: 500 }, { width: 612, height: 792 }, "width")).toBeCloseTo(676 / 612, 5);
    expect(fitScale({ width: 700, height: 2000 }, { width: 612, height: 792 }, "width")).toBeCloseTo(676 / 612, 5);
  });

  it("page mode shrinks so the whole page is visible at once", () => {
    // a tall page in a short box: the height is the binding constraint
    const scale = fitScale({ width: 1200, height: 500 }, { width: 612, height: 792 }, "page");
    expect(scale).toBeCloseTo(476 / 792, 5);
    expect(scale * 792).toBeLessThanOrEqual(500);
    expect(scale * 612).toBeLessThanOrEqual(1200);
  });

  it("page mode falls back to the width when the column is the narrower constraint", () => {
    const scale = fitScale({ width: 500, height: 2000 }, { width: 612, height: 792 }, "page");
    expect(scale).toBeCloseTo(476 / 612, 5);
  });

  it("never shrinks below 0.5 so the text stays legible", () => {
    expect(fitScale({ width: 100, height: 100 }, { width: 612, height: 792 }, "page")).toBe(0.5);
  });

  it("ignores a box that has not been measured yet", () => {
    expect(fitScale({ width: 0, height: 0 }, { width: 612, height: 792 }, "page")).toBe(1.2);
    expect(fitScale({ width: 800, height: 600 }, { width: 0, height: 0 }, "width")).toBe(1.2);
  });
});
