import { describe, expect, it } from "vitest";
import { abstractHead } from "./abstractHead";

describe("abstractHead", () => {
  it("keeps the first two sentences", () => {
    expect(abstractHead("Alpha beta. Gamma delta. Epsilon zeta. Eta theta.")).toBe("Alpha beta. Gamma delta.");
  });
  it("collapses the newlines arXiv puts in abstracts", () => {
    expect(abstractHead("Alpha\n  beta.\nGamma delta. Epsilon.")).toBe("Alpha beta. Gamma delta.");
  });
  it("does not split on decimals or abbreviations that keep a lowercase continuation", () => {
    expect(abstractHead("We reach 3.5 points vs. the baseline and 4.1 elsewhere. Second sentence here. Third.")).toBe(
      "We reach 3.5 points vs. the baseline and 4.1 elsewhere. Second sentence here.",
    );
  });
  it("returns the whole text when it is shorter than the cap", () => {
    expect(abstractHead("Only one sentence.")).toBe("Only one sentence.");
  });
});
