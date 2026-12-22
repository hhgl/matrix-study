// Generic "paste a screenshot into an input" helpers, so every question
// box can accept image pastes with one line (视频问答区 first; the diary
// editor has its own milkdown pipeline and does not use these).
import type { ChatImage } from "../api";
import { blobToBase64 } from "./diary";

/// Minimal structural view of a ClipboardEvent — keeps the helpers
/// testable without a real DOM clipboard.
export interface PasteEventLike {
  clipboardData: { files: ArrayLike<File> } | null;
  preventDefault(): void;
}

/// The image files inside a paste event; text and other files are ignored
/// so ordinary pastes keep their native behaviour.
export function imageFilesFromPaste(data: PasteEventLike["clipboardData"]): File[] {
  if (!data) return [];
  const files: File[] = [];
  for (let i = 0; i < data.files.length; i += 1) {
    const file = data.files[i];
    if (file.type.startsWith("image/")) files.push(file);
  }
  return files;
}

/// Shared paste handler: when the clipboard carries images, swallows the
/// native paste and hands each one to `add` as a chat image. Returns
/// whether images were handled so callers can skip their own logic.
export async function pasteImagesInto(
  event: PasteEventLike,
  add: (image: ChatImage) => void,
): Promise<boolean> {
  const files = imageFilesFromPaste(event.clipboardData);
  if (files.length === 0) return false;
  event.preventDefault();
  for (const file of files) {
    add({ mediaType: file.type, dataBase64: await blobToBase64(file) });
  }
  return true;
}
