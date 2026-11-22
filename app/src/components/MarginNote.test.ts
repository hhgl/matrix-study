import { describe, it, expect, vi } from "vitest";
import { mount } from "@vue/test-utils";
import MarginNote from "./MarginNote.vue";

describe("MarginNote", () => {
  it("shows progress while the annotation is generated", () => {
    const w = mount(MarginNote, {
      props: { status: "loading", translation: "", explanation: "" },
    });
    expect(w.find('[data-role="annotation-loading"]').exists()).toBe(true);
  });

  it("renders translation and explanation", () => {
    const w = mount(MarginNote, {
      props: {
        status: "ready",
        translation: "滑动窗口注意力",
        explanation: "一种降低 KV 缓存占用的注意力变体。",
      },
    });
    expect(w.find('[data-role="annotation-translation"]').text()).toBe("滑动窗口注意力");
    expect(w.find('[data-role="annotation-explanation"]').text()).toContain("KV");
  });

  it("copies both parts to the clipboard", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释" },
    });
    await w.find('[data-action="copy-annotation"]').trigger("click");
    expect(writeText).toHaveBeenCalledWith("译文\n\n解释");
  });

  it("pins and unpins through the header button", async () => {
    const w = mount(MarginNote, {
      props: { status: "ready", translation: "译文", explanation: "解释" },
    });
    await w.find('[data-action="pin-note"]').trigger("click");
    expect(w.emitted("pin")).toHaveLength(1);
    await w.setProps({ pinned: true });
    expect(w.find('[data-action="pin-note"]').text()).toBe("已钉住");
    await w.find('[data-action="pin-note"]').trigger("click");
    expect(w.emitted("unpin")).toHaveLength(1);
  });

  it("surfaces errors and can be closed", async () => {
    const w = mount(MarginNote, {
      props: { status: "error", translation: "连接超时", explanation: "" },
    });
    expect(w.find('[data-role="annotation-error"]').text()).toBe("连接超时");
    await w.find('[data-action="close-note"]').trigger("click");
    expect(w.emitted("close")).toHaveLength(1);
  });
});
