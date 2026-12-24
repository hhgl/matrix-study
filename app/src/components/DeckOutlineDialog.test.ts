import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import DeckOutlineDialog from "./DeckOutlineDialog.vue";

describe("DeckOutlineDialog", () => {
  it("emits outline edits, close and generate", async () => {
    const w = mount(DeckOutlineDialog, { props: { outline: "- 第 1 页：封面" } });
    expect((w.get('[data-role="deck-outline-text"]').element as HTMLTextAreaElement).value).toBe("- 第 1 页：封面");
    await w.get('[data-role="deck-outline-text"]').setValue("- 第 1 页：封面\\n- 第 2 页：方法");
    expect(w.emitted("update:outline")).toEqual([["- 第 1 页：封面\\n- 第 2 页：方法"]]);
    await w.get('[data-action="generate"]').trigger("click");
    expect(w.emitted("generate")).toBeTruthy();
    await w.get('[data-action="later"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
    w.unmount();
  });
});
