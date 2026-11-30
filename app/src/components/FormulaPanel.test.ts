import { describe, it, expect } from "vitest";
import { mount } from "@vue/test-utils";
import FormulaPanel from "./FormulaPanel.vue";
import type { FormulaExplanation } from "../api";

function sample(): FormulaExplanation {
  return {
    id: "f-1",
    courseId: "demo",
    pdfPage: 28,
    fingerprint: "fp",
    level: "undergraduate",
    imagePath: "",
    title: "递推定义",
    latex: "z_t^r = F_t(x_t, z_{<t}^{r-1})",
    intuition: "直觉",
    symbols: [],
    steps: [],
    prerequisites: [],
    pitfalls: [],
    check: { question: "", answer: "" },
    confidence: "high",
    model: "m",
    createdAt: 1,
  } satisfies FormulaExplanation;
}

describe("FormulaPanel", () => {
  it("shows the empty-state hint when nothing was explained yet", () => {
    const wrapper = mount(FormulaPanel, {
      props: { current: null, items: [], pending: null, error: "", loading: false },
    });
    expect(wrapper.find('[data-role="formula-empty"]').exists()).toBe(true);
  });

  it("offers a cancel button while an explanation is in flight and emits cancel", async () => {
    const wrapper = mount(FormulaPanel, {
      props: { current: null, items: [], pending: { pdfPage: 28, level: "intuition" }, error: "", loading: false },
    });
    expect(wrapper.find('[data-role="formula-pending"]').exists()).toBe(true);
    const button = wrapper.find('[data-action="cancel-formula"]');
    expect(button.exists()).toBe(true);
    await button.trigger("click");
    expect(wrapper.emitted("cancel")).toHaveLength(1);
  });

  it("does not offer cancel when idle", () => {
    const wrapper = mount(FormulaPanel, {
      props: { current: sample(), items: [sample()], pending: null, error: "", loading: false },
    });
    expect(wrapper.find('[data-action="cancel-formula"]').exists()).toBe(false);
  });
});
