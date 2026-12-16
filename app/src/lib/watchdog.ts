// A wait that cannot last forever. The backend bounds every model request (120 s
// for a plain completion), so a promise that is still pending well past that is
// not a slow model — its answer is simply never going to arrive (a lost IPC
// reply leaves the webview waiting with nothing on the Rust side). Rather than
// spin forever, the UI gives up and offers a retry.

/** How long the close reading may stay pending: the backend's 120 s deadline plus slack. */
export const READING_WATCHDOG_MS = 150_000;

/**
 * `work`, except that it rejects with `Error(message)` if it has not settled
 * within `ms`. The timer is cleared as soon as `work` settles either way, and a
// late answer after the deadline is ignored (a promise settles only once).
 */
export function withWatchdog<T>(work: Promise<T>, ms: number, message: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(message)), ms);
    work.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (err) => {
        clearTimeout(timer);
        reject(err);
      },
    );
  });
}
