import { describe, it, expect, beforeEach, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import SettingsPanel from "./SettingsPanel.vue";
import { resetLlmConfigState } from "../composables/useLlmConfig";

const saveMock = vi.fn();
const testMock = vi.fn();
const listPromptsMock = vi.fn();
const savePromptMock = vi.fn();
const listSkillsMock = vi.fn();
const setSkillEnabledMock = vi.fn();
const syncSkillsMock = vi.fn();
const getImageGenMock = vi.fn();
const saveImageGenMock = vi.fn();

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
    listPrompts: (...a: unknown[]) => listPromptsMock(...a),
    savePrompt: (...a: unknown[]) => savePromptMock(...a),
    listSkills: (...a: unknown[]) => listSkillsMock(...a),
    setSkillEnabled: (...a: unknown[]) => setSkillEnabledMock(...a),
    syncSkills: (...a: unknown[]) => syncSkillsMock(...a),
    getImageGenConfig: (...a: unknown[]) => getImageGenMock(...a),
    saveImageGenConfig: (...a: unknown[]) => saveImageGenMock(...a),
  };
});

const CURRENT = {
  providerName: "MiniMax",
  baseUrl: "https://api.minimaxi.com/anthropic",
  model: "MiniMax-M3.1-Flash",
  hasToken: true,
  vision: false,
};

const PROMPTS = [
  {
    key: "chat.base",
    label: "对话基础人设",
    value: "你是课程助教。",
    default: "你是课程助教。",
    custom: false,
  },
  {
    key: "research.system",
    label: "研究助手人设",
    value: "自定义研究人设",
    default: "默认研究人设",
    custom: true,
  },
];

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
  listPromptsMock.mockReset().mockResolvedValue(PROMPTS);
  savePromptMock.mockReset().mockResolvedValue(undefined);
  getImageGenMock.mockReset().mockRejectedValue(new Error("not configured"));
  saveImageGenMock.mockReset().mockResolvedValue(undefined);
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

  it("lists the prompt registry and marks custom overrides", async () => {
    const w = mountPanel();
    await flushPromises();
    const options = w.findAll("[data-role='prompt-select'] option");
    expect(options).toHaveLength(2);
    expect(options[1].text()).toContain("（自定义）");
    const editor = w.find("[data-role='prompt-editor']").element as HTMLTextAreaElement;
    expect(editor.value).toBe("你是课程助教。");
  });

  it("saves an edited prompt with surrounding whitespace trimmed", async () => {
    const w = mountPanel();
    await flushPromises();
    await w.find("[data-role='prompt-editor']").setValue("  新的提示词  ");
    await w.find("[data-action='save-prompt']").trigger("click");
    await flushPromises();
    expect(savePromptMock).toHaveBeenCalledWith("chat.base", "新的提示词");
    expect(w.find("[data-role='prompt-message']").text()).toContain("已保存");
  });

  it("reverts a custom prompt back to the default", async () => {
    const w = mountPanel();
    await flushPromises();
    await w.find("[data-role='prompt-select']").setValue("research.system");
    await w.find("[data-action='revert-prompt']").trigger("click");
    await flushPromises();
    expect(savePromptMock).toHaveBeenCalledWith("research.system", null);
    expect(w.find("[data-role='prompt-message']").text()).toContain("恢复默认");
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

  it("prefills image-gen settings from the saved config", async () => {
    getImageGenMock.mockResolvedValue({
      baseUrl: "https://api.example.com",
      apiKey: "sk-saved",
      model: "img-model-x",
      resolution: "2K",
      size: "4:3",
      quality: "medium",
    });
    const w = mountPanel();
    await flushPromises();
    expect((w.get("[data-role='imagegen-baseurl']").element as HTMLInputElement).value).toBe(
      "https://api.example.com",
    );
    expect((w.get("[data-role='imagegen-model']").element as HTMLInputElement).value).toBe(
      "img-model-x",
    );
    expect((w.get("[data-role='imagegen-key']").element as HTMLInputElement).value).toBe("sk-saved");
    expect((w.get("[data-role='imagegen-resolution']").element as HTMLInputElement).value).toBe("2K");
    expect((w.get("[data-role='imagegen-size']").element as HTMLInputElement).value).toBe("4:3");
    expect((w.get("[data-role='imagegen-quality']").element as HTMLInputElement).value).toBe("medium");
  });

  it("keeps defaults when no image-gen config exists and saves the entered key", async () => {
    getImageGenMock.mockRejectedValue(new Error("not configured"));
    const w = mountPanel();
    await flushPromises();
    expect((w.get("[data-role='imagegen-baseurl']").element as HTMLInputElement).value).toBe(
      "https://www.maizitech.ai",
    );
    await w.get("[data-role='imagegen-key']").setValue("sk-new");
    await w.get("[data-action='save-imagegen']").trigger("click");
    await flushPromises();
    expect(saveImageGenMock).toHaveBeenCalledWith({
      baseUrl: "https://www.maizitech.ai",
      apiKey: "sk-new",
      model: "gpt-image-2.6-sunburst-t",
      resolution: "2K",
      size: "16:9",
      quality: "high",
    });
    expect(w.get("[data-role='imagegen-message']").text()).toContain("已保存");
  });

  it("shows the save error when the image-gen config cannot be written", async () => {
    const w = mountPanel();
    await flushPromises();
    saveImageGenMock.mockRejectedValue(new Error("disk full"));
    await w.get("[data-role='imagegen-key']").setValue("sk-x");
    await w.get("[data-action='save-imagegen']").trigger("click");
    await flushPromises();
    expect(w.get("[data-role='imagegen-error']").text()).toContain("disk full");
  });

});
