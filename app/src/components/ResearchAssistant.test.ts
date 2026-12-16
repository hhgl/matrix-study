import { describe, it, expect, beforeEach, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import ResearchAssistant from "./ResearchAssistant.vue";
import type { Course, ResearchConversation, ResearchRequest, SkillCatalog } from "../api";

const askMock = vi.fn();
const loadHistoryMock = vi.fn();
const listSkillsMock = vi.fn();
const listMindsMock = vi.fn();
const deleteMindMock = vi.fn();

const CATALOG: SkillCatalog = {
  skills: [
    {
      id: "nature-paper-xray",
      name: "Nature Paper X-Ray",
      description: "深读协议",
      root: "nature-paper-xray",
      path: "skills/nature-paper-xray/SKILL.md",
      hasManifest: true,
      requiresScripts: false,
      loadable: true,
      disabled: false,
      warnings: [],
    },
  ],
  issues: [],
  root: "/app/skills",
  source: "/home/.claude/skills",
};

const PAPER: Course = {
  id: "paper-demo",
  kind: "paper",
  title: "Mistral 7B",
  instructor: "",
  path: "/papers/mistral",
  dataDir: "/papers/mistral/data",
  transcriptDir: null,
  pageOffset: 0,
};

const CONVERSATION: ResearchConversation = {
  id: "conv-1",
  title: "这篇论文的方法？",
  notebookId: null,
  sourceIds: ["paper-demo"],
  turns: [
    {
      id: "turn-1",
      question: "这篇论文的方法？",
      mode: "closeReading",
      sourceIds: ["paper-demo"],
      skill: "nature-paper-xray",
      agent: true,
      steps: [
        { kind: "skill", name: "load_skill", input: "nature-paper-xray", summary: "已加载技能 nature-paper-xray" },
        { kind: "tool", name: "read_section", input: "S1 §2", summary: "已读第 2 节" },
      ],
      text: "论文采用滑动窗口注意力 [S1]。",
      citations: [
        { label: "S1", sourceId: "paper-demo", title: "Mistral 7B", page: 2, section: "2", excerpt: "Sliding window attention." },
      ],
      unavailable: [],
    },
  ],
};

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    askResearch: (...a: unknown[]) => askMock(...a),
    loadResearchHistory: (...a: unknown[]) => loadHistoryMock(...a),
    loadPaperNotebooks: vi.fn(() => Promise.resolve([])),
    listNotebookLmNotebooks: vi.fn(() => Promise.resolve([])),
    listSkills: (...a: unknown[]) => listSkillsMock(...a),
    listAgentMemories: (...a: unknown[]) => listMindsMock(...a),
    deleteAgentMemory: (...a: unknown[]) => deleteMindMock(...a),
    getLlmConfig: vi.fn(() => new Promise(() => {})),
    listModels: vi.fn(() => Promise.resolve([])),
  };
});

function mountAssistant() {
  return mount(ResearchAssistant, {
    props: { courses: [PAPER] },
    attachTo: document.body,
  });
}

beforeEach(() => {
  setActivePinia(createPinia());
  localStorage.clear();
  askMock.mockReset().mockResolvedValue(CONVERSATION);
  loadHistoryMock.mockReset().mockResolvedValue([]);
  listSkillsMock.mockReset().mockResolvedValue(CATALOG);
  listMindsMock.mockReset().mockResolvedValue([]);
  deleteMindMock.mockReset().mockResolvedValue(true);
});

describe("ResearchAssistant skills", () => {
  it("sends the picked skill and renders the agent steps of the answer", async () => {
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { setSources: (ids: string[], topic?: string, q?: string, mode?: string) => void };
    assistant.setSources(["paper-demo"], undefined, "这篇论文的方法？", "closeReading");
    await flushPromises();
    await w.get('[data-role="skill-select"]').setValue("nature-paper-xray");
    await w.get("textarea").setValue("这篇论文的方法？");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    const sent = askMock.mock.calls[0][0] as ResearchRequest;
    expect(sent.skill).toBe("nature-paper-xray");
    expect(sent.agent).toBe(true);
    expect(sent.mode).toBe("closeReading");
    expect(w.find('[data-role="agent-steps"]').exists()).toBe(true);
    expect(w.find('[data-role="agent-steps"]').text()).toContain("read_section");
    w.unmount();
  });

  it("restores the skill of a past turn when retrying it", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await w.get(".history nav button").trigger("click");
    await flushPromises();
    expect((w.get('[data-role="skill-select"]').element as HTMLSelectElement).value).toBe("nature-paper-xray");
    w.unmount();
  });
});

describe("ResearchAssistant memory", () => {
  it("shows the long-term memory count and lets the user review and delete memories", async () => {
    const withMemory: ResearchConversation = {
      ...CONVERSATION,
      turns: [{ ...CONVERSATION.turns[0], context: { documents: 1, passages: 3, notes: 0, memories: 2 } }],
    };
    loadHistoryMock.mockResolvedValue([withMemory]);
    listMindsMock.mockResolvedValue([{
      id: "mem-1", scope: "conversation:conv-1", title: "术语约定", content: "sliding window = 滑动窗口",
      sourceIds: ["paper-demo"], createdAt: 1, updatedAt: 2,
    }]);
    const w = mountAssistant();
    await flushPromises();
    await w.get('aside.history nav button').trigger("click");
    await flushPromises();
    expect(w.text()).toContain("2 条长期记忆");
    await w.get('[data-role="memory-toggle"]').trigger("click");
    await flushPromises();
    const panel = w.get('[data-role="memory-panel"]');
    expect(panel.text()).toContain("术语约定");
    await panel.get('[data-action="delete-memory"]').trigger("click");
    await flushPromises();
    expect(deleteMindMock).toHaveBeenCalledWith("mem-1");
    expect(w.find('[data-role="memory-item"]').exists()).toBe(false);
    w.unmount();
  });
});
