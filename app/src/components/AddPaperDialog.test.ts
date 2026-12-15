import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import AddPaperDialog from "./AddPaperDialog.vue";
import type { Course } from "../api";

const PAPER: Course = {
  id: "paper-1",
  title: "Mistral 7B",
  instructor: "",
  path: "/papers/mistral-7b",
  dataDir: null,
  transcriptDir: null,
  pageOffset: 0,
  kind: "paper",
};

const PREVIEW = {
  arxivId: "2310.06825",
  title: "Mistral 7B",
  authors: ["Jiang, Albert Q.", "Sablayre", "Mensch, Arthur", "Bamford, Chris"],
  abstract: "We introduce Mistral 7B.",
  year: 2023,
  venue: "",
  sourceUrl: "https://arxiv.org/abs/2310.06825",
  hasHtml: true,
};

const probePaper = vi.fn();
const importPaper = vi.fn();
const importLocalPaper = vi.fn();
const onPaperProgress = vi.fn();
const cancelTask = vi.fn();
const courseStatus = vi.fn();
const open = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    probePaper: (...a: unknown[]) => probePaper(...a),
    importPaper: (...a: unknown[]) => importPaper(...a),
    importLocalPaper: (...a: unknown[]) => importLocalPaper(...a),
    onPaperProgress: (...a: unknown[]) => onPaperProgress(...a),
    cancelTask: (...a: unknown[]) => cancelTask(...a),
    courseStatus: (...a: unknown[]) => courseStatus(...a),
  };
});

vi.mock("@tauri-apps/plugin-dialog", () => ({ open: (...a: unknown[]) => open(...a) }));

beforeEach(() => {
  probePaper.mockReset().mockResolvedValue(PREVIEW);
  importPaper.mockReset().mockResolvedValue(PAPER);
  importLocalPaper.mockReset().mockResolvedValue({ ...PAPER, title: "Attention Is All You Need" });
  open.mockReset();
  onPaperProgress.mockReset().mockResolvedValue(() => {});
  cancelTask.mockReset().mockResolvedValue(undefined);
  courseStatus.mockReset().mockResolvedValue({
    videos: 0,
    transcripts: 0,
    episodes: 0,
    chapters: 1,
    sections: 5,
    hasIndex: true,
    placeholderIndex: false,
    textbook: "2310.06825.pdf",
    textbookPages: 12,
  });
});

function mountDialog(visible = true) {
  return mount(AddPaperDialog, { props: { visible } });
}

describe("AddPaperDialog", () => {
  it("renders nothing when hidden", () => {
    expect(mountDialog(false).find("[data-add-paper-dialog]").exists()).toBe(false);
  });

  it("shows only the paper form: no course or spec fields", () => {
    const w = mountDialog();
    expect(w.find("h2").text()).toBe("添加论文");
    expect(w.find('[role="dialog"]').attributes("aria-label")).toBe("添加论文");
    expect(w.find('[data-role="paper-input"]').exists()).toBe(true);
    expect(w.find('[data-role="bilibili-url"]').exists()).toBe(false);
    expect(w.find('[data-role="course-path"]').exists()).toBe(false);
    expect(w.find('[data-role="spec-number"]').exists()).toBe(false);
  });

  it("keeps import disabled until the id is read", () => {
    const w = mountDialog();
    expect(w.find('[data-action="import-paper"]').attributes("disabled")).toBeDefined();
  });

  it("previews an arXiv paper before importing it", async () => {
    const w = mountDialog();
    await w.find("[data-role='paper-input']").setValue("2310.06825");
    await w.find("[data-action='probe-paper']").trigger("click");
    await flushPromises();

    expect(probePaper).toHaveBeenCalledWith("2310.06825");
    const preview = w.find("[data-role='paper-preview']");
    expect(preview.text()).toContain("Mistral 7B");
    expect(preview.text()).toContain("2023");
    expect(preview.text()).toContain("HTML");
  });

  it("shows the backend error when the id cannot be read", async () => {
    probePaper.mockRejectedValue(new Error("arXiv 上找不到这个编号"));
    const w = mountDialog();
    await w.find("[data-role='paper-input']").setValue("not-an-id");
    await w.find("[data-action='probe-paper']").trigger("click");
    await flushPromises();
    expect(w.find("[data-role='paper-error']").text()).toContain("找不到这个编号");
  });

  it("imports a paper with the chosen folder and emits it on open", async () => {
    const w = mountDialog();
    await w.find("[data-role='paper-input']").setValue("https://arxiv.org/abs/2310.06825");
    await w.find("[data-action='probe-paper']").trigger("click");
    await flushPromises();
    await w.find("[data-role='paper-base']").setValue("/papers");
    await w.find("[data-action='import-paper']").trigger("click");
    await flushPromises();

    expect(importPaper).toHaveBeenCalledWith("https://arxiv.org/abs/2310.06825", "/papers");
    const summary = w.find('[data-role="import-summary"]');
    expect(summary.exists()).toBe(true);
    expect(summary.text()).toContain("Mistral 7B");
    expect(summary.text()).toContain("12 页");
    expect(summary.text()).toContain("1 章 5 节");
    expect(w.emitted("added")).toBeUndefined();

    await w.find('[data-action="open-imported-course"]').trigger("click");
    expect(w.emitted("added")?.[0]).toEqual([PAPER]);
    expect(w.find('[data-role="import-summary"]').exists()).toBe(false);
  });

  it("switches to the local PDF tab and imports a chosen file", async () => {
    open.mockResolvedValue("/papers/attention.pdf");
    const w = mountDialog();
    const tab = w.find('[data-action="paper-tab-local"]');
    expect(tab.text()).toBe("本地 PDF");
    await tab.trigger("click");
    // the arXiv form is gone, the local one is showing
    expect(w.find('[data-role="paper-input"]').exists()).toBe(false);
    expect(w.find('[data-action="pick-local-pdf"]').exists()).toBe(true);

    await w.find('[data-action="pick-local-pdf"]').trigger("click");
    await flushPromises();
    expect(open).toHaveBeenCalledWith({
      multiple: false,
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    expect(w.find('[data-role="local-pdf-name"]').text()).toBe("attention.pdf");

    await w.find('[data-role="paper-base"]').setValue("/papers");
    await w.find('[data-action="import-local-paper"]').trigger("click");
    await flushPromises();
    expect(importLocalPaper).toHaveBeenCalledWith("/papers/attention.pdf", "/papers");
    const summary = w.find('[data-role="import-summary"]');
    expect(summary.text()).toContain("Attention Is All You Need");
  });

  it("keeps the import button disabled until a file is picked", async () => {
    const w = mountDialog();
    await w.find('[data-action="paper-tab-local"]').trigger("click");
    expect(w.find('[data-action="import-local-paper"]').attributes("disabled")).toBeDefined();
  });

  it("shows the backend error when the local file is not a PDF", async () => {
    open.mockResolvedValue("/papers/notes.txt");
    importLocalPaper.mockRejectedValue(new Error("只支持 PDF 文件"));
    const w = mountDialog();
    await w.find('[data-action="paper-tab-local"]').trigger("click");
    await w.find('[data-action="pick-local-pdf"]').trigger("click");
    await flushPromises();
    await w.find('[data-action="import-local-paper"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="paper-error"]').text()).toBe("只支持 PDF 文件");
  });

  it("emits close from the ✕ and from the backdrop", async () => {
    const w = mountDialog();
    await w.find('[data-action="close-add-paper"]').trigger("click");
    await w.find("[data-add-paper-dialog]").trigger("click");
    expect(w.emitted("close")).toHaveLength(2);
  });
});
