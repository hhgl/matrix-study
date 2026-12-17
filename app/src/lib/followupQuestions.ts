/**
 * Follow-up questions suggested by the model at the end of a paper
 * close-reading answer. The paper persona is instructed to append a strict
 * block:
 *
 *   【推荐问题】
 *   1. 问题一
 *   2. 问题二
 *   3. 问题三
 *
 * The block is stripped from the rendered bubble body and the questions are
 * rendered as clickable chips instead. Anything that does not carry the
 * marker renders unchanged.
 */
export function splitFollowups(text: string): { body: string; questions: string[] } {
  const marker = "【推荐问题】";
  const idx = text.lastIndexOf(marker);
  if (idx === -1) return { body: text, questions: [] };
  const body = text.slice(0, idx).trimEnd();
  const questions = text
    .slice(idx + marker.length)
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) =>
      line
        .replace(/^\d+\s*[.、)．]\s*/, "")
        .replace(/^[-*•·]\s*/, "")
        .trim(),
    )
    .filter(Boolean)
    .slice(0, 3);
  return { body, questions };
}
