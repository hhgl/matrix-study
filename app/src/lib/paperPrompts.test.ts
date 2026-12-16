import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { quotePrompt, askPrompt } from "./paperPrompts";

describe("quotePrompt", () => {
  it("quotes the passage with its page", () => {
    const prompt = quotePrompt("GQA  reduces the\nKV heads.", 1);
    expect(prompt).toContain("p.1");
    expect(prompt.trimEnd().endsWith("「GQA reduces the KV heads.」")).toBe(true);
  });

  it("returns nothing for blank selections", () => {
    expect(quotePrompt("   \n ", 1)).toBe("");
  });

  it("names the page as 当前页 when there is none", () => {
    expect(quotePrompt("Some text.", 0)).toContain("当前页");
  });
});

describe("askPrompt", () => {
  it("puts the typed question after the quoted passage", () => {
    const prompt = askPrompt("We propose X.", 3, "  why is it sparse? ");
    expect(prompt).toBe(`关于这段原文（p.3）：\n「We propose X.」\n\nwhy is it sparse?`);
  });

  it("has nothing to send without a question or a passage", () => {
    expect(askPrompt("We propose X.", 3, "   ")).toBe("");
    expect(askPrompt("  ", 3, "why?")).toBe("");
  });
});

describe("the selection popover in the app", () => {
  const app = readFileSync(join(process.cwd(), "src/App.vue"), "utf8");
  const ask = app.slice(app.indexOf("async function onPdfAsk("), app.indexOf("\n}\n", app.indexOf("async function onPdfAsk(")));

  it("a typed question is sent to the chat with the passage quoted, and filed on the passage in its colour", () => {
    expect(ask).toContain('askPrompt(payload.text, Math.max(1, linkage.pdfPage), payload.question)');
    expect(ask).toMatch(/saveSelectionHighlight\(\s*\{ text: payload\.text, rect: payload\.rect \},\s*"",\s*payload\.question,\s*payload\.color,?\s*\)/);
    expect(ask).toContain("chat.send(prompt)");
    // The answer is filed on the passage it was asked about.
    expect(ask).toContain("highlights.setAnswer(");
  });

  it("the viewer's popover events are wired, and the old button-row ones are gone", () => {
    expect(app).toContain('@ask="onPdfAsk"');
    expect(app).toContain('@reading="onPdfReading"');
    expect(app).toContain('@note="onPdfNote"');
    expect(app).not.toContain("@text-action=");
    expect(app).not.toContain("@highlight=");
    expect(app).toContain('@highlight-open="onHighlightOpen"');
    expect(app).toContain('@color="onHighlightColor"');
  });
});
