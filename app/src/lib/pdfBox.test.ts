import { describe, expect, it } from "vitest";
import { scaleBox } from "./pdfBox";

describe("scaleBox", () => {
  const box = { left: 100, top: 600, width: 240, height: 14 };

  it("leaves a box alone when the scale did not change", () => {
    expect(scaleBox(box, 1.5, 1.5)).toEqual(box);
  });

  it("moves a box to the page pixels of a new scale, so a leader stays on its sentence", () => {
    // the comment rail opened: the column narrowed and the page re-rendered at 80 %
    const moved = scaleBox(box, 1.5, 1.2);
    expect([moved.left, moved.top, moved.width, moved.height]).toEqual([80, 480, 192, 11.2].map((v) => expect.closeTo(v, 9)));
  });

  it("falls back to the measured box when either scale is unknown (startup, tests)", () => {
    expect(scaleBox(box, 0, 1.2)).toEqual(box);
    expect(scaleBox(box, 1.2, 0)).toEqual(box);
  });
});
