import { describe, it, expect } from "vitest";
import {
  cssSelectionToCropRect,
  cssRectFromDrag,
  isMeaningfulRect,
  type Rect,
} from "./pdfCoords";

// A rendered pdf.js page described by three independent scales:
//  - cssWidth/cssHeight: the <canvas> layout size in CSS px
//  - dpr: devicePixelRatio the canvas backing store is multiplied by
//  - viewportScale: the pdf.js viewport scale (PDF points -> CSS px)
// The source canvas backing store is cssWidth*dpr x cssHeight*dpr pixels.
const baseGeom = {
  cssWidth: 800,
  cssHeight: 1100,
  dpr: 2,
  // viewportScale does not affect the crop math: we crop from the already-
  // rendered backing store, whose only relationship to CSS is via dpr.
};

describe("cssSelectionToCropRect", () => {
  it("maps a CSS-pixel selection into backing-store pixel coordinates", () => {
    const sel: Rect = { left: 100, top: 50, width: 200, height: 80 };
    const crop = cssSelectionToCropRect(sel, baseGeom);
    expect(crop).toEqual({ sx: 200, sy: 100, sw: 400, sh: 160 });
  });

  it("is the identity when dpr is 1", () => {
    const sel: Rect = { left: 10, top: 20, width: 30, height: 40 };
    const crop = cssSelectionToCropRect(sel, { ...baseGeom, dpr: 1 });
    expect(crop).toEqual({ sx: 10, sy: 20, sw: 30, sh: 40 });
  });

  it("handles fractional dpr without fractional crop coords", () => {
    const sel: Rect = { left: 33, top: 33, width: 50, height: 50 };
    const crop = cssSelectionToCropRect(sel, { ...baseGeom, dpr: 1.5 });
    // 33 * 1.5 = 49.5 -> round; we just require integer and correct scaling
    expect(crop.sx).toBe(Math.round(33 * 1.5));
    expect(crop.sy).toBe(Math.round(33 * 1.5));
    expect(crop.sw).toBe(Math.round(50 * 1.5));
    expect(crop.sh).toBe(Math.round(50 * 1.5));
  });

  it("clamps the crop to the canvas backing-store bounds", () => {
    // selection starts off the bottom-right corner
    const sel: Rect = { left: 750, top: 1050, width: 200, height: 200 };
    const crop = cssSelectionToCropRect(sel, baseGeom);
    expect(crop.sx + crop.sw).toBeLessThanOrEqual(
      baseGeom.cssWidth * baseGeom.dpr,
    );
    expect(crop.sy + crop.sh).toBeLessThanOrEqual(
      baseGeom.cssHeight * baseGeom.dpr,
    );
    expect(crop.sw).toBeGreaterThan(0);
    expect(crop.sh).toBeGreaterThan(0);
  });

  it("clamps a selection entirely outside the canvas to a zero-area rect", () => {
    const sel: Rect = { left: 5000, top: 5000, width: 10, height: 10 };
    const crop = cssSelectionToCropRect(sel, baseGeom);
    expect(crop.sw).toBe(0);
    expect(crop.sh).toBe(0);
  });
});

describe("cssRectFromDrag", () => {
  it("normalizes a left-to-right, top-to-bottom drag", () => {
    expect(cssRectFromDrag(100, 50, 300, 130)).toEqual({
      left: 100,
      top: 50,
      width: 200,
      height: 80,
    });
  });

  it("normalizes a right-to-left drag (negative width becomes positive)", () => {
    expect(cssRectFromDrag(300, 130, 100, 50)).toEqual({
      left: 100,
      top: 50,
      width: 200,
      height: 80,
    });
  });

  it("normalizes a bottom-to-top drag", () => {
    expect(cssRectFromDrag(10, 200, 110, 20)).toEqual({
      left: 10,
      top: 20,
      width: 100,
      height: 180,
    });
  });

  it("returns a zero-area rect when start equals end", () => {
    expect(cssRectFromDrag(42, 42, 42, 42)).toEqual({
      left: 42,
      top: 42,
      width: 0,
      height: 0,
    });
  });
});

describe("isMeaningfulRect", () => {
  it("rejects a single-click point", () => {
    expect(isMeaningfulRect({ left: 0, top: 0, width: 0, height: 0 })).toBe(false);
  });

  it("rejects a rectangle that's too small on either axis", () => {
    expect(isMeaningfulRect({ left: 0, top: 0, width: 2, height: 50 })).toBe(false);
    expect(isMeaningfulRect({ left: 0, top: 0, width: 50, height: 2 })).toBe(false);
  });

  it("accepts a rectangle that meets the minimum on both axes", () => {
    expect(isMeaningfulRect({ left: 0, top: 0, width: 4, height: 4 })).toBe(true);
    expect(isMeaningfulRect({ left: 0, top: 0, width: 200, height: 80 })).toBe(true);
  });

  it("honors a custom minimum size", () => {
    const rect = { left: 0, top: 0, width: 10, height: 10 };
    expect(isMeaningfulRect(rect, 4)).toBe(true);
    expect(isMeaningfulRect(rect, 20)).toBe(false);
  });
});
