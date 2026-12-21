// Diary date helpers — all date math is done on **local** calendar days via
// string arithmetic, never on UTC instants, so "today" means what the clock
// in the corner says it means.

export function todayIso(now: Date = new Date()): string {
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, "0");
  const d = String(now.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function monthOf(date: string): string {
  return date.slice(0, 7);
}

export function daysInMonth(year: number, month: number): number {
  // Day 0 of the next month = last day of this month.
  return new Date(year, month, 0).getDate();
}

export function shiftDay(date: string, delta: number): string {
  const [y, m, d] = date.split("-").map(Number);
  const shifted = new Date(y, m - 1, d + delta);
  return todayIso(shifted);
}

export function localMidnightMs(date: string): number {
  const [y, m, d] = date.split("-").map(Number);
  return new Date(y, m - 1, d).getTime();
}

/// Length of the consecutive-days run ending at `today` (or at `yesterday`
/// when today itself is not yet written — the streak survives the morning).
export function computeStreak(dates: string[], today: string): number {
  const have = new Set(dates.filter((d) => d <= today));
  let cursor = have.has(today) ? today : shiftDay(today, -1);
  let streak = 0;
  while (have.has(cursor)) {
    streak += 1;
    cursor = shiftDay(cursor, -1);
  }
  return streak;
}

/// Extension for a clipboard image MIME type ("image/png" -> "png");
/// unknown types map to "png" (the backend whitelists anyway).
export function imageExtForMime(mime: string): string {
  const ext = mime.split("/")[1]?.toLowerCase() ?? "";
  return ext && ext !== "*" ? ext : "png";
}

/// Blob -> bare base64 payload (no data-url prefix), for the IPC call.
export async function blobToBase64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = "";
  const CHUNK = 0x8000; // stay below String.fromCharCode's argument limit
  for (let i = 0; i < bytes.length; i += CHUNK) {
    binary += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  }
  return btoa(binary);
}

/// Image references (`![](assets/…)`) present in a note body, in order,
/// deduplicated. Only relative `assets/` references are collected —
/// remote URLs and other paths are left alone.
export function extractImageRefs(body: string): string[] {
  const refs: string[] = [];
  const pattern = /!\[[^\]]*\]\((assets\/[^)\s]+)\)/g;
  for (const match of body.matchAll(pattern)) {
    const ref = match[1];
    if (!refs.includes(ref)) refs.push(ref);
  }
  return refs;
}
