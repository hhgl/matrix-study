import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import DiaryView from "./DiaryView.vue";
import { todayIso, shiftDay } from "../lib/diary";
import type { DiaryDaySummary, DiaryDocument } from "../api";

vi.mock("../api", () => ({
  listDiaryMonth: vi.fn(),
  readDiary: vi.fn(),
  saveDiary: vi.fn(),
  saveDiaryImage: vi.fn(),
  diaryAssetsDir: vi.fn(),
  toAssetUrl: vi.fn((p: string) => `asset://test/${encodeURIComponent(p)}`),
  todayDiaryDraft: vi.fn(),
}));

import {
  listDiaryMonth,
  readDiary,
  saveDiary,
  saveDiaryImage,
  diaryAssetsDir,
  todayDiaryDraft,
} from "../api";

const TODAY = todayIso();
const YESTERDAY = shiftDay(TODAY, -1);

function summary(date: string, title = "有内容"): DiaryDaySummary {
  return { date, title, mood: null, tags: [], words: 10 };
}

function doc(date: string, bodyText: string): DiaryDocument {
  return { date, mood: "好", tags: ["论文"], body: bodyText, mtimeNs: 123 };
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(listDiaryMonth).mockResolvedValue([]);
  vi.mocked(readDiary).mockResolvedValue(null);
  vi.mocked(saveDiary).mockImplementation(async (input) =>
    doc(input.date, input.body),
  );
  vi.mocked(saveDiaryImage).mockResolvedValue({
    relativePath: "assets/2026-12-21-1f2a3b.png",
  });
  vi.mocked(diaryAssetsDir).mockResolvedValue(
    "/Users/u/Documents/MatrixStudy-Diary/assets",
  );
  vi.mocked(todayDiaryDraft).mockResolvedValue("");
});

async function mountView() {
  const wrapper = mount(DiaryView);
  await flushPromises();
  return wrapper;
}

