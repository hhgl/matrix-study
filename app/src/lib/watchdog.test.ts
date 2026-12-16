import { describe, it, expect, vi, afterEach } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const root = process.cwd();
import { withWatchdog, READING_WATCHDOG_MS } from "./watchdog";

afterEach(() => vi.useRealTimers());

describe("withWatchdog", () => {
  it("passes the result through and clears the timer when the work finishes in time", async () => {
    vi.useFakeTimers();
    const value = await withWatchdog(Promise.resolve({ ok: 1 }), 1_000, "太慢");
    expect(value).toEqual({ ok: 1 });
    expect(vi.getTimerCount()).toBe(0);
  });

  it("rejects with the work's own error when the work fails", async () => {
    vi.useFakeTimers();
    const failure = new Error("HTTP 500");
    await expect(withWatchdog(Promise.reject(failure), 1_000, "太慢")).rejects.toBe(failure);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("rejects with the given message when the deadline passes first", async () => {
    vi.useFakeTimers();
    let settle: (v: number) => void = () => {};
    const never = new Promise<number>((resolve) => { settle = resolve; });
    const guarded = withWatchdog(never, 1_000, "太慢");
    const outcome = guarded.then(() => "resolved", (err: Error) => err.message);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(await outcome).toBe("太慢");
    // A late answer changes nothing: the promise is already settled.
    settle(7);
    await Promise.resolve();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("close reading never spins forever", () => {
  it("the waiting state can be cancelled from the panel", () => {
    const panel = readFileSync(join(root, "src/components/ReadingPanel.vue"), "utf8");
    const loading = panel.slice(panel.indexOf('data-role="reading-loading"'), panel.indexOf('data-role="reading-error"'));
    expect(loading).toContain('data-action="cancel-reading"');
    expect(panel).toMatch(/emit\(['"]cancel['"]\)/);
  });

  it("App.vue waits for the reading under a watchdog and wires cancel", () => {
    const app = readFileSync(join(root, "src/App.vue"), "utf8");
    expect(app).toContain("withWatchdog(");
    expect(app).toContain("READING_WATCHDOG_MS");
    expect(app).toMatch(/@cancel="closeSelectionReading"/);
    // Above the backend's own request deadline (120 s), so a slow model is never cut short.
    expect(READING_WATCHDOG_MS).toBeGreaterThan(120_000);
  });
});
