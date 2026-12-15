import { describe, it, expect } from "vitest";
import { expandToSentence, sentenceContext, markTerms } from "./sentence";

describe("expandToSentence", () => {
  const page =
    "Attention is expensive. Sliding window attention reduces the KV cache size. As a result, memory drops.";

  it("expands a word selection to the full sentence", () => {
    expect(expandToSentence(page, "KV cache")).toBe(
      "Sliding window attention reduces the KV cache size.",
    );
  });

  it("accepts the first sentence of the page", () => {
    expect(expandToSentence(page, "expensive")).toBe("Attention is expensive.");
  });

  it("keeps the last sentence when there is no trailing punctuation terminator", () => {
    expect(expandToSentence("No punctuation here at all", "punctuation")).toBe(
      "No punctuation here at all",
    );
  });

  it("works with Chinese punctuation and collapsed spaces", () => {
    const zh = "注意力计算很贵。滑动窗口注意力减小了 KV 缓存规模。因此显存占用下降。";
    expect(expandToSentence(zh, "KV 缓存")).toBe("滑动窗口注意力减小了 KV 缓存规模。");
  });

  it("returns the selection when it cannot be located", () => {
    expect(expandToSentence(page, "missing words")).toBe("missing words");
  });

  it("caps the sentence length", () => {
    const long = `${"a".repeat(500)}.`;
    expect(expandToSentence(long, "aaa").length).toBe(400);
  });
});


describe("sentenceContext", () => {
  it("returns the paragraph around the sentence: one sentence before and one after", () => {
    const page = "Intro sentence one. The hard sentence sits here. Closing sentence three. Unrelated four.";
    expect(sentenceContext(page, "The hard sentence sits here.")).toBe(
      "Intro sentence one. The hard sentence sits here. Closing sentence three.",
    );
  });

  it("keeps a sentence at the edge of the page usable", () => {
    expect(sentenceContext("Only sentence.", "Only sentence.")).toBe("Only sentence.");
    expect(sentenceContext("First. Last.", "Last.")).toBe("First. Last.");
  });

  it("gives up cleanly when the sentence is not on the page", () => {
    expect(sentenceContext("Some text.", "Something else.")).toBe("");
  });
});

describe("markTerms", () => {
  it("splits the sentence into plain and marked pieces, matching terms case-insensitively", () => {
    const got = markTerms("Sliding window attention reduces the KV cache.", ["KV cache", "sliding window attention"]);
    expect(got).toEqual([
      { text: "Sliding window attention", term: "sliding window attention" },
      { text: " reduces the " },
      { text: "KV cache", term: "KV cache" },
      { text: "." },
    ]);
  });

  it("does not mark a term inside a longer word", () => {
    expect(markTerms("attentive attention attends", ["attention"])).toEqual([
      { text: "attentive " },
      { text: "attention", term: "attention" },
      { text: " attends" },
    ]);
  });

  it("prefers the longer term when two overlap and keeps plain text as one piece", () => {
    expect(markTerms("a b a", ["a", "a b"])).toEqual([
      { text: "a b", term: "a b" },
      { text: " " },
      { text: "a", term: "a" },
    ]);
    expect(markTerms("nothing here", ["term"])).toEqual([{ text: "nothing here" }]);
    expect(markTerms("", ["term"])).toEqual([]);
  });
});
