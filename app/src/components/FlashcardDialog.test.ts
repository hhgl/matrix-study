import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import FlashcardDialog from "./FlashcardDialog.vue";

describe("FlashcardDialog", () => {
  const props = {
    count: "standard",
    difficulty: "medium",
    images: "include",
    language: "zh",
    topic: "",
    sourcesLabel: "9 个来源",
  };

  it("renders every option and emits updates, suggestions, close and generate", async () => {
    const w = mount(FlashcardDialog, { props });
    expect(w.get('[data-role="flashcard-sources"]').text()).toContain("9 个来源");
    expect(w.text()).toContain("抽认卡");
    expect(w.text()).toContain("卡片数量");
    expect(w.text()).toContain("难度等级");
    expect(w.text()).toContain("包含图片");
    expect(w.text()).toContain("选择语言");

    await w.get('[data-role="flashcard-count"]').setValue("many");
    expect(w.emitted("update:count")).toEqual([["many"]]);
    await w.get('[data-role="flashcard-difficulty"]').setValue("hard");
    expect(w.emitted("update:difficulty")).toEqual([["hard"]]);
    await w.get('[data-role="flashcard-images"]').setValue("none");
    expect(w.emitted("update:images")).toEqual([["none"]]);
    await w.get('[data-role="flashcard-language"]').setValue("en");
    expect(w.emitted("update:language")).toEqual([["en"]]);
    await w.get('[data-role="flashcard-topic"]').setValue("注意力机制");
    expect(w.emitted("update:topic")).toEqual([["注意力机制"]]);

    await w.findAll('[data-role="flashcard-suggestion"]')[0].trigger("click");
    expect(w.emitted("update:topic")).toEqual([["注意力机制"], ["核心概念梳理"]]);

    await w.get('[data-action="generate"]').trigger("click");
    expect(w.emitted("generate")).toBeTruthy();
    await w.get('[data-action="later"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
    await w.get('[data-action="close-dialog"]').trigger("click");
    expect(w.emitted("close")).toHaveLength(2);
    w.unmount();
  });

  it("appends a suggestion after an existing topic with a separator", async () => {
    const w = mount(FlashcardDialog, { props: { ...props, topic: "现有主题" } });
    await w.findAll('[data-role="flashcard-suggestion"]')[1].trigger("click");
    expect(w.emitted("update:topic")).toEqual([["现有主题；方法与流程对比"]]);
    w.unmount();
  });
});
