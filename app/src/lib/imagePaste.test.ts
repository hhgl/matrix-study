// Generic paste-to-image helpers. Any input box that wants "paste a
// screenshot to attach it" reuses these instead of rolling its own
// clipboard sniffing (视频问答区 first, more later).
import { describe, it, expect, vi } from "vitest";
import { imageFilesFromPaste, pasteImagesInto } from "./imagePaste";

function imageFile(name: string, type: string, body = "abc"): File {
  return new File([body], name, { type });
}

function fakeEvent(files: File[] | null): {
  clipboardData: { files: File[] } | null;
  preventDefault: () => void;
} {
  return {
    clipboardData: files === null ? null : { files },
    // vi.fn() keeps call bookkeeping for the assertions below.
    preventDefault: vi.fn() as unknown as () => void,
  };
}

describe("imageFilesFromPaste", () => {
  it("keeps only image files from the clipboard", () => {
    const files = [
      imageFile("shot.png", "image/png"),
      imageFile("notes.txt", "text/plain"),
      imageFile("photo.jpg", "image/jpeg"),
    ];
    expect(imageFilesFromPaste(fakeEvent(files).clipboardData)).toEqual([
      files[0],
      files[2],
    ]);
  });

  it("returns an empty list for text-only or missing clipboard data", () => {
    expect(imageFilesFromPaste(null)).toEqual([]);
    expect(imageFilesFromPaste(fakeEvent([imageFile("a.txt", "text/plain")]).clipboardData)).toEqual(
      [],
    );
  });
});

describe("pasteImagesInto", () => {
  it("prevents default and converts every image file to a chat image", async () => {
    const event = fakeEvent([imageFile("shot.png", "image/png", "abc")]);
    const added: Array<{ mediaType: string; dataBase64: string }> = [];
    const handled = await pasteImagesInto(event, (img) => added.push(img));
    expect(handled).toBe(true);
    expect(event.preventDefault).toHaveBeenCalled();
    expect(added).toEqual([{ mediaType: "image/png", dataBase64: btoa("abc") }]);
  });

  it("leaves text pastes untouched", async () => {
    const event = fakeEvent([imageFile("a.txt", "text/plain")]);
    const added: unknown[] = [];
    expect(await pasteImagesInto(event, (img) => added.push(img))).toBe(false);
    expect(event.preventDefault).not.toHaveBeenCalled();
    expect(added).toEqual([]);
  });

  it("returns false when there is no clipboard data at all", async () => {
    const event = fakeEvent(null);
    expect(await pasteImagesInto(event, () => {})).toBe(false);
    expect(event.preventDefault).not.toHaveBeenCalled();
  });
});
