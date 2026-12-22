import { describe, expect, it } from "vitest";
import { mainPaneHidden } from "./mainPaneHidden";

describe("mainPaneHidden", () => {
  it("hides the pane for topics, research and diary", () => {
    expect(mainPaneHidden("topics")).toBe(true);
    expect(mainPaneHidden("research")).toBe(true);
    expect(mainPaneHidden("diary")).toBe(true);
  });

  it("keeps the pane visible for reader and papers", () => {
    expect(mainPaneHidden("reader")).toBe(false);
    expect(mainPaneHidden("papers")).toBe(false);
  });
});
