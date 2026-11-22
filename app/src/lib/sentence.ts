// Expand a narrow text selection to the sentence that contains it, so the
// annotation prompt gets enough context.

const SENTENCE_END = /[.!?。！？；;:：]/;
const MAX_SENTENCE_CHARS = 400;

type Normalized = { text: string; map: number[] };

function normalizeSpaces(input: string): Normalized {
  const chars: string[] = [];
  const map: number[] = [];
  let pendingSpace = false;
  for (let i = 0; i < input.length; i += 1) {
    const ch = input[i];
    if (/\s/.test(ch)) {
      pendingSpace = chars.length > 0;
      continue;
    }
    if (pendingSpace) {
      chars.push(" ");
      map.push(i);
      pendingSpace = false;
    }
    chars.push(ch);
    map.push(i);
  }
  return { text: chars.join(""), map };
}

/**
 * Returns the sentence around `selection` inside `page` (single page text).
 * Falls back to the trimmed selection when it cannot be located, so callers
 * always get usable text.
 */
export function expandToSentence(
  page: string,
  selection: string,
  maxChars = MAX_SENTENCE_CHARS,
): string {
  const picked = selection.trim();
  if (!page || picked.length === 0) return picked;

  const haystack = normalizeSpaces(page);
  const needle = normalizeSpaces(picked).text;
  const at = haystack.text.indexOf(needle);
  if (at < 0) return picked.slice(0, maxChars);

  let start = at;
  while (start > 0 && !SENTENCE_END.test(haystack.text[start - 1])) start -= 1;
  let end = at + needle.length;
  while (end < haystack.text.length && !SENTENCE_END.test(haystack.text[end])) end += 1;
  if (end < haystack.text.length) end += 1;

  const rawStart = haystack.map[Math.max(0, start)];
  const rawEnd = end - 1 < haystack.map.length ? haystack.map[end - 1] + 1 : page.length;
  let sentence = page.slice(rawStart, rawEnd).replace(/\s+/g, " ").trim();
  // Skip garbage at the start of a wrapped line: leading punctuation-only fragments.
  sentence = sentence.replace(/^[\s,;:，；：、"'“”‘’)\]]+/, "");
  if (sentence.length > maxChars) sentence = sentence.slice(0, maxChars);
  return sentence || picked;
}
