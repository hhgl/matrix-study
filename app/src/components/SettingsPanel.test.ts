import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount } from "@vue/test-utils";
import SettingsPanel from "./SettingsPanel.vue";
import { resetLlmConfigState } from "../composables/useLlmConfig";

const saveMock = vi.fn();
const testMock = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    saveManualOverride: (...a: unknown[]) => saveMock(...a),
    testLlmConnection: (...a: unknown[]) => testMock(...a),
    getLlmConfig: vi.fn(),
    listModels: vi.fn(() => Promise.resolve([])),
  };
});

const CURRENT = {
  providerName: "MiniMax",
  baseUrl: "https://api.minimaxi.com/anthropic",
  model: "MiniMax-M3.1-Flash",
  hasToken: true,
  vision: false,
};

function mountPanel() {
  return mount(SettingsPanel, { props: { current: CURRENT, visible: true } });
}

beforeEach(() => {
  resetLlmConfigState();
  saveMock.mockReset().mockResolvedValue(CURRENT);
  testMock.mockReset().mockResolvedValue("ark-code-latest 可用（输入 42 tokens）");
});

describe("SettingsPanel", () => {
  it("applies the selected appearance separately from model settings", async () => {
    const w = mountPanel();
    await w.get('input[name="color-theme"][value="warm"]').setValue(true);
    expect(w.emitted("update:theme")).toEqual([["warm"]]);
    expect(saveMock).not.toHaveBeenCalled();
  });

  it("shows the currently resolved provider", () => {
    const w = mountPanel();
    expect(w.find("[data-role='current-model']").text()).toContain("MiniMax");
    expect(w.find("[data-role='current-model']").text()).toContain("MiniMax-M3.1-Flash");
  });

  it("refuses to save an enabled override without a token", async () => {
    const w = mountPanel();
    await w.find("[data-role='override-enabled']").setValue(true);
    await w.find("[data-role='override-baseurl']").setValue("https://ark/api");
    await w.find("[data-role='override-model']").setValue("ark-code-latest");
    await w.find("[data-action='save-override']").trigger("click");
    expect(saveMock).not.toHaveBeenCalled();
    expect(w.find("[data-role='settings-error']").text()).toContain("token");
  });

  it("saves a complete override and reports success", async () => {
    const w = mountPanel();
    await w.find("[data-role='override-enabled']").setValue(true);
    await w.find("[data-role='override-baseurl']").setValue("https://ark/api");
    await w.find("[data-role='override-model']").setValue("ark-code-latest");
    await w.find("[data-role='override-token']").setValue("secret");
    await w.find("[data-action='save-override']").trigger("click");
    expect(saveMock).toHaveBeenCalledWith({
      enabled: true,
      baseUrl: "https://ark/api",
      model: "ark-code-latest",
      token: "secret",
      vision: false,
      providerName: "",
    });
    await vi.waitFor(() =>
      expect(w.find("[data-role='settings-message']").exists()).toBe(true),
    );
    expect(w.find("[data-role='settings-message']").text()).toContain("已保存");
  });

  it("tests the override and shows the result", async () => {
    const w = mountPanel();
    await w.find("[data-role='override-enabled']").setValue(true);
    await w.find("[data-role='override-baseurl']").setValue("https://ark/api");
    await w.find("[data-role='override-model']").setValue("ark-code-latest");
    await w.find("[data-role='override-token']").setValue("secret");
    await w.find("[data-action='test-connection']").trigger("click");
    expect(testMock).toHaveBeenCalled();
    await vi.waitFor(() =>
      expect(w.find("[data-role='settings-message']").exists()).toBe(true),
    );
    expect(w.find("[data-role='settings-message']").text()).toContain("可用");
  });

  it("shows the server error when the connection test fails", async () => {
    testMock.mockRejectedValue(new Error("HTTP 401: API key format is incorrect"));
    const w = mountPanel();
    await w.find("[data-action='test-connection']").trigger("click");
    await vi.waitFor(() =>
      expect(w.find("[data-role='settings-error']").exists()).toBe(true),
    );
    expect(w.find("[data-role='settings-error']").text()).toContain("401");
  });
});
