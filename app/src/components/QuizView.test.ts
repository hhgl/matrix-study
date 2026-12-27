import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import QuizView from "./QuizView.vue";

describe("QuizView", () => {
  it("renders LaTeX in the stem, options, answer and explanation", async () => {
    const markdown = [
      "1. 计算 \\(\\alpha_{ij}\\) 的值",
      "A. \\(2\\alpha\\)",
      "B. \\(\\alpha^2\\)",
      "答案：\\(2\\alpha\\)",
      "解析：由 \\(\\otimes\\) 定义可得。",
    ].join("\n");
    const w = mount(QuizView, { props: { markdown } });
    expect(w.find(".quiz-stem .katex").exists()).toBe(true);
    expect(w.find(".quiz-option .katex").exists()).toBe(true);
    await w.findAll(".quiz-option")[0].trigger("click");
    expect(w.find(".quiz-answer-line .katex").exists()).toBe(true);
    expect(w.find(".quiz-explanation .katex").exists()).toBe(true);
    expect(w.text()).not.toContain("\\(");
  });
});
