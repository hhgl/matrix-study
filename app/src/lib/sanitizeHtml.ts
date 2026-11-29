// Strips anything from an HTML document that could style or script the *whole*
// app. A 3GPP spec is pandoc output with an embedded <style> whose rules target
// `html`/`body` (`max-width: 36em; padding: 50px`); once bound with v-html
// those rules apply to our real page, not just the article, and collapse the
// entire UI into a narrow centred column. Only the body's markup may survive.
//
// Tag names must be followed by whitespace, ">" or "/": `<header` is a
// different element from `<head`, and treating it as one swallowed every spec.
const NAME_END = "(?=[\\s>/])";

function cutBlock(src: string, open: string, close: string): string {
  const re = new RegExp(`${open}${NAME_END}[\\s\\S]*?(?:${close}|$)`, "gi");
  return src.replace(re, "");
}

export function stripDocumentChrome(html: string): string {
  let out = cutBlock(html, "<head", "</head>");
  out = cutBlock(out, "<style", "</style>");
  out = out
    .replace(/<!--[\s\S]*?-->/g, "")
    // single tags: link, meta, iframes, scripts, the document wrappers, doctype
    .replace(/<(?:link|meta|iframe|script)\b[^>]*>?/gi, "")
    .replace(/<\/?(?:html|body)\b[^>]*>/gi, "")
    .replace(/<!doctype[^>]*>/gi, "");
  return out.trim();
}
