import { describe, it, expect } from "vitest";
import { expandToSentence } from "./sentence";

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
