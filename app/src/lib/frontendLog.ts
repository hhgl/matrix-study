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
