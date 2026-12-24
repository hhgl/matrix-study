import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import QuizDialog from "./QuizDialog.vue";

describe("QuizDialog", () => {
  const props = {
    count: "standard",
    difficulty: "medium",
    images: "include",
    types: ["single", "multiple"],
    language: "zh",
    topic: "",
    sourcesLabel: "9 个来源",
  };

  it("renders every option and emits updates, suggestions, close and generate", async () => {
    const w = mount(QuizDialog, { props });
    expect(w.get('[data-role="quiz-sources"]').text()).toContain("9 个来源");
    expect(w.text()).toContain("测验");
    expect(w.text()).toContain("问题数量");
    expect(w.text()).toContain("难度等级");
    expect(w.text()).toContain("包含图片");
    expect(w.text()).toContain("问题类型");
    expect(w.text()).toContain("选择语言");

    await w.get('[data-role="quiz-count"]').setValue("many");
    expect(w.emitted("update:count")).toEqual([["many"]]);
    await w.get('[data-role="quiz-difficulty"]').setValue("hard");
    expect(w.emitted("update:difficulty")).toEqual([["hard"]]);
    await w.get('[data-role="quiz-images"]').setValue("none");
    expect(w.emitted("update:images")).toEqual([["none"]]);
    await w.get('[data-role="quiz-language"]').setValue("en");
    expect(w.emitted("update:language")).toEqual([["en"]]);
    await w.get('[data-role="quiz-topic"]').setValue("RAN 代理");
    expect(w.emitted("update:topic")).toEqual([["RAN 代理"]]);

    await w.findAll('[data-role="quiz-suggestion"]')[0].trigger("click");
    expect(w.emitted("update:topic")).toEqual([["RAN 代理"], ["AI 代理角色"]]);

    await w.get('[data-action="generate"]').trigger("click");
    expect(w.emitted("generate")).toBeTruthy();
    await w.get('[data-action="later"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
    await w.get('[data-action="close-dialog"]').trigger("click");
    expect(w.emitted("close")).toHaveLength(2);
    w.unmount();
  });

  it("appends a suggestion after an existing topic with a separator", async () => {
    const w = mount(QuizDialog, { props: { ...props, topic: "现有主题" } });
    await w.findAll('[data-role="quiz-suggestion"]')[1].trigger("click");
    expect(w.emitted("update:topic")).toEqual([["现有主题；智能网络优化"]]);
    w.unmount();
  });

  it("toggles question types on and off", async () => {
    const w = mount(QuizDialog, { props: { ...props, types: ["single", "multiple"] } });
    const chips = w.findAll('[data-role="quiz-type-option"]');
    expect(chips.map((chip) => chip.attributes("data-value"))).toEqual(["single", "multiple", "fill", "short"]);
    expect(chips[0].classes()).toContain("selected");
    expect(chips[1].classes()).toContain("selected");
    expect(chips[2].classes()).not.toContain("selected");

    await chips[1].trigger("click");
    expect(w.emitted("update:types")).toEqual([[["single"]]]);
    await chips[2].trigger("click");
    expect(w.emitted("update:types")).toEqual([[["single"]], [["single", "multiple", "fill"]]]);
    w.unmount();
  });
});
