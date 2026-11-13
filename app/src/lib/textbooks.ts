import type { Index, TextbookInfo } from "./segmentQuery";

/**
 * Volumes a course can show in the middle pane. The primary textbook always
 * comes first; `textbooks` in the package adds extra reading without breaking
 * the single-textbook layout of older courses.
 */
export function textbookList(index: Index | null | undefined): TextbookInfo[] {
  if (!index) return [];
  const extra = (index.textbooks ?? []).filter((book) => book.pdfFile);
  if (extra.length > 0) {
    const primary = index.textbook?.pdfFile ? [index.textbook] : [];
    const seen = new Set(primary.map((book) => book.pdfFile));
    return [...primary, ...extra.filter((book) => !seen.has(book.pdfFile))];
  }
  return index.textbook?.pdfFile ? [index.textbook] : [];
}

/** Short label for a volume picker; falls back to the file name. */
export function textbookLabel(book: TextbookInfo, maxLength = 28): string {
  const raw = book.title?.trim() || book.pdfFile.replace(/\.pdf$/i, "");
  return raw.length > maxLength ? `${raw.slice(0, maxLength - 1)}…` : raw;
}
