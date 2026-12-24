import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import MindMapDialog from "./MindMapDialog.vue";

describe("MindMapDialog", () => {
  it("emits language, topic, close and generate", async () => {
    const w = mount(MindMapDialog, {
      props: { language: "zh", topic: "", sourcesLabel: "9 个来源" },
    });
    expect(w.get('[data-role="mindmap-sources"]').text()).toContain("9 个来源");
    await w.get('[data-role="mindmap-language"]').setValue("en");
    expect(w.emitted("update:language")).toEqual([["en"]]);
    await w.get('[data-role="mindmap-topic"]').setValue("主题");
    expect(w.emitted("update:topic")).toEqual([["主题"]]);
    await w.get('[data-action="generate"]').trigger("click");
    expect(w.emitted("generate")).toBeTruthy();
    await w.get('[data-action="later"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
    await w.get('[data-action="close-dialog"]').trigger("click");
    expect(w.emitted("close")).toHaveLength(2);
    w.unmount();
  });
});
