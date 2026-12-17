/**
 * Per-turn feedback (thumbs up / down), persisted in localStorage like the
 * research history binding. Keyed by `${conversationId}/${turnId}` so the same
 * id can never collide across conversations.
 */

export type FeedbackValue = "up" | "down";

export type FeedbackMap = Record<string, FeedbackValue>;

const STORAGE_KEY = "matrixstudy.research-feedback.v1";

export function feedbackKey(conversationId: string, turnId: string): string {
  return `${conversationId}/${turnId}`;
}

export function loadFeedback(storage: Pick<Storage, "getItem" | "setItem"> = localStorage): FeedbackMap {
  let raw: string | null = null;
  try {
    raw = storage.getItem(STORAGE_KEY);
  } catch {
    return {};
  }
  if (!raw) return {};
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const map: FeedbackMap = {};
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      if ((value === "up" || value === "down") && key) map[key] = value;
    }
    return map;
  } catch {
    return {};
  }
}

export function saveFeedback(map: FeedbackMap, storage: Pick<Storage, "getItem" | "setItem"> = localStorage): void {
  try {
    storage.setItem(STORAGE_KEY, JSON.stringify(map));
  } catch {
    // Storage full or unavailable — feedback is best-effort.
  }
}

/** Toggles the value: clicking the active thumb clears it. */
export function toggleFeedback(
  map: FeedbackMap,
  conversationId: string,
  turnId: string,
  value: FeedbackValue,
): FeedbackMap {
  const key = feedbackKey(conversationId, turnId);
  const next: FeedbackMap = { ...map };
  if (next[key] === value) delete next[key];
  else next[key] = value;
  return next;
}
