import { describe, it, expect, vi, beforeEach } from "vitest";
import { captureVideoFrame } from "./captureVideoFrame";

describe("captureVideoFrame", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it("rejects when the video has no decoded frame yet (0 dimensions)", async () => {
    const video = {
      videoWidth: 0,
      videoHeight: 0,
      currentTime: 12,
    } as unknown as HTMLVideoElement;

    await expect(captureVideoFrame(video)).rejects.toThrow(/帧|就绪|dimension/i);
  });

  it("rejects when a 2d context cannot be obtained", async () => {
    const video = {
      videoWidth: 320,
      videoHeight: 240,
      currentTime: 5,
    } as unknown as HTMLVideoElement;

    const getContext = vi.spyOn(
      HTMLCanvasElement.prototype,
      "getContext",
    );
    getContext.mockReturnValue(null);

    await expect(captureVideoFrame(video)).rejects.toThrow(/2d|context/i);
  });

  it("draws the current frame into a canvas at the video's native size and returns a PNG blob", async () => {
    const drawImage = vi.fn();
    const video = {
      videoWidth: 640,
      videoHeight: 360,
      currentTime: 42,
    } as unknown as HTMLVideoElement;

    const created = document.createElement("canvas");
    const createSpy = vi
      .spyOn(document, "createElement")
      .mockReturnValue(created);

    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      drawImage,
    } as unknown as CanvasRenderingContext2D);

    const fakeBlob = new Blob(["png"], { type: "image/png" });
    vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation(
      (cb) => cb(fakeBlob),
    );

    const blob = await captureVideoFrame(video);
    expect(blob).toBe(fakeBlob);
    expect(drawImage).toHaveBeenCalledWith(video, 0, 0, 640, 360);
    expect(createSpy).toHaveBeenCalledWith("canvas");
    // Canvas must be allocated at native video resolution.
    expect(created.width).toBe(640);
    expect(created.height).toBe(360);
  });

  it("downscales frames larger than the long-edge cap before encoding", async () => {
    const drawImage = vi.fn();
    // 2160x1080 is a typical 4K-ish lecture frame; must shrink to 1568x784.
    const video = {
      videoWidth: 2160,
      videoHeight: 1080,
      currentTime: 100,
    } as unknown as HTMLVideoElement;

    const created = document.createElement("canvas");
    vi.spyOn(document, "createElement").mockReturnValue(created);
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      drawImage,
    } as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation(
      (cb) => cb(new Blob(["png"], { type: "image/png" })),
    );

    await captureVideoFrame(video);
    expect(created.width).toBe(1568);
    expect(created.height).toBe(784);
    expect(drawImage).toHaveBeenCalledWith(video, 0, 0, 1568, 784);
  });
});
