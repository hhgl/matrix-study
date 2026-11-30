import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import DerivationPanel from "./DerivationPanel.vue";
import { useDerivationsStore } from "../stores/derivations";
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
    videoTime: 65,
    section: null,
    pdfPage: null,
    imagePath: "data/derivations/d-1.png",
    imageFingerprint: "abc",
    title: "大数律",
    summary: "",
    steps: [{ text: "第一步", latex: "x = 1" }],
    symbols: [],
    result: "",
    confidence: "medium",
    model: "m",
    createdAt: 1,
    ...overrides,
  };
}

describe("DerivationPanel", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("shows how to capture when there is nothing yet", () => {
    const wrapper = mount(DerivationPanel);
    expect(wrapper.find('[data-role="derivation-empty"]').exists()).toBe(true);
    expect(wrapper.text()).toContain("截取当前帧");
  });

  it("renders stored cards", async () => {
    const store = useDerivationsStore();
    store.bindBackend({
      analyzeFrame: vi.fn(),
      listDerivations: vi.fn().mockResolvedValue([sample()]),
      deleteDerivation: vi.fn(),
    });
    await store.load("demo");
    const wrapper = mount(DerivationPanel);
    expect(wrapper.findAll("[data-derivation-id]")).toHaveLength(1);
    expect(wrapper.text()).toContain("大数律");
  });

  it("shows the pending placeholder while analysing and the error banner on failure", async () => {
    const store = useDerivationsStore();
    let reject: (e: Error) => void = () => {};
    store.bindBackend({
      analyzeFrame: vi.fn(
        () => new Promise<Derivation>((_, rej) => (reject = rej)),
      ),
      listDerivations: vi.fn().mockResolvedValue([]),
      deleteDerivation: vi.fn(),
    });
    const wrapper = mount(DerivationPanel);
    const running = store.analyze({
      courseId: "demo",
      episodeId: "p01",
      videoTime: 65,
      imageBase64: "cG5n",
    });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-role="derivation-pending"]').exists()).toBe(true);

    reject(new Error("模型不支持图片"));
    await running;
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-role="derivation-error"]').text()).toContain("模型不支持图片");
    await wrapper.find('[data-action="retry-derivation"]').trigger("click");
    expect(wrapper.emitted("retry")).toBeTruthy();
  });

  it("forwards jump and ask events from a card", async () => {
    const store = useDerivationsStore();
    store.bindBackend({
      analyzeFrame: vi.fn(),
      listDerivations: vi.fn().mockResolvedValue([sample()]),
      deleteDerivation: vi.fn(),
    });
    await store.load("demo");
    const wrapper = mount(DerivationPanel);
    wrapper.findComponent({ name: "DerivationCard" });
    const card = wrapper.find("[data-derivation-id]");
    await card.find('[data-action="jump"]').trigger("click");
    expect(wrapper.emitted("jump")?.[0]).toEqual([65, null]);
    await card.find('[data-action="ask"]').trigger("click");
    expect(wrapper.emitted("ask")).toBeTruthy();
  });
});

describe("DerivationPanel cancellation", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("offers a cancel button while a frame is in flight and emits cancel", async () => {
    const wrapper = mount(DerivationPanel);
    const store = useDerivationsStore();
    store.pending = { episodeId: "p01", videoTime: 65, previewUrl: "", startedAt: 1 };
    await wrapper.vm.$nextTick();
    const button = wrapper.find('[data-action="cancel-derivation"]');
    expect(button.exists()).toBe(true);
    await button.trigger("click");
    expect(wrapper.emitted("cancel")).toHaveLength(1);
  });
});
