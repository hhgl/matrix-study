import { describe, expect, it } from "vitest";
import { stripDocumentChrome } from "./sanitizeHtml";

describe("stripDocumentChrome", () => {
  it("drops pandoc's embedded stylesheet so it cannot restyle the whole app", () => {
    const raw =
      '<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>x</title>' +
      "<style>html{background:#fff}body{margin:0 auto;max-width:36em;padding:50px}</style>" +
      '</head><body><h1 id="scope">1 Scope</h1><p>Body <b>text</b>.</p>' +
      "<STYLE>body{color:red}</STYLE><p>More</p></body></html>";
    const out = stripDocumentChrome(raw);
    expect(out).not.toMatch(/<style/i);
    expect(out).not.toContain("max-width:36em");
    expect(out).not.toMatch(/<(?:head|html|body|meta|link)\b/i);
    expect(out).not.toMatch(/<!doctype/i);
    expect(out).toContain('<h1 id="scope">1 Scope</h1>');
    expect(out).toBe('<h1 id="scope">1 Scope</h1><p>Body <b>text</b>.</p><p>More</p>');
  });

  it("does not mistake <header> for <head> and swallow the whole document", () => {
    // pandoc's title block is a <header> element; a prefix match on "<head"
    // used to delete everything from there to the end of the file.
    const raw =
      '<header id="title-block-header"><h1 class="title">TS 38.331</h1></header>' +
      '<p>Technical Specification</p><h1 id="scope">1 Scope</h1><p>Body</p>';
    expect(stripDocumentChrome(raw)).toBe(raw);
  });

  it("keeps the document's own markup (tables, ids, inline styles)", () => {
    const raw =
      '<p style="text-align:center">x</p><table id="t"><tr><td>1</td></tr></table>';
    expect(stripDocumentChrome(raw)).toBe(raw);
  });

  it("an unterminated style swallows the rest instead of leaking it", () => {
    expect(stripDocumentChrome("<p>a</p><style>body{}")).toBe("<p>a</p>");
  });
});
