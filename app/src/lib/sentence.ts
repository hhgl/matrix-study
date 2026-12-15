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

/**
 * The sentence before and the one after `sentence` on the page (the paragraph
 * it sits in), for prompts that need to know what the sentence is *doing*.
 * Returns "" when the sentence cannot be located or has no neighbours.
 */
export function sentenceContext(page: string, sentence: string, maxChars = 700): string {
  const needle = normalizeSpaces(sentence.trim()).text;
  const haystack = normalizeSpaces(page);
  const at = haystack.text.indexOf(needle);
  if (!needle || at < 0) return "";

  let start = at;
  while (start > 0 && !SENTENCE_END.test(haystack.text[start - 1])) start -= 1;
  // The terminator of the selected sentence: its own last character when the
  // sentence was picked with the full stop, otherwise the next one.
  let end = at + needle.length - 1;
  if (end < 0 || !SENTENCE_END.test(haystack.text[end] ?? "")) {
    end = at + needle.length;
    while (end < haystack.text.length && !SENTENCE_END.test(haystack.text[end])) end += 1;
  }

  // One sentence back.
  let before = start;
  if (start > 0) {
    let b = start - 1;
    while (b > 0 && !SENTENCE_END.test(haystack.text[b - 1])) b -= 1;
    before = b;
  }
  // One sentence forward. `end` is the index of the selected sentence's
  // terminator (or the end of the page); the next sentence runs from `end + 1`
  // to the terminator after that.
  let after = end;
  if (end < haystack.text.length) {
    let a = end + 1;
    while (a < haystack.text.length && !SENTENCE_END.test(haystack.text[a])) a += 1;
    after = a < haystack.text.length ? a + 1 : haystack.text.length;
  }

  const rawStart = haystack.map[Math.max(0, before)];
  const rawEnd = after - 1 < haystack.map.length ? haystack.map[after - 1] + 1 : page.length;
  return page
    .slice(rawStart, rawEnd)
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, maxChars);
}
