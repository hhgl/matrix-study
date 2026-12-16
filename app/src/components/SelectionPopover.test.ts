import { describe, it, expect } from "vitest";
import { mount } from "@vue/test-utils";
import SelectionPopover from "./SelectionPopover.vue";

const mountPopover = (props: Record<string, unknown> = {}) =>
  mount(SelectionPopover, { props: { text: "We propose a new simple architecture.", ...props }, attachTo: document.body });

const input = (w: ReturnType<typeof mountPopover>) => w.find<HTMLInputElement>('[data-role="popover-input"]');
const dots = (w: ReturnType<typeof mountPopover>) => w.findAll('[data-role="color-dot"]');

describe("SelectionPopover", () => {
  it("opens in ask mode with the yellow dot picked", () => {
    const w = mountPopover();
    expect(input(w).attributes("placeholder")).toBe("向 AI 提问…");
    expect(w.find('[data-action="mode-ask"]').attributes("aria-selected")).toBe("true");
    expect(dots(w).map((d) => d.attributes("data-color"))).toEqual([
      "red", "orange", "yellow", "green", "blue", "purple", "pink",
    ]);
    expect(w.find('[data-role="color-dot"][aria-checked="true"]').attributes("data-color")).toBe("yellow");
    // nothing to send yet
    expect(w.find('[data-action="popover-send"]').attributes("disabled")).toBeDefined();
  });

  it("asks the chat about the passage on Enter, in the picked colour", async () => {
    const w = mountPopover();
    await dots(w)[4].trigger("click");
    await input(w).setValue("why is attention sparse here?");
    await input(w).trigger("keydown", { key: "Enter" });

    expect(w.emitted("ask")).toEqual([[{ question: "why is attention sparse here?", color: "blue" }]]);
    expect(w.emitted("note")).toBeUndefined();
    expect((input(w).element as HTMLInputElement).value).toBe("");
  });

  it("keeps a note on the passage; an empty note is a plain highlight", async () => {
    const w = mountPopover();
    await w.find('[data-action="mode-note"]').trigger("click");
    expect(input(w).attributes("placeholder")).toBe("记一条笔记…");
    expect(w.find('[data-action="popover-send"]').attributes("disabled")).toBeUndefined();

    await input(w).setValue("  compare with §3  ");
    await w.find('[data-action="popover-send"]').trigger("click");
    expect(w.emitted("note")?.[0]).toEqual([{ note: "compare with §3", color: "yellow" }]);

    await w.find('[data-action="popover-send"]').trigger("click");
    expect(w.emitted("note")?.[1]).toEqual([{ note: "", color: "yellow" }]);
    expect(w.emitted("ask")).toBeUndefined();
  });

  it("ignores Enter in ask mode while the box is empty", async () => {
    const w = mountPopover();
    await input(w).setValue("   ");
    await input(w).trigger("keydown", { key: "Enter" });
    expect(w.emitted("ask")).toBeUndefined();
  });

  it("offers 精读 for papers only, and a way out", async () => {
    const paper = mountPopover({ paper: true });
    await paper.find('[data-action="text-reading"]').trigger("click");
    expect(paper.emitted("reading")).toHaveLength(1);
    await paper.find('[data-action="text-clear"]').trigger("click");
    expect(paper.emitted("clear")).toHaveLength(1);

    const textbook = mountPopover({ paper: false });
    expect(textbook.find('[data-action="text-reading"]').exists()).toBe(false);
    await input(textbook).trigger("keydown", { key: "Escape" });
    expect(textbook.emitted("clear")).toHaveLength(1);
  });

  it("tells the page at once which colour is picked, and starts from the page's", async () => {
    const w = mountPopover({ color: "blue" });
    expect(w.find('[data-role="color-dot"][aria-checked="true"]').attributes("data-color")).toBe("blue");
    // The page paints the passage in it while the dots are being tried.
    await dots(w)[2].trigger("click");
    expect(w.emitted("update:color")).toEqual([["yellow"]]);
    expect(w.find('[data-role="color-dot"][aria-checked="true"]').attributes("data-color")).toBe("yellow");
  });

  it("does not let its own buttons steal the caret from the box", async () => {
    const w = mountPopover();
    input(w).element.focus();
    const mousedown = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
    dots(w)[0].element.dispatchEvent(mousedown);
    expect(mousedown.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(input(w).element);
    w.unmount();
  });
});
