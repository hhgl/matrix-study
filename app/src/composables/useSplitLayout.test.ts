import { describe, it, expect } from "vitest";
import { useSplitLayout } from "./useSplitLayout";

// Container width used by the layout tests: leaves room for the two 6px
// vertical dividers (12px total) between left/center/right.
const W = 1200;
const DIVIDERS = 12;

describe("useSplitLayout", () => {
  it("starts with sensible default sizes and nothing collapsed", () => {
    const s = useSplitLayout();
    expect(s.paneDragging.value).toBe(false);
    s.setContainerSize(W, 600);
    expect(s.leftWidth.value).toBe(280);
    expect(s.rightWidth.value).toBe(480);
    // Center is the flexible remainder: W - left - right - dividers.
    expect(s.centerWidth.value).toBe(W - 280 - 480 - DIVIDERS);
    expect(s.bottomHeight.value).toBe(240);
    expect(s.leftCollapsed.value).toBe(false);
    expect(s.centerCollapsed.value).toBe(false);
    expect(s.rightCollapsed.value).toBe(false);
    expect(s.bottomCollapsed.value).toBe(false);
  });

  it("derives the center width from the measured container", () => {
    const s = useSplitLayout();
    s.setContainerSize(1000, 600);
    expect(s.centerWidth.value).toBe(1000 - 280 - 480 - DIVIDERS);
    s.setContainerSize(1600, 600);
    expect(s.centerWidth.value).toBe(1600 - 280 - 480 - DIVIDERS);
  });

  it("peels side panes off when the window shrinks and gives them back when it grows", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    s.dragLeftBoundary(40); // the user widened the tree to 320
    expect(s.leftWidth.value).toBe(320);

    // Shrunk to 500: the right pane gives up width first (480 -> 168), the
    // tree keeps its 320 and nothing overflows.
    s.setContainerSize(500, 600);
    expect(s.leftWidth.value).toBe(320);
    expect(s.rightWidth.value).toBe(500 - 320 - DIVIDERS);
    expect(s.centerWidth.value).toBe(0);

    // Shrunk further than the tree alone: right is gone, left is peeled too.
    s.setContainerSize(300, 600);
    expect(s.rightWidth.value).toBe(0);
    expect(s.leftWidth.value).toBe(300 - DIVIDERS);

    // Back to the original size: the user's widths come back.
    s.setContainerSize(W, 600);
    expect(s.leftWidth.value).toBe(320);
    expect(s.rightWidth.value).toBe(480);
    expect(s.centerWidth.value).toBe(W - 320 - 480 - DIVIDERS);
  });

  it("a pane the user collapsed by dragging stays collapsed across resizes", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    s.dragRightBoundary(480); // right -> 0 on purpose
    expect(s.rightCollapsed.value).toBe(true);
    s.setContainerSize(700, 600);
    s.setContainerSize(W, 600);
    expect(s.rightWidth.value).toBe(0);
    expect(s.leftWidth.value).toBe(280);
  });

  it("drags the left boundary: right grows left, shrinks center", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    const before = s.centerWidth.value;
    s.dragLeftBoundary(40);
    expect(s.leftWidth.value).toBe(320);
    expect(s.centerWidth.value).toBe(before - 40);
  });

  it("drags the right boundary: right grows center, shrinks right", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    const before = s.centerWidth.value;
    s.dragRightBoundary(40);
    expect(s.rightWidth.value).toBe(440);
    expect(s.centerWidth.value).toBe(before + 40);
  });

  it("never drives a pane negative when dragging past a boundary", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    // Drag the left boundary far left: left can only reach 0, center absorbs.
    s.dragLeftBoundary(-9999);
    expect(s.leftWidth.value).toBe(0);
    expect(s.leftCollapsed.value).toBe(true);
    expect(s.centerWidth.value).toBeGreaterThan(0);
  });

  it("can collapse the center (PDF) pane to zero by dragging", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    // Drag the left boundary all the way right: left absorbs all of center.
    s.dragLeftBoundary(s.centerWidth.value);
    expect(s.centerWidth.value).toBe(0);
    expect(s.centerCollapsed.value).toBe(true);
    // Left + right + dividers now fill the whole container.
    expect(s.leftWidth.value + s.rightWidth.value + DIVIDERS).toBe(W);
  });

  it("can collapse the right pane to zero by dragging", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    s.dragRightBoundary(s.rightWidth.value);
    expect(s.rightWidth.value).toBe(0);
    expect(s.rightCollapsed.value).toBe(true);
  });

  it("restore('center') reopens the PDF and resets both side panes", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    s.dragLeftBoundary(s.centerWidth.value); // collapse center
    expect(s.centerCollapsed.value).toBe(true);
    s.restore("center");
    expect(s.centerCollapsed.value).toBe(false);
    expect(s.leftWidth.value).toBe(280);
    expect(s.rightWidth.value).toBe(480);
    expect(s.centerWidth.value).toBe(W - 280 - 480 - DIVIDERS);
  });

  it("restore('left') / restore('right') reset that side and reflow center", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    s.dragLeftBoundary(-9999); // collapse left
    expect(s.leftCollapsed.value).toBe(true);
    s.restore("left");
    expect(s.leftWidth.value).toBe(280);
    expect(s.centerCollapsed.value).toBe(false);
  });

  it("toggle collapses and reopens a pane", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    s.toggle("left");
    expect(s.leftCollapsed.value).toBe(true);
    s.toggle("left");
    expect(s.leftWidth.value).toBe(280);
    s.toggle("center");
    expect(s.centerCollapsed.value).toBe(true);
    s.toggle("center");
    expect(s.centerCollapsed.value).toBe(false);
  });

  it("clamps the bottom pane to leave room for the panes above", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    s.dragBottom(-9999, 600); // drag up hard -> grow bottom
    // workspace (600) - TOP_MIN (120) - horizontal divider (6) = 474
    expect(s.bottomHeight.value).toBe(600 - 120 - 6);
    s.dragBottom(9999, 600); // drag down hard -> collapse
    expect(s.bottomHeight.value).toBe(0);
    expect(s.bottomCollapsed.value).toBe(true);
  });

  it("does not self-clamp the chat pane when dragged upward repeatedly", () => {
    // Regression: when containerHeight tracked the three-pane row, growing the
    // chat pane shrank the top row, which shrank the allowed max, which
    // re-clamped the chat pane mid-drag. Workspace is now fixed and the bug
    // goes away: the final bottom height matches the workspace budget.
    const s = useSplitLayout();
    s.setContainerSize(W, 700); // workspace height = 700
    // Many small upward drags (simulates a real pointer drag with re-anchoring).
    for (let i = 0; i < 50; i++) s.dragBottom(-10, 700);
    expect(s.bottomHeight.value).toBe(700 - 120 - 6);
    expect(s.bottomHeight.value).toBeGreaterThan(500);
  });

  it("applyDelta dispatches to the right boundary for Divider.vue", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    s.applyDelta("left", 10, 0);
    expect(s.leftWidth.value).toBe(290);
    s.applyDelta("right", 10, 0);
    expect(s.rightWidth.value).toBe(470);
    s.applyDelta("bottom", -10, 600);
    expect(s.bottomHeight.value).toBe(250);
  });

  it("shrinks a side pane if the container becomes narrower than both sides", () => {
    const s = useSplitLayout();
    s.setContainerSize(W, 600);
    // Shrink to 400px wide: left (280) + right (480) can't both fit.
    s.setContainerSize(400, 600);
    expect(s.centerWidth.value).toBe(0);
    expect(s.leftWidth.value + s.rightWidth.value + DIVIDERS).toBeLessThanOrEqual(400);
  });
});
