// Forwards frontend errors to the Rust backend (`log_frontend_error`), which
// prints them to the terminal running `tauri dev`. This lets us diagnose
// WebView runtime failures without opening devtools. Best-effort: if invoke
// itself fails we fall back to console.error.

import { invoke } from "@tauri-apps/api/core";

export function reportError(kind: string, message: string, stack?: string) {
  // eslint-disable-next-line no-console
  console.error(`[frontend:${kind}]`, message, stack ?? "");
  invoke("log_frontend_error", { kind, message, stack: stack ?? null }).catch(
    () => {
      /* backend not available (e.g. pure vitest); already logged above */
    },
  );
}

/** Best-effort progress trace to the terminal. Never throws. */
export function trace(message: string) {
  // eslint-disable-next-line no-console
  console.log(`[trace] ${message}`);
  invoke("log_frontend", {
    kind: "trace",
    message,
    stack: null,
  }).catch(() => {});
}


let installed = false;

/** TEMP diagnosis: wrap ResizeObserver so every resize notification records
 *  its target chain and size; after 9s dump a compact summary via trace().
 *  Finds the ping-pong pair behind "ResizeObserver loop" bursts. */
export function installRoTracer() {
  const OrigRO = window.ResizeObserver;
  type Hit = { t: number; ro: number; el: string; w: number; h: number };
  const hits: Hit[] = [];
  const targets: string[] = [];
  let roId = 0;
  const describe = (el: Element | undefined | null): string => {
    if (!el) return "?";
    const cls = el instanceof Element && el.className ? String(el.className).split(" ").slice(0, 2).join(".") : el.tagName;
    const parent = el.parentElement ? describe(el.parentElement) : "";
    return cls + (parent ? " < " + parent : "");
  };
  const Wrapped = class extends OrigRO {
    constructor(cb: ResizeObserverCallback) {
      const id = ++roId;
      super((entries, obs) => {
        for (const e of entries) {
          if (hits.length < 400) {
            hits.push({
              t: Math.round(performance.now()),
              ro: id,
              el: describe(e.target).slice(0, 90),
              w: Math.round(e.contentRect.width),
              h: Math.round(e.contentRect.height),
            });
          }
        }
        cb(entries, obs);
      });
    }
  };
  // Track observe targets per RO for the summary.
  const origObserve = OrigRO.prototype.observe;
  OrigRO.prototype.observe = function (t: Element) {
    targets.push(describe(t).slice(0, 90));
    return origObserve.call(this, t);
  };
  (window as unknown as { ResizeObserver: typeof ResizeObserver }).ResizeObserver = Wrapped as unknown as typeof ResizeObserver;
  let reported = 0;
  const timer = setInterval(() => {
    if (hits.length === reported) return;
    const fresh = hits.slice(reported);
    reported = hits.length;
    const counts = new Map<string, number>();
    for (const h of fresh) {
      const key = `${h.ro} ${h.el.slice(0, 46)} ${h.w}x${h.h}`;
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    const top = [...counts.entries()].sort((a, b) => b[1] - a[1]).slice(0, 8);
    trace(`RO-TRACE +${fresh.length} ` + top.map(([k, n]) => `[${n}x] ${k}`).join(" | "));
    if (hits.length >= 400) { clearInterval(timer); trace("RO-TRACE cap reached"); }
  }, 4000);
}

/** Installs global window error + unhandledrejection handlers. Idempotent. */
export function installFrontendErrorBridge() {
  if (installed) return;
  installed = true;

  window.addEventListener("error", (e) => {
    const target = e.target as HTMLElement | null;
    // Resource load failures (img/script/video/etc.) fire a separate event.
    if (target && "tagName" in target && target.tagName !== undefined) {
      const url =
        (target as HTMLMediaElement).currentSrc ||
        (target as HTMLElement).getAttribute?.("src") ||
        "";
      reportError(
        "resource",
        `failed to load <${target.tagName.toLowerCase()}> ${url}`,
      );
      return;
    }
    reportError(
      "error",
      e.message ?? String(e.error ?? "unknown error"),
      e.error?.stack,
    );
  });

  window.addEventListener("unhandledrejection", (e) => {
    const reason = e.reason;
    reportError(
      "promise",
      reason instanceof Error ? reason.message : String(reason),
      reason instanceof Error ? reason.stack : undefined,
    );
  });
}
