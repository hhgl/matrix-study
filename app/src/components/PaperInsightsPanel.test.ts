import { describe, it, expect } from "vitest";
import { mount } from "@vue/test-utils";
import PaperInsightsPanel from "./PaperInsightsPanel.vue";
import type { PaperSummary } from "../api";

const SUMMARY: PaperSummary = {
  tldr: "提出 Mistral 7B 并开源。",
  problem: "7B 模型如何在推理与长上下文上更高效。",
  method: "分组查询注意力（GQA）与滑动窗口注意力（SWA）。",
  results: ["在多数基准上优于 Llama 2 13B"],
  limitations: ["长上下文评测有限"],
  terms: [{ term: "SWA", meaning: "滑动窗口注意力" }],
};

function mountPanel(props: Partial<{
  summary: PaperSummary | null;
  loading: boolean;
  error: string;
}> = {}) {
  return mount(PaperInsightsPanel, {
    props: { summary: null, loading: false, error: "", ...props },
  });
}

describe("PaperInsightsPanel", () => {
  it("invites the user to generate an overview when there is none", () => {
    const w = mountPanel();
    expect(w.find('[data-role="insights-empty"]').exists()).toBe(true);
    expect(w.find('[data-action="generate-insights"]').text()).toContain("生成速览");
  });

  it("renders the overview sections and glossary", () => {
    const w = mountPanel({ summary: SUMMARY });
    expect(w.find('[data-role="insights-tldr"]').text()).toContain("Mistral 7B");
    expect(w.find('[data-role="insights-method"]').text()).toContain("GQA");
    expect(w.find('[data-role="insights-results"]').text()).toContain("Llama 2 13B");
    expect(w.find('[data-role="insights-limits"]').text()).toContain("长上下文");
    expect(w.find('[data-role="insights-terms"]').text()).toContain("滑动窗口注意力");
  });

  it("asks for a forced regeneration only when one already exists", async () => {
    const empty = mountPanel();
    await empty.find('[data-action="generate-insights"]').trigger("click");
    expect(empty.emitted("generate")).toEqual([[false]]);

    const filled = mountPanel({ summary: SUMMARY });
    await filled.find('[data-action="generate-insights"]').trigger("click");
    expect(filled.emitted("generate")).toEqual([[true]]);
  });

  it("shows loading and error states", () => {
    const loading = mountPanel({ loading: true });
    expect(loading.find('[data-role="insights-loading"]').exists()).toBe(true);
    expect(loading.find('[data-action="generate-insights"]').attributes("disabled")).toBeDefined();

    const failed = mountPanel({ error: "模型没有返回正文" });
    expect(failed.find('[data-role="insights-error"]').text()).toContain("模型没有返回正文");
  });
  it("offers a deep-read entry that loads the paper reading skill", async () => {
    const w = mountPanel({ summary: SUMMARY });
    await w.find('[data-action="deep-read-insights"]').trigger("click");
    expect(w.emitted("deep-read")).toEqual([[]]);
  });

  it("renders a cached reading card and asks to regenerate it", async () => {
    const w = mount(PaperInsightsPanel, {
      props: {
        summary: SUMMARY,
        loading: false,
        error: "",
        card: { markdown: "## 01 基本信息\n\nMistral 7B 的研读卡片正文。", model: "m", createdAt: 1 },
        cardLoading: false,
        cardError: "",
      },
    });
    const article = w.find('[data-role="card-markdown"]');
    expect(article.exists()).toBe(true);
    expect(article.text()).toContain("Mistral 7B 的研读卡片正文");
    expect(article.find("h2").text()).toContain("01");
    await w.find('[data-action="generate-card"]').trigger("click");
    expect(w.emitted("generate-card")).toEqual([[true]]);
  });

  it("shows card loading, error and empty states independently of the overview", async () => {
    const loading = mount(PaperInsightsPanel, {
      props: { summary: null, loading: false, error: "", card: null, cardLoading: true, cardError: "" },
    });
    expect(loading.find('[data-role="card-loading"]').exists()).toBe(true);

    const failed = mount(PaperInsightsPanel, {
      props: { summary: null, loading: false, error: "", card: null, cardLoading: false, cardError: "卡片解析失败" },
    });
    expect(failed.find('[data-role="card-error"]').text()).toContain("卡片解析失败");

    const empty = mount(PaperInsightsPanel, {
      props: { summary: null, loading: false, error: "", card: null, cardLoading: false, cardError: "" },
    });
    expect(empty.find('[data-role="card-empty"]').exists()).toBe(true);
    await empty.find('[data-action="generate-card"]').trigger("click");
    expect(empty.emitted("generate-card")).toEqual([[false]]);
  });

  it("renders LaTeX in the overview fields", () => {
    const w = mountPanel({
      summary: {
        ...SUMMARY,
        tldr: "提出 \\(\\mathcal{O}(n)\\) 方法",
        results: ["快 \\(\\sqrt{n}\\) 倍"],
        terms: [{ term: "\\(\\alpha\\)", meaning: "衰减 \\(\\alpha\\)" }],
      },
    });
    expect(w.find('[data-role="insights-tldr"] .katex').exists()).toBe(true);
    expect(w.find('[data-role="insights-results"] .katex').exists()).toBe(true);
    expect(w.find('[data-role="insights-terms"] .katex').exists()).toBe(true);
    expect(w.text()).not.toContain("\\(");
  });

});
