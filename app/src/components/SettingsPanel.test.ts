import { describe, it, expect, beforeEach, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import SettingsPanel from "./SettingsPanel.vue";
import { resetLlmConfigState } from "../composables/useLlmConfig";

const saveMock = vi.fn();
const testMock = vi.fn();
const listSkillsMock = vi.fn();
const setSkillEnabledMock = vi.fn();
const syncSkillsMock = vi.fn();

const SKILL_CATALOG = {
  skills: [
    {
      id: "nature-paper-xray",
      name: "Nature Paper X-Ray",
      description: "把论文读穿",
      version: "1.0.0",
      root: "nature-paper-xray",
      path: "skills/nature-paper-xray/SKILL.md",
      hasManifest: true,
      requiresScripts: false,
      loadable: true,
      disabled: false,
      warnings: [],
    },
    {
      id: "nature-paper-card",
      name: "Nature Paper Card",
      description: "需要脚本",
      root: "nature-paper-card",
      path: "skills/nature-paper-card/SKILL.md",
      hasManifest: true,
      requiresScripts: true,
      loadable: false,
      disabled: false,
      warnings: ["需要脚本"],
    },
  ],
  issues: [],
  root: "/app/skills",
  source: "/home/.claude/skills",
};

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    saveManualOverride: (...a: unknown[]) => saveMock(...a),
    testLlmConnection: (...a: unknown[]) => testMock(...a),
    getLlmConfig: vi.fn(),
    listModels: vi.fn(() => Promise.resolve([])),
    listSkills: (...a: unknown[]) => listSkillsMock(...a),
    setSkillEnabled: (...a: unknown[]) => setSkillEnabledMock(...a),
    syncSkills: (...a: unknown[]) => syncSkillsMock(...a),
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
  setActivePinia(createPinia());
  resetLlmConfigState();
  saveMock.mockReset().mockResolvedValue(CURRENT);
  testMock.mockReset().mockResolvedValue("ark-code-latest 可用（输入 42 tokens）");
  listSkillsMock.mockReset().mockResolvedValue(SKILL_CATALOG);
  setSkillEnabledMock.mockReset().mockResolvedValue(SKILL_CATALOG);
  syncSkillsMock.mockReset().mockResolvedValue({
    source: "/home/.claude/skills",
    dest: "/app/skills",
    skills: 23,
    files: 180,
    bytes: 1024,
    issues: [],
  });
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

  it("lists the skill library and toggles a loadable skill", async () => {
    const w = mountPanel();
    await flushPromises();
    const items = w.findAll("[data-role='skill-list'] .skill-item");
    expect(items).toHaveLength(2);
    expect(w.find("[data-role='skills-root']").text()).toContain("/app/skills");
    expect(w.find("[data-role='skills-source']").text()).toContain("/home/.claude/skills");
    const toggle = w.get("[data-skill-id='nature-paper-xray'] [data-role='skill-toggle']");
    await toggle.setValue(false);
    expect(setSkillEnabledMock).toHaveBeenCalledWith("nature-paper-xray", false);
    const blocked = w.get("[data-skill-id='nature-paper-card'] [data-role='skill-toggle']");
    expect(blocked.attributes("disabled")).toBeDefined();
  });

  it("copies a source directory into the in-app skills copy", async () => {
    const w = mountPanel();
    await flushPromises();
    const input = w.get("[data-role='skill-source']");
    expect((input.element as HTMLInputElement).value).toBe("/home/.claude/skills");
    await input.setValue("/other/skills");
    await w.get("[data-action='sync-skills']").trigger("click");
    await flushPromises();
    expect(syncSkillsMock).toHaveBeenCalledWith("/other/skills");
    expect(w.find("[data-role='skills-message']").text()).toContain("23 个技能");
  });
});
