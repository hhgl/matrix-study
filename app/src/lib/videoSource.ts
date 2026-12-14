/** A directly playable HTTPS video published as part of an online course. */
export function isOnlineVideo(source: string): boolean {
  if (!source.startsWith("https://")) return false;
  try {
    const url = new URL(source);
    return !url.username && !url.password && /\.(mp4|m4v|webm)$/i.test(url.pathname);
  } catch {
    return false;
  }
}
