/** Padding the scroll box leaves around the page (12px on each side). */
export const WRAP_PADDING = 24;

export type PdfFit = "width" | "page";

/**
 * Scale that fits the page into the scroll box:
 * - "width": fill the column and scroll vertically (default for reading)
 * - "page": shrink so the whole page is visible at once, no scrolling
 * Never below 0.5 so a narrow column keeps the text legible.
 */
export function fitScale(
  box: { width: number; height: number },
  page: { width: number; height: number },
  mode: PdfFit,
): number {
  if (!page.width || !page.height || box.width <= WRAP_PADDING) return 1.2;
  const byWidth = (box.width - WRAP_PADDING) / page.width;
  if (mode === "page") {
    const byHeight = (box.height - WRAP_PADDING) / page.height;
    return Math.max(0.5, Math.min(byWidth, byHeight));
  }
  return Math.max(0.5, byWidth);
}
