import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount } from "@vue/test-utils";
import { setActivePinia, createPinia } from "pinia";
import Divider from "./Divider.vue";
import { useSplitLayout } from "../composables/useSplitLayout";

let pinia: ReturnType<typeof createPinia>;

beforeEach(() => {
  pinia = createPinia();
  setActivePinia(pinia);
});

function makeDivider(
  pane: "left" | "center" | "right" | "bottom",
) {
  const layout = useSplitLayout();
  // Generous container so restore isn't clamped.
  layout.setContainerSize(2000, 800);
  const wrapper = mount(Divider, {
    props: { pane, layout, containerSize: 2000 },
  });
  return { wrapper, layout };
}

describe("Divider", () => {
  it("renders a draggable handle", () => {
    const { wrapper } = makeDivider("left");
    expect(wrapper.find("[data-role='handle']").exists()).toBe(true);
  });

  it("exposes a restore control when the pane is collapsed", async () => {
    const { wrapper, layout } = makeDivider("left");
    // Initially not collapsed -> no restore button.
    expect(wrapper.find("[data-role='restore']").exists()).toBe(false);

    layout.dragLeftBoundary(-9999); // collapse left to 0
    await wrapper.vm.$nextTick();
    const restore = wrapper.find("[data-role='restore']");
    expect(restore.exists()).toBe(true);
  });

  it("clicking restore reopens a collapsed pane", async () => {
    const { wrapper, layout } = makeDivider("right");
    layout.dragRightBoundary(layout.rightWidth.value); // collapse right to 0
    await wrapper.vm.$nextTick();
    await wrapper.find("[data-role='restore']").trigger("click");
    expect(layout.rightCollapsed.value).toBe(false);
    expect(layout.rightWidth.value).toBeGreaterThan(0);
  });

  it("marks itself with an orientation class", () => {
    const v = makeDivider("left").wrapper;
    const h = makeDivider("bottom").wrapper;
    expect(v.find(".divider").classes()).toContain("vertical");
    expect(h.find(".divider").classes()).toContain("horizontal");
  });

  // While a divider is being dragged the PDF viewer must not re-fit on every
  // resize burst (the canvas + text layer rebuild is what flashes as if text
  // got selected). The shared paneDragging flag is how the viewer learns the
  // drag is in progress, so the flag must track the pointer lifecycle.
  it("raises the shared paneDragging flag while the handle is dragged", async () => {
    const capture = vi
      .spyOn(HTMLElement.prototype, "setPointerCapture")
      .mockImplementation(() => undefined);
    const release = vi
      .spyOn(HTMLElement.prototype, "releasePointerCapture")
      .mockImplementation(() => undefined);
    try {
      const { wrapper, layout } = makeDivider("left");
      const handle = wrapper.find("[data-role='handle']");
      expect(layout.paneDragging.value).toBe(false);
      await handle.trigger("pointerdown", { clientX: 500, clientY: 100, pointerId: 1 });
      expect(layout.paneDragging.value).toBe(true);
      expect(document.body.style.cursor).toBe("col-resize");
      // Text selection must be suppressed for the whole drag, otherwise the
      // pointer sweep across the PDF text layer flashes a selection. The
      // class+!important rule is the only form WebKit actually honours here
      // (plain inline user-select on <body> keeps selecting across panes).
      expect(document.documentElement.classList.contains("pane-dragging")).toBe(true);
      await handle.trigger("pointermove", { clientX: 480, clientY: 100, pointerId: 1 });
      expect(layout.paneDragging.value).toBe(true);
      await handle.trigger("pointerup", { clientX: 460, clientY: 100, pointerId: 1 });
      expect(layout.paneDragging.value).toBe(false);
      expect(document.documentElement.classList.contains("pane-dragging")).toBe(false);
      expect(document.body.style.cursor).toBe("");
    } finally {
      capture.mockRestore();
      release.mockRestore();
    }
  });

  it("clears paneDragging on pointercancel too", async () => {
    const capture = vi
      .spyOn(HTMLElement.prototype, "setPointerCapture")
      .mockImplementation(() => undefined);
    const release = vi
      .spyOn(HTMLElement.prototype, "releasePointerCapture")
      .mockImplementation(() => undefined);
    try {
      const { wrapper, layout } = makeDivider("left");
      const handle = wrapper.find("[data-role='handle']");
      await handle.trigger("pointerdown", { clientX: 500, clientY: 100, pointerId: 1 });
      expect(layout.paneDragging.value).toBe(true);
      await handle.trigger("pointercancel", { pointerId: 1 });
      expect(layout.paneDragging.value).toBe(false);
    } finally {
      capture.mockRestore();
      release.mockRestore();
    }
  });

  // Regression: the resize cursor is set on <body> while dragging, so losing
  // the pointerup (handle unmounted when the pane collapses, capture lost,
  // window blur) used to leave col-resize stuck on every pane of the app.
  async function expectGlobalCursorCleanedUp(
    end: (layout: ReturnType<typeof useSplitLayout>, wrapper: { unmount: () => void }) => Promise<void> | void,
  ) {
    const capture = vi
      .spyOn(HTMLElement.prototype, "setPointerCapture")
      .mockImplementation(() => undefined);
    const release = vi
      .spyOn(HTMLElement.prototype, "releasePointerCapture")
      .mockImplementation(() => undefined);
    try {
      const { wrapper, layout } = makeDivider("left");
      const handle = wrapper.find("[data-role='handle']");
      await handle.trigger("pointerdown", { clientX: 500, clientY: 100, pointerId: 1 });
      expect(layout.paneDragging.value).toBe(true);
      expect(document.body.style.cursor).toBe("col-resize");
      await end(layout, wrapper);
      expect(layout.paneDragging.value).toBe(false);
      expect(document.documentElement.classList.contains("pane-dragging")).toBe(false);
      expect(document.body.style.cursor).toBe("");
    } finally {
      document.body.style.cursor = "";
      document.documentElement.classList.remove("pane-dragging");
      capture.mockRestore();
      release.mockRestore();
    }
  }

  it("cleans up the global cursor when pointerup is delivered outside the handle", async () => {
    await expectGlobalCursorCleanedUp(() => {
      window.dispatchEvent(new Event("pointerup"));
    });
  });

  it("cleans up the global cursor when the dragged pane collapses mid-drag", async () => {
    await expectGlobalCursorCleanedUp(async (layout) => {
      layout.dragLeftBoundary(-9999);
      await new Promise((resolve) => setTimeout(resolve, 0));
      window.dispatchEvent(new Event("pointerup"));
    });
  });

  it("cleans up the global cursor on window blur while dragging", async () => {
    await expectGlobalCursorCleanedUp(() => {
      window.dispatchEvent(new Event("blur"));
    });
  });

  it("cleans up the global cursor when the divider unmounts mid-drag", async () => {
    await expectGlobalCursorCleanedUp((_layout, wrapper) => {
      wrapper.unmount();
    });
  });

  it("renders a floating restore strip for the center pane when collapsed", async () => {
    const { wrapper, layout } = makeDivider("center");
    // Center is not collapsed by default -> nothing rendered.
    expect(wrapper.find("[data-role='restore']").exists()).toBe(false);

    layout.dragLeftBoundary(layout.centerWidth.value); // collapse center
    await wrapper.vm.$nextTick();
    const strip = wrapper.find("[data-role='restore']");
    expect(strip.exists()).toBe(true);
    expect(strip.classes()).toContain("center-restore");

    await strip.trigger("click");
    expect(layout.centerCollapsed.value).toBe(false);
  });
});
