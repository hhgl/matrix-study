import { describe, it, expect } from "vitest";
import { createBoxSelectState } from "./PdfViewer.select";

// Pure state-machine tests for the box-select overlay. The Vue component
// delegates pointer event handling to this so we can exercise the transitions
// without a DOM.

describe("box-select state machine", () => {
  it("starts idle", () => {
    const s = createBoxSelectState();
    expect(s.state.value).toEqual({ mode: "idle" });
  });

  it("idle -> dragging on first pointer position", () => {
    const s = createBoxSelectState();
    s.beginDrag(120, 80);
    expect(s.state.value).toEqual({
      mode: "dragging",
      startCssX: 120,
      startCssY: 80,
      endCssX: 120,
      endCssY: 80,
    });
  });

  it("dragging -> updates end on move (in any direction)", () => {
    const s = createBoxSelectState();
    s.beginDrag(100, 100);
    s.updateDrag(250, 60);
    expect(s.state.value).toMatchObject({
      mode: "dragging",
      startCssX: 100,
      startCssY: 100,
      endCssX: 250,
      endCssY: 60,
    });
  });

  it("drag with same start and end produces a pending select", () => {
    const s = createBoxSelectState();
    s.beginDrag(50, 50);
    s.endDrag();
    expect(s.state.value.mode).toBe("pending");
    if (s.state.value.mode === "pending") {
      expect(s.state.value.rect).toEqual({ left: 50, top: 50, width: 0, height: 0 });
    }
  });

  it("drag in any direction yields a normalized rect (positive w/h)", () => {
    const s = createBoxSelectState();
    s.beginDrag(300, 200);
    s.updateDrag(100, 50);
    s.endDrag();
    expect(s.state.value.mode).toBe("pending");
    if (s.state.value.mode === "pending") {
      expect(s.state.value.rect).toEqual({ left: 100, top: 50, width: 200, height: 150 });
    }
  });

  it("confirm moves pending -> confirmed", () => {
    const s = createBoxSelectState();
    s.beginDrag(10, 10);
    s.updateDrag(110, 90);
    s.endDrag();
    s.confirm();
    expect(s.state.value.mode).toBe("confirmed");
    if (s.state.value.mode === "confirmed") {
      expect(s.state.value.rect).toEqual({ left: 10, top: 10, width: 100, height: 80 });
    }
  });

  it("cancel returns to idle", () => {
    const s = createBoxSelectState();
    s.beginDrag(10, 10);
    s.updateDrag(110, 90);
    s.endDrag();
    s.cancel();
    expect(s.state.value).toEqual({ mode: "idle" });
  });

  it("beginDrag while dragging is a no-op", () => {
    const s = createBoxSelectState();
    s.beginDrag(10, 10);
    s.updateDrag(50, 60);
    s.beginDrag(999, 999);
    expect(s.state.value).toMatchObject({
      mode: "dragging",
      startCssX: 10,
      startCssY: 10,
    });
  });

  it("endDrag from idle is a no-op", () => {
    const s = createBoxSelectState();
    s.endDrag();
    expect(s.state.value).toEqual({ mode: "idle" });
  });

  it("confirm from idle is a no-op", () => {
    const s = createBoxSelectState();
    s.confirm();
    expect(s.state.value).toEqual({ mode: "idle" });
  });
});