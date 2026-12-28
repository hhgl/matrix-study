import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import DeckDialog from "./DeckDialog.vue";

describe("DeckDialog", () => {
  const base = {
    format: "detailed" as const,
    language: "zh",
    duration: "default",
    description: "",
    outlineFirst: false,
    sourcesLabel: "9 个来源",
  };

  it("emits format, language, duration, description, outline toggle, close and generate", async () => {
    const w = mount(DeckDialog, { props: base });
    expect(w.get('[data-role="deck-sources"]').text()).toContain("9 个来源");
    const formats = w.findAll('[data-role="deck-format"]');
    expect(formats[0].classes()).toContain("selected");
    await formats[1].trigger("click");
    expect(w.emitted("update:format")).toEqual([["slides"]]);
    await w.get('[data-role="deck-language"]').setValue("en");
    expect(w.emitted("update:language")).toEqual([["en"]]);
    await w.get('[data-role="deck-duration"]').setValue("medium");
    expect(w.emitted("update:duration")).toEqual([["medium"]]);
    await w.get('[data-role="deck-description"]').setValue("面向新手");
    expect(w.emitted("update:description")).toEqual([["面向新手"]]);
    await w.get('[data-role="deck-outline-toggle"]').trigger("click");
    expect(w.emitted("update:outlineFirst")).toEqual([[true]]);
    await w.get('[data-action="generate"]').trigger("click");
    expect(w.emitted("generate")).toBeTruthy();
    await w.get('[data-action="later"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
    w.unmount();
  });

  it("hides the outline review option when the remote generator does not support it", () => {
    const w = mount(DeckDialog, { props: { ...base, outlineSupported: false } });
    expect(w.find('[data-role="deck-outline-toggle"]').exists()).toBe(false);
    w.unmount();
  });
});
