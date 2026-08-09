import { describe, it, expect, beforeEach } from "vitest";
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
