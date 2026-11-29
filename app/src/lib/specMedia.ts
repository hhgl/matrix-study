import { resolveAsset } from "../api";

/**
 * pandoc keeps a spec's pictures at `media/<name>` relative to spec.html;
 * inside a v-html that would resolve against the webview's origin, so every
 * relative `<img>` is pointed at the extracted file (under the course's
 * `data/` folder) through the asset protocol instead. Absolute and data URLs
 * are left alone; a picture that cannot be resolved keeps its original
 * reference so the rest of the document is unaffected.
 */
export async function resolveSpecMedia(html: string): Promise<string> {
  const srcs = new Set<string>();
  for (const m of html.matchAll(/<img\b[^>]*?\bsrc="([^"]+)"/g)) {
    const src = m[1];
    if (/^(?:https?:|data:|asset:|\/\/)/i.test(src)) continue;
    srcs.add(src);
  }
  let out = html;
  for (const src of srcs) {
    try {
      const url = await resolveAsset("spec-media", `data/${src}`);
      out = out.split(`src="${src}"`).join(`src="${url}"`);
    } catch {
      // leave the (broken) reference; the alt text still explains it
    }
  }
  return out;
}
