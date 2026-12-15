import { describe, it, expect } from "vitest";
import { textActionPrompt } from "./paperPrompts";

describe("textActionPrompt", () => {
  it("does not draft anything for 精读 (the answer goes to the margin card, not the chat box)", () => {
    expect(textActionPrompt("reading", "We propose X, in which Y.", 3)).toBe("");
  });

  const text = "Sliding Window Attention  can be\nwritten as a banded matrix.";

  it("asks for an explanation with the page and the quoted text", () => {
    const prompt = textActionPrompt("explain", text, 2);
    expect(prompt).toContain("p.2");
    expect(prompt).toContain("Sliding Window Attention can be written as a banded matrix.");
    expect(prompt).toContain("解释");
  });

  it("asks for a translation keeping technical terms", () => {
    const prompt = textActionPrompt("translate", text, 3);
    expect(prompt).toContain("翻译");
    expect(prompt).toContain("专业术语保留英文");
    expect(prompt).toContain("p.3");
  });

  it("leaves room to keep typing when the user wants to ask a follow-up", () => {
    const prompt = textActionPrompt("ask", "GQA reduces the KV heads.", 1);
    expect(prompt.trimEnd().endsWith("「GQA reduces the KV heads.」")).toBe(true);
  });

  it("returns nothing for blank selections", () => {
    expect(textActionPrompt("explain", "   \n ", 1)).toBe("");
  });
});
