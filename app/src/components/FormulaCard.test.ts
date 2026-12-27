import { describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import FormulaCard from "./FormulaCard.vue";
import type { FormulaExplanation } from "../api";

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return { ...actual, resolveAsset: vi.fn().mockResolvedValue("asset://localhost/crop.png") };
});

function sample(overrides: Partial<FormulaExplanation> = {}): FormulaExplanation {
  return {
    id: "fx-1",
    courseId: "paper-mistral-7b",
    pdfPage: 3,
    fingerprint: "abc-intuition",
    level: "intuition",
    imagePath: "data/formulas/fx-1.png",
    title: "估计误差的收敛速度",
    latex: "\\mathbb{E}[|\\hat R - R|] \\le \\sqrt{\\frac{\\log(1/\\delta)}{2m}}",
    intuition: "样本越多，误差上界以 1/√m 的速度变小。",
    symbols: [
      { symbol: "m", meaning: "样本数", kind: "正整数 $m \\ge 1$" },
      { symbol: "\\delta", meaning: "失败概率上界" },
    ],
    steps: [
      { title: "从期望误差出发", latex: "\\mathbb{E}[|\\hat R - R|]", why: "先用绝对误差的期望，后面才能用集中不等式。" },
      { title: "套用 Hoeffding", latex: "\\sqrt{\\frac{\\log(1/\\delta)}{2m}}", why: "有界随机变量之和满足 Hoeffding 不等式。" },
    ],
    prerequisites: [{ concept: "期望", oneLiner: "随机变量的加权平均", whyHere: "误差的期望就是长期平均误差" }],
    pitfalls: ["δ 越小界越松，不是越精确"],
    check: { question: "样本数翻 4 倍，上界变成多少？", answer: "约一半" },
    confidence: "high",
    model: "glm-5.3-Flash",
    createdAt: 1,
    ...overrides,
  };
}

describe("FormulaCard", () => {
  it("renders the LaTeX, the intuition and the symbol table by default", async () => {
    const w = mount(FormulaCard, { props: { explanation: sample() } });
    await flushPromises();
    expect(w.find("[data-role='formula-card']").exists()).toBe(true);
    expect(w.find("[data-role='formula-latex']").text()).toContain("E");
    expect(w.find("[data-role='formula-latex']").html()).toContain("katex");
    expect(w.find("[data-role='formula-intuition']").text()).toContain("1/√m");
    const symbols = w.findAll("[data-role='formula-symbols'] tbody tr");
    expect(symbols).toHaveLength(2);
    expect(symbols[0].text()).toContain("样本数");
    expect(symbols[0].html()).not.toContain("$");
    expect(symbols[0].html()).toContain("katex");
    // the crop + LaTeX block has its own fold and starts open
    expect(w.find("[data-role='formula-overview']").exists()).toBe(true);
    await w.find("[data-action='toggle-overview']").trigger("click");
    expect(w.find("[data-role='formula-overview']").exists()).toBe(false);
    expect(w.find("[data-role='formula-latex']").exists()).toBe(false);
    // steps / prerequisites / pitfalls start folded
    expect(w.find("[data-role='formula-steps']").exists()).toBe(false);
    expect(w.find("[data-role='formula-prerequisites']").exists()).toBe(false);
    expect(w.text()).toContain("识别清晰");
    expect(w.text()).toContain("p.3");
  });

  it("expands a folded section and asks about one step", async () => {
    const w = mount(FormulaCard, { props: { explanation: sample() } });
    await w.find("[data-action='toggle-steps']").trigger("click");
    const steps = w.findAll("[data-role='formula-steps'] li");
    expect(steps).toHaveLength(2);
    await w.findAll("[data-action='ask-step']")[1].trigger("click");
    expect(w.emitted("ask")?.[0]?.[0]).toEqual({
      latex: "\\sqrt{\\frac{\\log(1/\\delta)}{2m}}",
      why: "有界随机变量之和满足 Hoeffding 不等式。",
      title: "套用 Hoeffding",
    });
  });

  it("switches the depth level and marks the current one", async () => {
    const w = mount(FormulaCard, { props: { explanation: sample() } });
    const active = w.findAll(".levels button").filter((b) => b.attributes("aria-selected") === "true");
    expect(active).toHaveLength(1);
    expect(active[0].text()).toBe("直觉");
    await w.find("[data-level='undergraduate']").trigger("click");
    expect(w.emitted("level")?.[0]).toEqual(["undergraduate"]);
  });

  it("emits save-note / jump / delete and exports Markdown with the LaTeX", async () => {
    const w = mount(FormulaCard, { props: { explanation: sample() } });
    await w.find("[data-action='save-as-note']").trigger("click");
    expect((w.emitted("save-note")?.[0]?.[0] as FormulaExplanation).id).toBe("fx-1");
    await w.find("[data-action='jump-page']").trigger("click");
    expect(w.emitted("jump")?.[0]).toEqual([3]);
    await w.find("[data-action='delete-formula']").trigger("click");
    expect(w.emitted("delete")?.[0]).toEqual(["fx-1"]);

    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    await w.find("[data-action='copy-markdown']").trigger("click");
    const md = String(writeText.mock.calls[0]?.[0] ?? "");
    expect(md).toContain("### 估计误差的收敛速度");
    expect(md).toContain("$$\\mathbb{E}[|\\hat R - R|]");
    expect(md).toContain("| 符号 | 含义 | 类型 |");
    expect(md).toContain("为什么：先用绝对误差的期望");
  });

  it("warns when the crop was hard to read", () => {
    const w = mount(FormulaCard, { props: { explanation: sample({ confidence: "low" }) } });
    expect(w.text()).toContain("识别存疑");
  });

  it("renders math in the title, step title, check question and pitfalls", async () => {
    const w = mount(FormulaCard, {
      props: {
        explanation: sample({
          title: "估计 \\(R\\) 的误差",
          steps: [{ title: "套用 \\(\\delta\\)", latex: "x", why: "why \\(\\delta\\)" }],
          pitfalls: ["\\(\\delta\\) 越小越松"],
          check: { question: "\\(m\\) 翻倍？", answer: "\\(\\sqrt{2}\\) 倍" },
        }),
      },
    });
    await w.find("[data-action='toggle-steps']").trigger("click");
    await w.find("[data-action='toggle-pitfalls']").trigger("click");
    expect(w.find("h3.title .katex").exists()).toBe(true);
    expect(w.find('[data-role="formula-steps"] .why .katex').exists()).toBe(true);
    expect(w.find(".pitfalls .katex").exists()).toBe(true);
    expect(w.find(".check .q .katex").exists()).toBe(true);
    expect(w.find(".check .a .katex").exists()).toBe(true);
    expect(w.text()).not.toContain("\\(");
  });

});
