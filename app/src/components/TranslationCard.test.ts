import { describe, it, expect, vi } from "vitest";
import { mount } from "@vue/test-utils";
import TranslationCard from "./TranslationCard.vue";

describe("TranslationCard", () => {
  it("shows a spinner-ish label while translating", () => {
    const w = mount(TranslationCard, { props: { status: "loading", text: "" } });
    expect(w.find('[data-role="translation-loading"]').text()).toContain("翻译中");
    expect(w.find('[data-role="translation-text"]').exists()).toBe(false);
  });

  it("renders the translated text and copies it", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    const w = mount(TranslationCard, { props: { status: "ready", text: "滑动窗口注意力" } });
    expect(w.find('[data-role="translation-text"]').text()).toBe("滑动窗口注意力");

    await w.find('[data-action="copy-translation"]').trigger("click");
    expect(writeText).toHaveBeenCalledWith("滑动窗口注意力");
    expect(w.find('[data-action="copy-translation"]').text()).toBe("已复制");
  });

  it("surfaces an error message", () => {
    const w = mount(TranslationCard, { props: { status: "error", text: "连接超时" } });
    expect(w.find('[data-role="translation-error"]').text()).toBe("连接超时");
  });

  it("falls back to a generic error when the message is empty", () => {
    const w = mount(TranslationCard, { props: { status: "error", text: "" } });
    expect(w.find('[data-role="translation-error"]').text()).toContain("翻译失败");
  });
});
