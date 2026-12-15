import { describe, it, expect } from "vitest";
import { textActionPrompt } from "./paperPrompts";

describe("textActionPrompt", () => {
  it("does not draft anything for 精读 (the answer goes to the margin card, not the chat box)", () => {
    expect(textActionPrompt("reading", "We propose X, in which Y.", 3)).toBe("");
  });

  it("leaves room to keep typing when the user wants to ask a follow-up", () => {
    const prompt = textActionPrompt("ask", "GQA  reduces the\nKV heads.", 1);
    expect(prompt).toContain("p.1");
    expect(prompt.trimEnd().endsWith("「GQA reduces the KV heads.」")).toBe(true);
  });

  it("returns nothing for blank selections", () => {
    expect(textActionPrompt("ask", "   \n ", 1)).toBe("");
  });

  it("names the page as 当前页 when there is none", () => {
    expect(textActionPrompt("ask", "Some text.", 0)).toContain("当前页");
  });
});
