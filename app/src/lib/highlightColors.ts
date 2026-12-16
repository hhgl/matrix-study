// Highlight colours, shared by the selection popover (the dots) and the page
// (the `hl-*` classes in PdfViewer.vue). The order is the popover's (warm to
// cool); the default is DEFAULT_HIGHLIGHT_COLOR. The backend keeps the same list and turns
// anything else into yellow silently, so a colour must come from here.

export const HIGHLIGHT_COLORS = ["red", "orange", "yellow", "green", "blue", "purple", "pink"] as const;

export type HighlightColor = (typeof HIGHLIGHT_COLORS)[number];

/** What a passage is filed under unless the reader picks another dot. */
export const DEFAULT_HIGHLIGHT_COLOR: HighlightColor = "yellow";

/** The solid dot shown in the popover for each colour. */
export const HIGHLIGHT_SWATCH: Record<HighlightColor, string> = {
  red: "#f26d6d",
  orange: "#f7b267",
  yellow: "#f7d94c",
  green: "#7fd98a",
  blue: "#5b8def",
  purple: "#a870e0",
  pink: "#e57fc1",
};

export function isHighlightColor(value: unknown): value is HighlightColor {
  return typeof value === "string" && (HIGHLIGHT_COLORS as readonly string[]).includes(value);
}

// The colour the reader picked last: the next passage starts in it, the way a
// real highlighter keeps its nib colour between sentences.
let lastColor: HighlightColor = DEFAULT_HIGHLIGHT_COLOR;

export function lastHighlightColor(): HighlightColor {
  return lastColor;
}

/** Only a colour the page can actually paint is remembered. */
export function rememberHighlightColor(color: string): void {
  if (isHighlightColor(color)) lastColor = color;
}

/** For tests: back to the default nib. */
export function resetHighlightColor(): void {
  lastColor = DEFAULT_HIGHLIGHT_COLOR;
}
