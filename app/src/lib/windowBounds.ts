import { currentMonitor, getCurrentWindow, LogicalPosition, LogicalSize } from "@tauri-apps/api/window";

/** Persist the main window's bounds so the next launch opens at the same size
 * straight away. Without this every start begins at the 800×600 default from
 * tauri.conf.json and a late resize re-lays-out the whole PDF view — the
 * visible "stutter" when opening the app. Bounds live in localStorage, which
 * the Tauri webview keeps across launches. */

const KEY = "matrixstudy.window-bounds";

interface SavedBounds {
  w: number;
  h: number;
  x?: number;
  y?: number;
}

function load(): SavedBounds | null {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return null;
    const b = JSON.parse(raw) as SavedBounds;
    if (!Number.isFinite(b.w) || !Number.isFinite(b.h) || b.w < 400 || b.h < 300) return null;
    return b;
  } catch {
    return null;
  }
}

async function clampToMonitor(b: SavedBounds): Promise<SavedBounds> {
  try {
    const mon = await currentMonitor();
    if (!mon) return b;
    // Monitor size is physical pixels; the window APIs here use logical ones.
    const scale = mon.scaleFactor || 1;
    const maxW = Math.floor(mon.size.width / scale);
    const maxH = Math.floor(mon.size.height / scale);
    return {
      w: Math.min(b.w, maxW),
      h: Math.min(b.h, maxH),
      x: b.x === undefined ? undefined : Math.min(Math.max(0, b.x), maxW - 240),
      y: b.y === undefined ? undefined : Math.min(Math.max(0, b.y), maxH - 160),
    };
  } catch {
    return b;
  }
}

/** Apply the saved bounds as early as possible, before heavy content mounts. */
export async function restoreWindowBounds(): Promise<void> {
  const saved = load();
  if (!saved) return;
  try {
    const win = getCurrentWindow();
    const b = await clampToMonitor(saved);
    await win.setSize(new LogicalSize(b.w, b.h));
    if (b.x !== undefined && b.y !== undefined) {
      await win.setPosition(new LogicalPosition(b.x, b.y));
    }
  } catch {
    // Window API unavailable (tests, odd webview) — cosmetic feature only.
  }
}

let saveTimer: ReturnType<typeof setTimeout> | null = null;

function scheduleSave(): void {
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(async () => {
    saveTimer = null;
    try {
      const win = getCurrentWindow();
      const scale = await win.scaleFactor();
      const size = await win.outerSize();
      const pos = await win.outerPosition();
      const b: SavedBounds = {
        w: Math.round(size.width / scale),
        h: Math.round(size.height / scale),
        x: Math.round(pos.x / scale),
        y: Math.round(pos.y / scale),
      };
      localStorage.setItem(KEY, JSON.stringify(b));
    } catch {
      // ignore — bounds persistence is best-effort
    }
  }, 700);
}

/** Track window moves/resizes (debounced) so bounds stay current. */
export function trackWindowBounds(): void {
  try {
    const win = getCurrentWindow();
    void win.onResized(() => scheduleSave());
    void win.onMoved(() => scheduleSave());
  } catch {
    // ignore
  }
}
