import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount } from "@vue/test-utils";
import ModelPicker from "./ModelPicker.vue";
import { useLlmConfig, resetLlmConfigState } from "../composables/useLlmConfig";
import type { LlmConfig, ModelOption } from "../api";

const CONFIG: LlmConfig = {
  providerName: "火山",
  baseUrl: "https://ark/api",
  model: "ark-code-latest",
  hasToken: true,
  vision: true,
};

const MODELS: ModelOption[] = [
  { id: "ark::ark-code-latest", providerId: "ark", providerName: "火山", model: "ark-code-latest", vision: true, source: "ccswitch" },
  { id: "mm::MiniMax-M3.1-Flash", providerId: "mm", providerName: "MiniMax", model: "MiniMax-M3.1-Flash", vision: false, source: "ccswitch" },
  { id: "manual::glm-4v", providerId: "manual", providerName: "手动配置", model: "glm-4v", vision: true, source: "manual" },
];

const getLlmConfig = vi.fn();
const listModels = vi.fn();
const selectModel = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    getLlmConfig: (...a: unknown[]) => getLlmConfig(...a),
    listModels: (...a: unknown[]) => listModels(...a),
    selectModel: (...a: unknown[]) => selectModel(...a),
    reloadLlmConfig: vi.fn(),
  };
});

beforeEach(async () => {
  resetLlmConfigState();
  getLlmConfig.mockReset().mockResolvedValue(CONFIG);
  listModels.mockReset().mockResolvedValue(MODELS);
  selectModel.mockReset().mockResolvedValue({ ...CONFIG, model: "MiniMax-M3.1-Flash" });
  // App.vue loads the config on mount; the picker itself only loads the catalog.
  await useLlmConfig().load();
});

describe("ModelPicker", () => {
  it("shows the active model and vision state", async () => {
    const w = mount(ModelPicker);
    await vi.waitFor(() => expect(listModels).toHaveBeenCalled());
    expect(w.find("[data-action='open-model-picker']").text()).toContain("ark-code-latest");
    expect(w.text()).toContain("视觉");
  });

  it("groups the catalog by provider and marks the current model", async () => {
    const w = mount(ModelPicker);
    await vi.waitFor(() => expect(listModels).toHaveBeenCalled());
    await w.find("[data-action='open-model-picker']").trigger("click");
    expect(w.text()).toContain("火山");
    expect(w.text()).toContain("MiniMax");
    expect(w.text()).toContain("手动配置");
    const selected = w.findAll(".option.selected");
    expect(selected.length).toBe(1);
    expect(selected[0].text()).toContain("ark-code-latest");
  });

  it("switches the model through the backend when an option is clicked", async () => {
    const w = mount(ModelPicker);
    await vi.waitFor(() => expect(listModels).toHaveBeenCalled());
    await w.find("[data-action='open-model-picker']").trigger("click");
    await w.find("[data-model-id='mm::MiniMax-M3.1-Flash']").trigger("click");
    expect(selectModel).toHaveBeenCalledWith({
      providerId: "mm",
      model: "MiniMax-M3.1-Flash",
    });
    // menu closes after choosing
    expect(w.find("[data-model-menu]").exists()).toBe(false);
  });

  it("can fall back to following ccSwitch again", async () => {
    const w = mount(ModelPicker);
    await vi.waitFor(() => expect(listModels).toHaveBeenCalled());
    await w.find("[data-action='open-model-picker']").trigger("click");
    await w.find("[data-action='follow-ccswitch']").trigger("click");
    expect(selectModel).toHaveBeenCalledWith(null);
  });

  it("closes on Escape", async () => {
    const w = mount(ModelPicker);
    await vi.waitFor(() => expect(listModels).toHaveBeenCalled());
    await w.find("[data-action='open-model-picker']").trigger("click");
    expect(w.find("[data-model-menu]").exists()).toBe(true);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await w.vm.$nextTick();
    expect(w.find("[data-model-menu]").exists()).toBe(false);
  });
});
