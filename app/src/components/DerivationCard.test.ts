import { describe, it, expect, vi } from "vitest";
import { mount } from "@vue/test-utils";
import DerivationCard from "./DerivationCard.vue";
import type { Derivation } from "../api";

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    resolveAsset: vi.fn().mockResolvedValue("asset://localhost/frame.png"),
  };
});

function sample(overrides: Partial<Derivation> = {}): Derivation {
  return {
    id: "d-1",
    courseId: "demo",
    episodeId: "p01",
    videoTime: 3725,
    section: "0.2",
    pdfPage: 4,
    imagePath: "data/derivations/d-1.png",
    imageFingerprint: "abc",
    title: "切比雪夫不等式",
    summary: "用马尔可夫不等式推出",
    steps: [
      { text: "对 (X-μ)² 用马尔可夫不等式", latex: "P \\le \\frac{\\sigma^2}{\\varepsilon^2}" },
    ],
    symbols: [{ name: "\\mu", meaning: "X 的期望" }],
    result: "P \\le \\sigma^2/\\varepsilon^2",
    confidence: "high",
    model: "vision-model",
    createdAt: 1,
    ...overrides,
  };
}

describe("DerivationCard", () => {
  it("renders the title, time, section and rendered math", async () => {
    const wrapper = mount(DerivationCard, { props: { derivation: sample() } });
    await wrapper.vm.$nextTick();
    expect(wrapper.text()).toContain("切比雪夫不等式");
    expect(wrapper.text()).toContain("1:02:05");
    expect(wrapper.text()).toContain("§0.2");
    expect(wrapper.text()).toContain("对 (X-μ)² 用马尔可夫不等式");
    expect(wrapper.html()).toContain("katex");
  });

  it("renders the symbols table with KaTeX instead of raw LaTeX text", async () => {
    const wrapper = mount(DerivationCard, {
      props: { derivation: sample({ symbols: [{ name: "$x_t$", meaning: "状态" }, { name: "u_t", meaning: "输入" }] }) },
    });
    await wrapper.vm.$nextTick();
    const cells = wrapper.findAll(".symbol-name");
    expect(cells.length).toBe(2);
    expect(cells[0].html()).toContain("katex");
    expect(cells[0].text()).not.toContain("$x_t$");
    expect(cells[1].find(".katex").exists()).toBe(true);
    expect(cells[1].find(".katex-html").exists()).toBe(true);
  });

  it("flags a low-confidence reading", () => {
    const wrapper = mount(DerivationCard, {
      props: { derivation: sample({ confidence: "low" }) },
    });
    expect(wrapper.text()).toContain("识别存疑");
  });

  it("emits jump with the frame's time and page", async () => {
    const wrapper = mount(DerivationCard, { props: { derivation: sample() } });
    await wrapper.find('[data-action="jump"]').trigger("click");
    expect(wrapper.emitted("jump")?.[0]).toEqual([3725, 4]);
  });

  it("emits ask and delete from the footer", async () => {
    const wrapper = mount(DerivationCard, { props: { derivation: sample() } });
    await wrapper.find('[data-action="ask"]').trigger("click");
    expect(wrapper.emitted("ask")?.[0]?.[0]).toMatchObject({ id: "d-1" });
    await wrapper.find('[data-action="delete"]').trigger("click");
    expect(wrapper.emitted("delete")?.[0]).toEqual(["d-1"]);
  });

  it("copies the markdown of the whole derivation", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    const wrapper = mount(DerivationCard, { props: { derivation: sample() } });
    await wrapper.find('[data-action="copy-markdown"]').trigger("click");
    const text = writeText.mock.calls[0][0] as string;
    expect(text).toContain("### 切比雪夫不等式");
    expect(text).toContain("P \\le");
    expect(text).toContain("| 符号 | 含义 |");
  });

  it("renders math in the title, summary and symbol meanings", async () => {
    const wrapper = mount(DerivationCard, {
      props: {
        derivation: sample({
          title: "对 \\(P\\) 的界",
          summary: "最终 \\(\\sigma^2\\)",
          symbols: [{ name: "\\mu", meaning: "期望 \\(E[X]\\)" }],
        }),
      },
    });
    await wrapper.vm.$nextTick();
    expect(wrapper.find("h3.title .katex").exists()).toBe(true);
    expect(wrapper.find("p.summary .katex").exists()).toBe(true);
    expect(wrapper.find(".symbol-meaning .katex").exists()).toBe(true);
    expect(wrapper.text()).not.toContain("\\(");
  });

});
