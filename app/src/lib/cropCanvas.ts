// Crop a region from a <canvas> element to a PNG Blob.
//
// The source canvas is the PDF page canvas. Its backing store is sized at
// `cssWidth * dpr`. The caller has already converted the user's CSS-pixel
// selection to a backing-store rectangle via `cssSelectionToCropRect`; this
// module just does the rendering and PNG encoding.
//
// We render into an offscreen canvas at the natural crop size (no extra
// scaling), then call `toBlob('image/png')`. The resulting Blob is opaque to
// this module; the caller converts it to base64 for the LLM payload.

import type { CropRect } from "./pdfCoords";

/**
 * Crop `cropRect` (backing-store pixels) from `source` to a PNG Blob.
 * Rejects with a clear Error if the crop is invalid or exceeds the canvas.
 */
export function cropCanvasToPng(
  source: HTMLCanvasElement,
  cropRect: CropRect,
): Promise<Blob> {
  const validationError = validateCrop(source, cropRect);
  if (validationError) return Promise.reject(validationError);

  const off = document.createElement("canvas");
  off.width = cropRect.sw;
  off.height = cropRect.sh;
  const ctx = off.getContext("2d");
  if (!ctx) {
    return Promise.reject(
      new Error("cropCanvasToPng: failed to acquire 2d context for offscreen canvas"),
    );
  }

  ctx.drawImage(
    source,
    cropRect.sx,
    cropRect.sy,
    cropRect.sw,
    cropRect.sh,
    0,
    0,
    cropRect.sw,
    cropRect.sh,
  );

  return new Promise<Blob>((resolve, reject) => {
    off.toBlob(
      (blob) => {
        if (!blob) {
          reject(new Error("cropCanvasToPng: canvas.toBlob returned null"));
          return;
        }
        resolve(blob);
      },
      "image/png",
    );
  });
}

function validateCrop(
  source: HTMLCanvasElement,
  crop: CropRect,
): Error | null {
  if (
    !Number.isFinite(crop.sx) ||
    !Number.isFinite(crop.sy) ||
    !Number.isFinite(crop.sw) ||
    !Number.isFinite(crop.sh)
  ) {
    return new Error(
      `cropCanvasToPng: invalid crop ${JSON.stringify(crop)} (NaN/Infinity)`,
    );
  }
  if (crop.sw <= 0 || crop.sh <= 0) {
    return new Error(
      `cropCanvasToPng: zero-area crop ${JSON.stringify(crop)}`,
    );
  }
  if (crop.sx < 0 || crop.sy < 0) {
    return new Error(
      `cropCanvasToPng: negative origin ${JSON.stringify(crop)}`,
    );
  }
  if (
    crop.sx + crop.sw > source.width ||
    crop.sy + crop.sh > source.height
  ) {
    return new Error(
      `cropCanvasToPng: crop ${JSON.stringify(crop)} exceeds canvas ${source.width}x${source.height}`,
    );
  }
  return null;
}

/**
 * Convert a PNG Blob to a base64 string (without the `data:image/png;base64,`
 * prefix). The LLM module needs the bare data.
 */
export async function blobToBase64(blob: Blob): Promise<string> {
  const buf = await blob.arrayBuffer();
  let binary = "";
  const bytes = new Uint8Array(buf);
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(
      ...bytes.subarray(i, Math.min(i + chunk, bytes.length)),
    );
  }
  // btoa is available in browsers; in Tauri WebView this is always present.
  return btoa(binary);
}