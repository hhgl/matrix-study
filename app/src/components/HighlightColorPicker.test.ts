import { describe, it, expect } from "vitest";
import { mount } from "@vue/test-utils";
import HighlightColorPicker from "./HighlightColorPicker.vue";
import { HIGHLIGHT_COLORS, HIGHLIGHT_SWATCH } from "../lib/highlightColors";

const mountPicker = (props: Record<string, unknown> = {}) =>
  mount(HighlightColorPicker, { props, attachTo: document.body });

const dots = (w: ReturnType<typeof mountPicker>) => w.findAll('[data-role="color-dot"]');

describe("HighlightColorPicker", () => {
  it("shows the seven colours in the popover's order, each in its own swatch", () => {
    const w = mountPicker({ color: "green" });
    expect(dots(w).map((d) => d.attributes("data-color"))).toEqual([...HIGHLIGHT_COLORS]);
    expect(dots(w)[4].attributes("style")).toContain(HIGHLIGHT_SWATCH.blue.toLowerCase());
    expect(w.find('[role="radiogroup"]').attributes("aria-label")).toBe("高亮颜色");
  });

  it("marks the colour in use and reports the one picked", async () => {
    const w = mountPicker({ color: "green", label: "批注颜色" });
    expect(w.find('[role="radiogroup"]').attributes("aria-label")).toBe("批注颜色");
    expect(w.find('[data-role="color-dot"][aria-checked="true"]').attributes("data-color")).toBe("green");
    await dots(w)[6].trigger("click");
    expect(w.emitted("pick")).toEqual([["pink"]]);
    // Nothing is picked yet: no dot is marked.
    const none = mountPicker({ color: null });
    expect(none.findAll('[data-role="color-dot"][aria-checked="true"]')).toHaveLength(0);
  });

  it("does not steal the caret from whatever the reader was typing", async () => {
    const w = mountPicker();
    const mousedown = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
    dots(w)[0].element.dispatchEvent(mousedown);
    expect(mousedown.defaultPrevented).toBe(true);
    w.unmount();
  });
});
