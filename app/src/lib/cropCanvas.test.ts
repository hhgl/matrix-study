import { describe, it, expect, vi, beforeEach } from "vitest";
import { cropCanvasToPng, blobToBase64 } from "./cropCanvas";
import type { CropRect } from "./pdfCoords";

// happy-dom does not implement canvas 2d, so we install a minimal factory on
// `document.createElement('canvas')` for the duration of these tests. The
// factory records drawImage calls and returns a fake Blob from toBlob.

interface OffscreenCanvasStub extends HTMLCanvasElement {
  _drawImageArgs: unknown[] | null;
  _toBlobArgs: unknown[] | null;
}

function makeOffscreenCanvas(): OffscreenCanvasStub {
  // Construct a plain canvas-like object without going through document.createElement
  // so that we don't recurse into the spy installed by makeOffscreenFactory.
  const ctx = {
    drawImage: vi.fn(),
    getImageData: vi.fn(),
  };
  const canvas = {
    width: 0,
    height: 0,
    _drawImageArgs: null as unknown[] | null,
    _toBlobArgs: null as unknown[] | null,
    getContext: vi.fn((kind: string) => (kind === "2d" ? ctx : null)),
  } as unknown as OffscreenCanvasStub;
  canvas.toBlob = function (
    cb: BlobCallback | null,
    mime?: string,
    _quality?: unknown,
  ) {
    canvas._toBlobArgs = [cb, mime];
    if (cb) cb(new Blob([new Uint8Array([1, 2, 3])], { type: "image/png" }));
  };
  return canvas;
}

function makeOffscreenFactory() {
  const created: OffscreenCanvasStub[] = [];
  const original = document.createElement.bind(document);
  vi.spyOn(document, "createElement").mockImplementation(((tag: string) => {
    if (tag === "canvas") {
      const fresh = makeOffscreenCanvas();
      created.push(fresh);
      return fresh as unknown as HTMLElement;
    }
    return original(tag);
  }) as typeof document.createElement);
  return { created };
}

function makeSourceCanvas(
  backingWidth: number,
  backingHeight: number,
): HTMLCanvasElement {
  const canvas = {
    width: backingWidth,
    height: backingHeight,
    getContext: vi.fn(),
  } as unknown as HTMLCanvasElement;
  const ctx = {
    drawImage: vi.fn(),
    getImageData: vi.fn(),
  };
  canvas.getContext = ((kind: string) =>
    kind === "2d" ? ctx : null) as HTMLCanvasElement["getContext"];
  return canvas;
}

beforeEach(() => {
  vi.restoreAllMocks();
});

describe("cropCanvasToPng", () => {
  it("rejects zero-area crops", async () => {
    const source = makeSourceCanvas(800, 1100);
    const crop: CropRect = { sx: 100, sy: 100, sw: 0, sh: 50 };
    await expect(cropCanvasToPng(source, crop)).rejects.toThrowError(/zero-area/i);
  });

  it("rejects negative dimensions", async () => {
    const source = makeSourceCanvas(800, 1100);
    const crop: CropRect = { sx: 100, sy: 100, sw: -5, sh: 50 };
    await expect(cropCanvasToPng(source, crop)).rejects.toThrowError(/zero-area/i);
  });

  it("rejects crops that exceed the canvas backing store", async () => {
    const source = makeSourceCanvas(100, 1100);
    const crop: CropRect = { sx: 0, sy: 0, sw: 200, sh: 50 };
    await expect(cropCanvasToPng(source, crop)).rejects.toThrowError(/exceeds/i);
  });

  it("creates an offscreen canvas, draws the source region, and returns a Blob", async () => {
    const source = makeSourceCanvas(800, 1100);
    const crop: CropRect = { sx: 200, sy: 100, sw: 400, sh: 160 };
    const { created } = makeOffscreenFactory();

    const blob = await cropCanvasToPng(source, crop);

    expect(blob).toBeInstanceOf(Blob);
    expect(blob.type).toBe("image/png");
    expect(created.length).toBeGreaterThanOrEqual(1);
    const off = created[0];
    expect(off.width).toBe(400);
    expect(off.height).toBe(160);
    expect(off._toBlobArgs?.[1]).toBe("image/png");
  });

  it("uses drawImage with the (sx, sy, sw, sh, dx, dy, dw, dh) 9-arg form", async () => {
    const source = makeSourceCanvas(800, 1100);
    const crop: CropRect = { sx: 200, sy: 100, sw: 400, sh: 160 };
    const { created } = makeOffscreenFactory();

    await cropCanvasToPng(source, crop);

    const offCtx = created[0].getContext("2d") as unknown as {
      drawImage: ReturnType<typeof vi.fn>;
    };
    expect(offCtx.drawImage).toHaveBeenCalledTimes(1);
    const args = offCtx.drawImage.mock.calls[0];
    expect(args[1]).toBe(200);
    expect(args[2]).toBe(100);
    expect(args[3]).toBe(400);
    expect(args[4]).toBe(160);
    expect(args[5]).toBe(0);
    expect(args[6]).toBe(0);
    expect(args[7]).toBe(400);
    expect(args[8]).toBe(160);
  });
});

describe("blobToBase64", () => {
  it("encodes a Blob to base64", async () => {
    const data = new Uint8Array([72, 101, 108, 108, 111]); // "Hello"
    const blob = new Blob([data]);
    const b64 = await blobToBase64(blob);
    expect(b64).toBe(btoa("Hello"));
  });

  it("returns an empty string for an empty Blob", async () => {
    const blob = new Blob([]);
    const b64 = await blobToBase64(blob);
    expect(b64).toBe("");
  });
});