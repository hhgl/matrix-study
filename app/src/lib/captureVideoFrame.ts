// Capture the current frame of a <video> element as a PNG Blob.
//
// Used by the video pane's "screenshot" button: we draw the current video
// frame onto an offscreen canvas at the video's native (intrinsic) resolution
// and export it as PNG. The caller converts the blob to base64 and queues it
// as a chat attachment, reusing the same pipeline as PDF box-select.
//
// CORS: the video is served over loopback HTTP from a different origin than
// the tauri page, so the media server must send Access-Control-Allow-Origin
// and the <video> must set crossorigin="anonymous", otherwise the canvas is
// tainted and toBlob() throws a SecurityError.
import { scaledDimensions, DEFAULT_MAX_LONG_EDGE } from "./imageScale";

/**
 * Renders the video's current frame to an offscreen canvas and returns a PNG
 * Blob. Frames larger than DEFAULT_MAX_LONG_EDGE on the long side are
 * downscaled (preserving aspect ratio) to keep the upload small. Rejects if no
 * frame has been decoded yet, a 2d context is unavailable, or the canvas export
 * fails (e.g. a tainted cross-origin canvas).
 */
export function captureVideoFrame(
  video: HTMLVideoElement,
  maxLongEdge: number = DEFAULT_MAX_LONG_EDGE,
): Promise<Blob> {
  const vw = video.videoWidth;
  const vh = video.videoHeight;
  if (!vw || !vh) {
    return Promise.reject(
      new Error("captureVideoFrame: video frame not ready (0 dimensions)"),
    );
  }
  const { w, h } = scaledDimensions(vw, vh, maxLongEdge);

  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    return Promise.reject(
      new Error("captureVideoFrame: failed to acquire 2d canvas context"),
    );
  }
  ctx.drawImage(video, 0, 0, w, h);

  return new Promise<Blob>((resolve, reject) => {
    canvas.toBlob((blob) => {
      if (!blob) {
        reject(
          new Error(
            "captureVideoFrame: canvas.toBlob returned null (the video may be cross-origin without CORS)",
          ),
        );
        return;
      }
      resolve(blob);
    }, "image/png");
  });
}
