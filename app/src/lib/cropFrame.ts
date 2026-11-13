// Capture a sub-rectangle of the current video frame.
//
// The "框选板书" button lets the user drag a box over the picture so only the
// blackboard/slide area is sent to the vision model (classroom walls, the
// teacher and desks only add noise). The <video> element is stretched to its
// container with `object-fit: contain`, so the displayed picture is usually
// smaller than the element box and centred inside it — the mapping below has to
// account for that letterboxing.

import { scaledDimensions, DEFAULT_MAX_LONG_EDGE } from "./imageScale";

export interface CropRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

/**
 * Maps a selection measured in *element* pixels onto the video's intrinsic
 * pixel grid, compensating for the letterbox bars added by
 * `object-fit: contain`.
 */
export function scaleCropRect(
  rect: CropRect,
  boxWidth: number,
  boxHeight: number,
  videoWidth: number,
  videoHeight: number,
): CropRect {
  if (boxWidth <= 0 || boxHeight <= 0) {
    throw new Error("scaleCropRect: element has no size");
  }
  if (videoWidth <= 0 || videoHeight <= 0) {
    throw new Error("scaleCropRect: video has no intrinsic size");
  }
  const scale = Math.min(boxWidth / videoWidth, boxHeight / videoHeight);
  const offsetX = (boxWidth - videoWidth * scale) / 2;
  const offsetY = (boxHeight - videoHeight * scale) / 2;

  const left = clamp((rect.x - offsetX) / scale, 0, videoWidth);
  const top = clamp((rect.y - offsetY) / scale, 0, videoHeight);
  const right = clamp((rect.x + rect.w - offsetX) / scale, 0, videoWidth);
  const bottom = clamp((rect.y + rect.h - offsetY) / scale, 0, videoHeight);

  return {
    x: Math.round(left),
    y: Math.round(top),
    w: Math.max(1, Math.round(right - left)),
    h: Math.max(1, Math.round(bottom - top)),
  };
}

/**
 * Renders the selected region of the current frame to a PNG blob. The crop is
 * exported at the video's native resolution (clamped by `maxLongEdge`) so small
 * formulas stay legible.
 */
export function cropVideoFrame(
  video: HTMLVideoElement,
  rect: CropRect,
  maxLongEdge: number = DEFAULT_MAX_LONG_EDGE,
): Promise<Blob> {
  const source = scaleCropRect(
    rect,
    video.clientWidth,
    video.clientHeight,
    video.videoWidth,
    video.videoHeight,
  );
  const { w, h } = scaledDimensions(source.w, source.h, maxLongEdge);

  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    return Promise.reject(
      new Error("cropVideoFrame: failed to acquire 2d canvas context"),
    );
  }
  ctx.drawImage(video, source.x, source.y, source.w, source.h, 0, 0, w, h);

  return new Promise<Blob>((resolve, reject) => {
    canvas.toBlob((blob) => {
      if (!blob) {
        reject(
          new Error(
            "cropVideoFrame: canvas.toBlob returned null (the video may be cross-origin without CORS)",
          ),
        );
        return;
      }
      resolve(blob);
    }, "image/png");
  });
}
