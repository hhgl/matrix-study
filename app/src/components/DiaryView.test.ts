import { describe, it, expect, beforeEach, vi } from "vitest";
import { defineComponent } from "vue";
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

/// The real DiaryEditor mounts Milkdown/Crepe, which does not work under
/// happy-dom; the tests drive this faithful stub instead (same props,
/// emits and exposed prependMarkdown contract).
vi.mock("./DiaryEditor.vue", () => ({
  default: defineComponent({
    name: "DiaryEditor",
    props: {
      modelValue: { type: String, default: "" },
      date: { type: String, required: true },
      assetsDir: { type: String, default: "" },
      placeholder: { type: String, default: "" },
    },
    emits: ["update:modelValue", "save", "image-error"],
    methods: {
      prependMarkdown(text: string) {
        this.$emit("update:modelValue", `${text}${this.modelValue}`);
      },
    },
    template: `
      <div>
        <textarea
          data-diary-editor
          :value="modelValue"
          @input="$emit('update:modelValue', $event.target.value)"
        />
        <button data-diary-editor-save @click="$emit('save')" />
        <button data-diary-editor-image-error @click="$emit('image-error', '磁盘已满')" />
      </div>
    `,
  }),
}));

import {
  listDiaryMonth,
  readDiary,
  saveDiary,
  diaryAssetsDir,
  todayDiaryDraft,
} from "../api";
import DiaryEditor from "./DiaryEditor.vue";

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

  it("wires the rich editor to the loaded entry, day and assets dir", async () => {
    vi.mocked(readDiary).mockResolvedValue(doc(TODAY, "今天的思考"));
    const wrapper = await mountView();
    const editor = wrapper.findComponent(DiaryEditor);
    expect(editor.props("modelValue")).toBe("今天的思考");
    expect(editor.props("date")).toBe(TODAY);
    expect(editor.props("assetsDir")).toBe(
      "/Users/u/Documents/MatrixStudy-Diary/assets",
    );
    expect((wrapper.find("[data-diary-editor]").element as HTMLTextAreaElement).value).toBe(
      "今天的思考",
    );
    wrapper.unmount();
  });

  it("saves mood, tags and body through saveDiary", async () => {
    const wrapper = await mountView();
    await wrapper.find("[data-diary-editor]").setValue("写点什么");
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

  it("inserts the today recap draft at the top of the editor", async () => {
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

  it("saves when the editor reports ⌘S", async () => {
    const wrapper = await mountView();
    await wrapper.find("[data-diary-editor]").setValue("快捷键保存");
    await wrapper.find("[data-diary-editor-save]").trigger("click");
    await flushPromises();
    expect(saveDiary).toHaveBeenCalledWith(
      expect.objectContaining({ date: TODAY, body: "快捷键保存" }),
    );
    wrapper.unmount();
  });

  it("surfaces image upload failures in the status line", async () => {
    const wrapper = await mountView();
    await wrapper.find("[data-diary-editor-image-error]").trigger("click");
    expect(wrapper.find("[data-diary-status]").text()).toContain("图片保存失败");
    expect(wrapper.find("[data-diary-status]").text()).toContain("磁盘已满");
    wrapper.unmount();
  });
});
