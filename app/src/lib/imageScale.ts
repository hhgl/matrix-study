// Shared image-size helper for screenshots sent to the vision model. Frames
// larger than `maxLongEdge` on the long side are downscaled (preserving aspect
// ratio) to keep the request body small and within the model's image limits;
// smaller frames are kept at native resolution.

export interface Dimensions {
  w: number;
  h: number;
}

/**
 * Returns the dimensions to use for an image of intrinsic size (w,h), capping
 * the long edge at `maxLongEdge`. Aspect ratio is preserved; dimensions are
 * rounded to whole pixels.
 */
export function scaledDimensions(
  w: number,
  h: number,
  maxLongEdge: number,
): Dimensions {
  const long = Math.max(w, h);
  if (long <= maxLongEdge) return { w, h };
  const scale = maxLongEdge / long;
  return { w: Math.round(w * scale), h: Math.round(h * scale) };
}

/** Default long-edge cap for images attached to chat questions. */
export const DEFAULT_MAX_LONG_EDGE = 1568;
