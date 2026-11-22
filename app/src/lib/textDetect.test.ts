import { describe, it, expect } from "vitest";
import { looksChinese } from "./textDetect";

describe("looksChinese", () => {
  it("treats Chinese sentences as Chinese", () => {
    expect(looksChinese("滑动窗口注意力可以降低计算复杂度")).toBe(true);
  });

  it("treats English passages as English", () => {
    expect(looksChinese("Sliding window attention reduces the cache size")).toBe(false);
  });

  it("treats mixed passages with a little Chinese as English", () => {
    expect(looksChinese("The 注意力 mechanism is core to the transformer architecture")).toBe(false);
  });

  it("does not blow up on empty input", () => {
    expect(looksChinese("")).toBe(false);
  });
});
