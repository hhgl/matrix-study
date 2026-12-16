import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import ReaderPanel from "./ReaderPanel.vue";
import type { ReaderBundle, ReaderEvent } from "../api";

const loadReader = vi.fn();
const generateReader = vi.fn();
const exportReader = vi.fn();
const resolveAsset = vi.fn();
const openDialog = vi.fn();

vi.mock("../api", () => ({
  loadReader: (...args: unknown[]) => loadReader(...args),
  generateReader: (...args: unknown[]) => generateReader(...args),
  exportReader: (...args: unknown[]) => exportReader(...args),
  resolveAsset: (...args: unknown[]) => resolveAsset(...args),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => openDialog(...args),
}));

function bundle(overrides: Partial<ReaderBundle> = {}): ReaderBundle {
  return {
    paper: {
      title: "Mistral 7B",
      venue: "arXiv",
      source_type: "arxiv-html",
      language: "en",
      source_path: "paper.pdf",
    },
    blocks: [
      {
        id: "S001",
        page: 1,
        type: "heading",
        order: 1,
        original_text: "1 Introduction",
        translation: "1 引言",
        bbox: [0, 0, 0, 0],
        confidence: "high",
        refs: [],
      },
      {
        id: "S002",
        page: 1,
        type: "paragraph",
        order: 2,
        original_text: "Mistral 7B is a language model.",
        translation: "Mistral 7B 是一个语言模型。",
        bbox: [0, 0, 0, 0],
        confidence: "high",
        refs: [],
      },
      {
        id: "C001",
        page: 2,
        type: "caption",
        order: 3,
        original_text: "Figure 1: Sliding window attention.",
        translation: "图 1：滑动窗口注意力。",
        bbox: [0, 0, 0, 0],
        confidence: "high",
        refs: ["F001"],
      },
      {
        id: "E001",
        page: 2,
        type: "equation",
        order: 4,
        original_text: "a^2+b^2",
        translation: "",
        bbox: [0, 0, 0, 0],
        confidence: "high",
        refs: ["E001"],
      },
      {
        id: "S003",
        page: 3,
        type: "paragraph",
        order: 5,
        original_text: "Sliding window attention.",
        translation: "滑动窗口注意力。",
        bbox: [0, 0, 0, 0],
        confidence: "high",
        refs: [],
      },
    ],
    pages: [{ page: 1, block_ids: ["S001", "S002"] }],
    figures: [
      {
        id: "F001",
        page: 2,
        caption_id: "C001",
        image_path: "assets/figures/F001.png",
        bbox: [0, 0, 0, 0],
        placement_hint: "p.2 C001",
        placed_after: "S002",
        alt_text: "Fig. 1",
      },
    ],
    equations: [
      {
        id: "E001",
        page: 2,
        equation_number: "1",
        latex: "a^2+b^2",
        bbox: [0, 0, 0, 0],
        confidence: "high",
      },
    ],
    glossary: [{ term: "SWA", translation: "滑动窗口注意力", note: "" }],
    notes: "# 翻译说明\n\n- 状态：完整。",
    model: "glm-test",
    generated_at: 1,
    draft: false,
    ...overrides,
  };
}

function mountPanel(courseId = "paper-demo") {
  return mount(ReaderPanel, { props: { courseId }, attachTo: document.body });
}

describe("ReaderPanel", () => {
  beforeEach(() => {
    loadReader.mockReset();
    generateReader.mockReset();
    exportReader.mockReset();
    resolveAsset.mockReset();
    openDialog.mockReset();
    resolveAsset.mockResolvedValue("asset://localhost/reader/F001.png");
  });

  it("loads the cached bundle and renders aligned blocks with figure and jump", async () => {
    loadReader.mockResolvedValue(bundle());
    const wrapper = mountPanel();
    await flushPromises();
    expect(loadReader).toHaveBeenCalledWith("paper-demo");
    expect(wrapper.findAll(".reader-block")).toHaveLength(5);
    expect(wrapper.find(".reader-original").text()).toContain("Mistral 7B");
    expect(wrapper.text()).toContain("Mistral 7B 是一个语言模型。");
    expect(wrapper.find("[data-figure-id='F001'] img").attributes("src")).toContain("F001.png");
    expect(wrapper.text()).toContain("(1)");
    expect(wrapper.text()).toContain("滑动窗口注意力");
    expect(wrapper.text()).toContain("翻译说明");
    await wrapper.findAll("[data-action='reader-jump-page']")[2].trigger("click");
    expect(wrapper.emitted("jump")?.[0]).toEqual([2]);
    wrapper.unmount();
  });

  it("shows the empty state and generates with progress events, then renders", async () => {
    loadReader.mockResolvedValue(null);
    let resolveGenerate: (value: ReaderBundle) => void = () => {};
    generateReader.mockImplementation((_id: string, _force: boolean, onEvent: (event: ReaderEvent) => void) => {
      onEvent({
        stage: "translate",
        message: "翻译 2 个块…",
        done: 1,
        total: 2,
        blockId: "S002",
        text: "Mistral 7B 是一个语言模型。",
      });
      return new Promise<ReaderBundle>((resolve) => {
        resolveGenerate = resolve;
      });
    });
    const wrapper = mountPanel();
    await flushPromises();
    expect(wrapper.find("[data-role='reader-empty']").exists()).toBe(true);
    await wrapper.find("[data-action='reader-generate-empty']").trigger("click");
    await flushPromises();
    expect(generateReader).toHaveBeenCalledWith("paper-demo", false, expect.any(Function));
    expect(wrapper.find("[data-role='reader-progress']").text()).toContain("1 / 2");
    resolveGenerate(bundle());
    await flushPromises();
    expect(wrapper.find("[data-role='reader-progress']").exists()).toBe(false);
    expect(wrapper.findAll(".reader-block")).toHaveLength(5);
    wrapper.unmount();
  });

  it("shows the error when generation fails and keeps the retry available", async () => {
    loadReader.mockResolvedValue(null);
    generateReader.mockRejectedValue(new Error("翻译失败"));
    const wrapper = mountPanel();
    await flushPromises();
    await wrapper.find("[data-action='reader-generate-empty']").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-role='reader-error']").text()).toContain("翻译失败");
    expect(wrapper.find("[data-action='reader-generate-empty']").exists()).toBe(true);
    wrapper.unmount();
  });

  it("exports the bundle to the chosen directory", async () => {
    loadReader.mockResolvedValue(bundle());
    openDialog.mockResolvedValue("/tmp/out");
    exportReader.mockResolvedValue(3);
    const wrapper = mountPanel();
    await flushPromises();
    await wrapper.find("[data-action='reader-export']").trigger("click");
    await flushPromises();
    expect(exportReader).toHaveBeenCalledWith("/tmp/out", "paper-demo");
    expect(wrapper.find("[data-role='reader-exported']").text()).toContain("3");
    wrapper.unmount();
  });

  it("reloads when the paper changes", async () => {
    loadReader.mockResolvedValue(bundle());
    const wrapper = mountPanel("paper-a");
    await flushPromises();
    await wrapper.setProps({ courseId: "paper-b" });
    await flushPromises();
    expect(loadReader).toHaveBeenLastCalledWith("paper-b");
    wrapper.unmount();
  });
});
