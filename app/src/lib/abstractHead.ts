/**
 * The first sentences of an abstract — what a card's two-line clamp actually
 * shows. The listing translates only this much (measured 0.4s vs 1.3s per
 * abstract on glm-5.3-Flash); the preview pane asks for the whole paragraph
 * once the paper is picked.
 */
export const CARD_SENTENCES = 2;

/** Splits on sentence ends followed by a capital/digit/opening parenthesis. */
export function abstractHead(text: string, sentences = CARD_SENTENCES): string {
  const parts = text.replace(/\s+/g, " ").split(/(?<=[.!?])\s+(?=[A-Z(\d])/);
  return parts.slice(0, sentences).join(" ");
}