describe("DiaryView", () => {
  it("renders the month calendar and marks written days", async () => {
    vi.mocked(listDiaryMonth).mockImplementation(async (month: string) =>
      month === TODAY.slice(0, 7) ? [summary(TODAY), summary(YESTERDAY)] : [],
    );
    const wrapper = await mountView();
    expect(wrapper.find("[data-diary-month-label]").text()).toContain(
      Number(TODAY.slice(0, 4)).toString(),
    );
    expect(wrapper.find(`[data-diary-day="${TODAY}"]`).classes()).toContain("filled");
    expect(wrapper.find(`[data-diary-day="${YESTERDAY}"]`).classes()).toContain(
      "filled",
    );
    // streak: today + yesterday written → 连续 2 天
    expect(wrapper.find("[data-diary-streak]").text()).toContain("连续 2 天");
    wrapper.unmount();
  });

  it("loads an existing entry into the editor", async () => {
    vi.mocked(readDiary).mockResolvedValue(doc(TODAY, "今天的思考"));
    const wrapper = await mountView();
    expect(wrapper.find("[data-diary-editor]").element as HTMLTextAreaElement).toBeTruthy();
    expect(
      (wrapper.find("[data-diary-editor]").element as HTMLTextAreaElement).value,
    ).toBe("今天的思考");
    expect(wrapper.find("[data-diary-mood]").element as HTMLSelectElement).toBeTruthy();
    wrapper.unmount();
  });

  it("saves mood, tags and body through saveDiary", async () => {
    const wrapper = await mountView();
    const editor = wrapper.find("[data-diary-editor]");
    await editor.setValue("写点什么");
    await wrapper.find("[data-diary-tags]").setValue("V2X, 强化学习");
    await wrapper.find("[data-diary-mood]").setValue("好");
    await wrapper.find("[data-diary-save]").trigger("click");
    await flushPromises();
    expect(saveDiary).toHaveBeenCalledWith(
      expect.objectContaining({
        date: TODAY,
        mood: "好",
        tags: ["V2X", "强化学习"],
        body: "写点什么",
        baseMtimeNs: null,
        force: false,
      }),
    );
    wrapper.unmount();
  });

  it("shows the conflict banner and forces an override", async () => {
    vi.mocked(readDiary).mockResolvedValue(doc(TODAY, "磁盘版"));
    const wrapper = await mountView();
    await wrapper.find("[data-diary-editor]").setValue("我的新版本");
    vi.mocked(saveDiary).mockRejectedValueOnce(
      "日记 2026-12-21 在磁盘上已被外部修改……",
    );
    await wrapper.find("[data-diary-save]").trigger("click");
    await flushPromises();
    expect(wrapper.find("[data-diary-conflict]").exists()).toBe(true);
    await wrapper.find("[data-diary-force]").trigger("click");
    await flushPromises();
    expect(saveDiary).toHaveBeenLastCalledWith(
      expect.objectContaining({ force: true, body: "我的新版本" }),
    );
    expect(wrapper.find("[data-diary-conflict]").exists()).toBe(false);
    wrapper.unmount();
  });

  it("inserts the today recap draft", async () => {
    vi.mocked(todayDiaryDraft).mockResolvedValue("> **今日学习回顾**");
    const wrapper = await mountView();
    expect(wrapper.find("[data-diary-draft]").exists()).toBe(true);
    await wrapper.find("[data-diary-draft]").trigger("click");
    expect(
      (wrapper.find("[data-diary-editor]").element as HTMLTextAreaElement).value,
    ).toContain("**今日学习回顾**");
    wrapper.unmount();
  });

  it("switches days and autosaves dirty edits", async () => {
    const other = shiftDay(TODAY, -2);
    vi.mocked(listDiaryMonth).mockImplementation(async (month: string) =>
      month === TODAY.slice(0, 7) ? [summary(TODAY), summary(other)] : [],
    );
    vi.mocked(readDiary).mockImplementation(async (date: string) =>
      date === TODAY ? doc(TODAY, "旧文") : null,
    );
    const wrapper = await mountView();
    await wrapper.find("[data-diary-editor]").setValue("未保存的草稿");
    await wrapper.find(`[data-diary-day="${other}"]`).trigger("click");
    await flushPromises();
    // autosave fired with the old day's body, then the new (empty) entry loaded
    expect(saveDiary).toHaveBeenCalledWith(
      expect.objectContaining({ date: TODAY, body: "未保存的草稿" }),
    );
    expect(
      (wrapper.find("[data-diary-editor]").element as HTMLTextAreaElement).value,
    ).toBe("");
    wrapper.unmount();
  });

  describe("image paste", () => {
    function pasteEvent(images: unknown[], text = false): Record<string, unknown> {
      const items = [
        ...(text ? [{ kind: "string", type: "text/plain" }] : []),
        ...images,
      ];
      return { clipboardData: { items } };
    }

    function pngItem(): unknown {
      return {
        kind: "file",
        type: "image/png",
        getAsFile: () =>
          new File([new Uint8Array([1, 2, 3])], "shot.png", { type: "image/png" }),
      };
    }

    /// blob.arrayBuffer() resolves on a macrotask in happy-dom; give the
    /// paste handler's await chain a real turn before flushing microtasks.
    async function tick(): Promise<void> {
      await new Promise((r) => setTimeout(r, 0));
      await flushPromises();
    }

    it("uploads a pasted image and inserts the relative markdown at the caret", async () => {
      const wrapper = await mountView();
      const editor = wrapper.find("[data-diary-editor]");
      await editor.setValue("abc");
      (editor.element as HTMLTextAreaElement).setSelectionRange(1, 1);
      await editor.trigger("paste", pasteEvent([pngItem()]));
      await tick();
      expect(saveDiaryImage).toHaveBeenCalledWith({
        date: TODAY,
        imageBase64: btoa(String.fromCharCode(1, 2, 3)),
        ext: "png",
      });
      expect(
        (editor.element as HTMLTextAreaElement).value,
      ).toBe("a![](assets/2026-12-21-1f2a3b.png)\nbc");
      // insertion marks the entry dirty so ⌘S / day switch persists it
      expect(wrapper.find("[data-diary-save]").attributes("disabled")).toBeUndefined();
      wrapper.unmount();
    });

    it("falls through to the default behaviour for text-only pastes", async () => {
      const wrapper = await mountView();
      await wrapper.find("[data-diary-editor]").trigger("paste", pasteEvent([], true));
      await flushPromises();
      expect(saveDiaryImage).not.toHaveBeenCalled();
      wrapper.unmount();
    });

    it("reports upload failures in the status line", async () => {
      vi.mocked(saveDiaryImage).mockRejectedValueOnce("磁盘已满");
      const wrapper = await mountView();
      await wrapper
        .find("[data-diary-editor]")
        .trigger("paste", pasteEvent([pngItem()]));
      await tick();
      expect(wrapper.find("[data-diary-status]").text()).toContain("图片保存失败");
      expect(wrapper.find("[data-diary-status]").text()).toContain("磁盘已满");
      wrapper.unmount();
    });

    it("renders a thumbnail strip for the images referenced by the body", async () => {
      vi.mocked(readDiary).mockResolvedValue(
        doc(TODAY, "看图：\n\n![](assets/2026-12-21-a.png)\n\n![](assets/b.webp)"),
      );
      const wrapper = await mountView();
      const thumbs = wrapper.findAll("[data-diary-image]");
      expect(thumbs).toHaveLength(2);
      expect(thumbs[0].attributes("src")).toBe(
        `asset://test/${encodeURIComponent(
          "/Users/u/Documents/MatrixStudy-Diary/assets/assets/2026-12-21-a.png",
        )}`,
      );
      wrapper.unmount();
    });

    it("shows the freshly pasted image in the strip right away", async () => {
      const wrapper = await mountView();
      const editor = wrapper.find("[data-diary-editor]");
      await editor.trigger("paste", pasteEvent([pngItem()]));
      await tick();
      const thumbs = wrapper.findAll("[data-diary-image]");
      expect(thumbs).toHaveLength(1);
      expect(wrapper.find("[data-diary-images]").exists()).toBe(true);
      wrapper.unmount();
    });
  });
});
