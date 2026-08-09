// Coordinate math for PDF selection -> canvas crop.
//
// pdf.js renders a page into a <canvas>. The canvas's CSS layout size is
// (cssWidth x cssHeight) while its backing store is scaled by `dpr`
// (devicePixelRatio), giving a backing size of (cssWidth*dpr x cssHeight*dpr).
//
// The user drags a selection in CSS pixels. To crop the exact pixels they saw,
// we multiply the selection by dpr and clamp to the backing bounds.
//
// Note: the pdf.js viewport scale is irrelevant here. It already determined how
// PDF points mapped to CSS px at render time; the rendered backing store only
// relates to CSS px through dpr.

export interface Rect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface CropRect {
  sx: number;
  sy: number;
  sw: number;
  sh: number;
}

export interface CanvasGeometry {
  cssWidth: number;
  cssHeight: number;
  dpr: number;
}

export function cssSelectionToCropRect(
  sel: Rect,
  geom: CanvasGeometry,
): CropRect {
  const maxW = geom.cssWidth * geom.dpr;
  const maxH = geom.cssHeight * geom.dpr;

  const sxUnclamped = Math.round(sel.left * geom.dpr);
  const syUnclamped = Math.round(sel.top * geom.dpr);

  const sx = Math.max(0, Math.min(sxUnclamped, maxW));
  const sy = Math.max(0, Math.min(syUnclamped, maxH));

  const right = Math.max(0, Math.min(sxUnclamped + sel.width * geom.dpr, maxW));
  const bottom = Math.max(
    0,
    Math.min(syUnclamped + sel.height * geom.dpr, maxH),
  );

  return {
    sx,
    sy,
    sw: Math.max(0, Math.round(right - sx)),
    sh: Math.max(0, Math.round(bottom - sy)),
  };
}

/**
 * Build a normalized CSS-pixel rectangle from two pointer positions. Dragging
 * in any direction (left-to-right, right-to-left, top-to-bottom, etc.) yields
 * the same positive width and height. Pure function so the UI can call it on
 * every pointermove without coupling to DOM.
 */
export function cssRectFromDrag(
  startX: number,
  startY: number,
  endX: number,
  endY: number,
): Rect {
  return {
    left: Math.min(startX, endX),
    top: Math.min(startY, endY),
    width: Math.abs(endX - startX),
    height: Math.abs(endY - startY),
  };
}

/**
 * True when a CSS-pixel rectangle is at least `minSizeCss` wide AND tall.
 * Used to reject accidental drags from a single click or jitter before the
 * "Confirm selection" action is shown.
 */
export function isMeaningfulRect(
  rect: Rect,
  minSizeCss: number = 4,
): boolean {
  return rect.width >= minSizeCss && rect.height >= minSizeCss;
}
