import { describe, it, expect, beforeEach, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import ResearchAssistant from "./ResearchAssistant.vue";
import type { AgentStep, Course, PaperNotebook, ResearchConversation, ResearchProgress, ResearchRequest, SkillCatalog } from "../api";

const askMock = vi.fn();
const cancelMock = vi.fn();
const loadHistoryMock = vi.fn();
let progressHandlers: ((progress: ResearchProgress) => void)[] = [];
const listSkillsMock = vi.fn();
const listMindsMock = vi.fn();
const deleteMindMock = vi.fn();
const loadNotebooksMock = vi.fn();
const saveNoteMock = vi.fn();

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
      createdAt: Date.now(),
      mode: "closeReading",
      sourceIds: ["paper-demo"],
      skill: "nature-paper-xray",
      agent: true,
      steps: [
        { kind: "skill", name: "load_skill", input: "nature-paper-xray", summary: "已加载技能 nature-paper-xray" },
        { kind: "tool", name: "read_section", input: "S1 §2", summary: "已读第 2 节" },
      ],
      text: "论文采用滑动窗口注意力 [S1]。",
      suggestedQuestions: ["滑动窗口相比全局注意力省了多少显存？", "这个方法在长文档任务上效果如何？", "还有哪些模型用了同样的机制？"],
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
    cancelResearch: (...a: unknown[]) => cancelMock(...a),
    onResearchProgress: vi.fn(async (handler: (progress: ResearchProgress) => void) => {
      progressHandlers.push(handler);
      return () => undefined;
    }),
    loadResearchHistory: (...a: unknown[]) => loadHistoryMock(...a),
    loadPaperNotebooks: (...a: unknown[]) => loadNotebooksMock(...a),
    listNotebookLmNotebooks: vi.fn(() => Promise.resolve([])),
    listSkills: (...a: unknown[]) => listSkillsMock(...a),
    listAgentMemories: (...a: unknown[]) => listMindsMock(...a),
    deleteAgentMemory: (...a: unknown[]) => deleteMindMock(...a),
    getLlmConfig: vi.fn(() => new Promise(() => {})),
    listModels: vi.fn(() => Promise.resolve([])),
    saveResearchNote: (...a: unknown[]) => saveNoteMock(...a),
  };
});

function mountAssistant(
  paperGroups?: { id: string; name: string; paperIds: string[] }[],
  courses: Course[] = [PAPER],
) {
  return mount(ResearchAssistant, {
    props: { courses, paperGroups },
    attachTo: document.body,
  });
}

// The history selector is gone: a library's thread auto-opens on mount and
// on library switch, so "opening a conversation" is just awaiting restore.
async function openConversation(_w: ReturnType<typeof mountAssistant>, _id = "conv-1") {
  await flushPromises();
}

beforeEach(() => {
  setActivePinia(createPinia());
  localStorage.clear();
  progressHandlers = [];
  cancelMock.mockReset().mockResolvedValue(undefined);
  // Fresh clone per test: send() stamps groupId onto the resolved object,
  // and the fixture is shared module state.
  askMock.mockReset().mockResolvedValue(structuredClone(CONVERSATION));
  loadHistoryMock.mockReset().mockResolvedValue([]);
  listSkillsMock.mockReset().mockResolvedValue(CATALOG);
  listMindsMock.mockReset().mockResolvedValue([]);
  deleteMindMock.mockReset().mockResolvedValue(true);
  loadNotebooksMock.mockReset().mockResolvedValue([]);
  saveNoteMock.mockReset().mockResolvedValue(undefined);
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


  it("streams live steps while running and asks the backend to stop on demand", async () => {
    let resolveAsk: ((conversation: ResearchConversation) => void) | undefined;
    askMock.mockImplementation(
      () => new Promise<ResearchConversation>((resolve) => { resolveAsk = resolve; }),
    );
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { setSources: (ids: string[]) => void };
    assistant.setSources(["paper-demo"]);
    await flushPromises();
    await w.get("textarea").setValue("这篇论文的方法？");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    expect(w.find('[data-role="research-running"]').exists()).toBe(true);
    const sent = askMock.mock.calls[0][0] as ResearchRequest;
    const step: AgentStep = { kind: "tool", name: "read_section", input: "S1", summary: "已读第 2 节" };
    progressHandlers.forEach((handler) => handler({ conversationId: sent.conversationId, requestId: sent.requestId, step }));
    await flushPromises();
    const live = w.get('[data-role="live-steps"]');
    expect(live.text()).toContain("read_section");
    await w.get('[data-action="research-stop"]').trigger("click");
    expect(cancelMock).toHaveBeenCalledTimes(1);
    resolveAsk!(CONVERSATION);
    await flushPromises();
    expect(w.find('[data-role="research-running"]').exists()).toBe(false);
    w.unmount();
  });

  it("keeps conversation meta out of the reading area", async () => {
    loadHistoryMock.mockResolvedValue([
      {
        ...structuredClone(CONVERSATION),
        turns: [
          {
            ...structuredClone(CONVERSATION.turns[0]),
            skillsLoaded: ["nature-paper-xray", "demo"],
            sourceIds: ["paper-demo"],
            coverage: [{ sourceId: "paper-demo", title: "滑动窗口注意力", directPassages: 2, verifiedQuotes: 0 }],
            context: { documents: 1, passages: 3, notes: 0, memories: 2 },
            provider: "notebooklm",
          },
        ],
      },
    ]);
    const w = mountAssistant();
    await flushPromises();
    const text = w.text();
    expect(w.find('[data-role="turn-skills"]').exists()).toBe(false);
    expect(w.find("article .scope").exists()).toBe(false);
    expect(w.find("article .citation").exists()).toBe(false);
    expect(w.find("article .turn-time").exists()).toBe(false);
    for (const noise of ["本轮文献", "装载技能", "证据覆盖", "本轮回答使用", "NotebookLM ·"]) {
      expect(text).not.toContain(noise);
    }
    // The answer itself still renders.
    expect(w.find(".answer").text()).toContain("滑动窗口注意力");
    w.unmount();
  });

  it("marks failed turns and retries them with the same request id", async () => {
    const failed: ResearchConversation = {
      ...CONVERSATION,
      id: "conv-f",
      title: "失败的一轮",
      turns: [{
        ...CONVERSATION.turns[0],
        id: "turn-f",
        text: "",
        citations: [],
        steps: [{ kind: "tool", name: "read_section", input: "S1", summary: "已读第 2 节" }],
        status: "failed",
        error: "模型未返回内容，请重试。",
      }],
    };
    loadHistoryMock.mockResolvedValue([failed]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w, "conv-f");
    const badge = w.get('[data-status="failed"]');
    expect(badge.text()).toContain("回答失败");
    expect(badge.text()).toContain("模型未返回内容，请重试。");
    const retried: ResearchConversation = {
      ...failed,
      turns: [{ ...failed.turns[0], status: "completed", error: "", text: "重试成功 [S1]。" }],
    };
    askMock.mockResolvedValue(retried);
    await w.get('[data-action="research-retry"]').trigger("click");
    await flushPromises();
    const sent = askMock.mock.calls[0][0] as ResearchRequest;
    expect(sent.requestId).toBe("turn-f");
    expect(sent.conversationId).toBe("conv-f");
    expect(sent.question).toBe("这篇论文的方法？");
    expect(sent.sourceIds).toEqual(["paper-demo"]);
    expect(w.find('[data-status="failed"]').exists()).toBe(false);
    expect(w.get(".answer").text()).toContain("重试成功");
    w.unmount();
  });

  it("auto-opens the library thread and has no history selector", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    expect(w.find('[data-role="conversation-select"]').exists()).toBe(false);
    // The default-group thread is already open: its turn renders immediately.
    expect(w.text()).toContain("论文采用滑动窗口注意力");
    w.unmount();
  });

  it("keeps one accumulating thread: changing sources stays in the conversation", async () => {
    askMock.mockImplementation((request: ResearchRequest) =>
      Promise.resolve({ ...CONVERSATION, id: request.conversationId, groupId: request.groupId }),
    );
    const w = mountAssistant([{ id: "grp-1", name: "爱立信", paperIds: ["paper-demo", "paper-two"] }]);
    await flushPromises();
    const assistant = w.vm as unknown as { setSources: (ids: string[], topic?: string, q?: string, mode?: string) => void };
    assistant.setSources(["paper-demo"], undefined, "第一个问题", "closeReading");
    await flushPromises();
    await w.get("textarea").setValue("第一个问题");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    const first = askMock.mock.calls[0][0] as ResearchRequest;
    // NotebookLM behaviour: picking sources inside the open library must not
    // spawn a fresh thread — the conversation keeps accumulating.
    assistant.setSources(["paper-demo", "paper-two"]);
    await flushPromises();
    await w.get("textarea").setValue("第二个问题");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    const second = askMock.mock.calls[1][0] as ResearchRequest;
    expect(second.conversationId).toBe(first.conversationId);
    expect(second.sourceIds).toEqual(["paper-demo", "paper-two"]);
    w.unmount();
  });

  it("continues the open library's thread when asking right after switching libraries", async () => {
    const groupConversation: ResearchConversation = { ...CONVERSATION, id: "conv-grp2", groupId: "grp-2", title: "库二旧话题" };
    loadHistoryMock.mockResolvedValue([groupConversation, CONVERSATION]);
    const w = mountAssistant([
      { id: "grp-1", name: "库一", paperIds: ["paper-demo"] },
      { id: "grp-2", name: "库二", paperIds: ["paper-demo"] },
    ]);
    await flushPromises();
    await w.get('[data-role="library-select"]').setValue("grp-2");
    await flushPromises();
    await w.get("textarea").setValue("接着这个库聊");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    const sent = askMock.mock.calls[0][0] as ResearchRequest;
    expect(sent.conversationId).toBe("conv-grp2");
    w.unmount();
  });

  it("renders the answer action row with icon buttons", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    expect(w.find(".turn-time").exists()).toBe(false);
    expect(w.get('[data-action="save-note"]').text()).toContain("保存到专题");
    await w.get('[data-action="copy-answer"]').trigger("click");
    expect(writeText).toHaveBeenCalledWith("论文采用滑动窗口注意力。");
    expect(w.get('[data-action="copy-answer"]').attributes("aria-label")).toBe("已复制");
    const up = w.get('[data-action="feedback-up"]');
    await up.trigger("click");
    expect(up.attributes("aria-pressed")).toBe("true");
    expect(JSON.parse(localStorage.getItem("matrixstudy.research-feedback.v1")!)).toEqual({ "conv-1/turn-1": "up" });
    await w.get('[data-action="feedback-down"]').trigger("click");
    expect(w.get('[data-action="feedback-down"]').attributes("aria-pressed")).toBe("true");
    expect(w.get('[data-action="feedback-up"]').attributes("aria-pressed")).toBe("false");
    // toggle down off
    await w.get('[data-action="feedback-down"]').trigger("click");
    expect(w.get('[data-action="feedback-down"]').attributes("aria-pressed")).toBe("false");
    w.unmount();
  });

  it("scopes the chat through the NotebookLM-style source checklist", async () => {
    const w = mountAssistant([{ id: "g1", name: "RAN 论文组", paperIds: ["paper-demo"] }]);
    await flushPromises();
    await w.get('[data-role="library-select"]').setValue("g1");
    expect(w.findAll('[data-role="source-list"] input[type="checkbox"]')).toHaveLength(1);
    await w.find('[data-source-check="paper-demo"]').setValue(true);
    await w.get("textarea").setValue("这篇论文的方法？");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    const sent = askMock.mock.calls[0][0] as ResearchRequest;
    expect(sent.sourceIds).toEqual(["paper-demo"]);
    // 全选 clears then fills the checklist from the open library.
    await w.find('[data-role="source-all"] input').setValue(true);
    await w.find('[data-role="source-all"] input').setValue(false);
    const sent2ask = askMock.mock.calls.length;
    expect(sent2ask).toBe(1);
    w.unmount();
  });

  it("scopes sources to the selected library only, never all papers", async () => {
    const paperTwo: Course = { ...PAPER, id: "paper-two", title: "另一篇论文", path: "/papers/two", dataDir: "/papers/two/data" };
    const w = mountAssistant(
      [
        { id: "g1", name: "库 A", paperIds: ["paper-demo"] },
        { id: "g2", name: "库 B", paperIds: ["paper-two"] },
      ],
      [PAPER, paperTwo],
    );
    await flushPromises();
    const select = w.get('[data-role="library-select"]');
    // no "全部文献" catch-all: research always works inside one open library
    const values = select.findAll("option").map((o) => (o.element as HTMLOptionElement).value);
    expect(values).not.toContain("");
    // defaults to the first library instead of mixing everything
    expect((select.element as HTMLSelectElement).value).toBe("g1");
    // the left checklist offers only the open library's documents
    // (composer-embedded picker was removed — sources come from the left list)
    expect(w.text()).toContain("Mistral 7B");
    expect(w.text()).not.toContain("另一篇论文");
    w.unmount();
  });

  it("keeps the composer minimal: sources come from the left list only", async () => {
    const w = mountAssistant([{ id: "g1", name: "RAN 论文组", paperIds: ["paper-demo"] }]);
    await flushPromises();
    // no composer-embedded picker, no sources chip, no @-mention hint
    expect(w.find('[data-role="source-picker"]').exists()).toBe(false);
    expect(w.find(".sources-chip").exists()).toBe(false);
    expect(w.get("textarea").attributes("placeholder")).not.toContain("@");
    // typing @ no longer opens anything
    await w.get("textarea").setValue("对比 @");
    expect(w.find('[data-role="source-picker"]').exists()).toBe(false);
    // scope still flows from the left checklist into the request
    await w.find('[data-source-check="paper-demo"]').setValue(true);
    await w.get("textarea").setValue("这篇论文的方法？");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    expect((askMock.mock.calls[0][0] as ResearchRequest).sourceIds).toEqual(["paper-demo"]);
    w.unmount();
  });

  it("opens the owning library when research is launched from a paper", async () => {
    const paperTwo: Course = { ...PAPER, id: "paper-two", title: "另一篇论文", path: "/papers/two", dataDir: "/papers/two/data" };
    const w = mountAssistant(
      [
        { id: "g1", name: "库 A", paperIds: ["paper-demo"] },
        { id: "g2", name: "库 B", paperIds: ["paper-two"] },
      ],
      [PAPER, paperTwo],
    );
    await flushPromises();
    const assistant = w.getComponent(ResearchAssistant).vm as unknown as {
      setSources: (ids: string[], topicId?: string) => void;
    };
    assistant.setSources(["paper-two"]);
    await flushPromises();
    expect((w.get('[data-role="library-select"]').element as HTMLSelectElement).value).toBe("g2");
    // the owning library's checklist shows only its own document
    expect(w.find('[data-source-check="paper-two"]').exists()).toBe(true);
    expect(w.text()).toContain("另一篇论文");
    expect(w.text()).not.toContain("Mistral 7B");
    w.unmount();
  });

  it("drops foreign selections when the open library changes", async () => {
    const many = Array.from({ length: 10 }, (_, i) => ({
      ...PAPER,
      id: `a${i}`,
      title: `甲库文献${i}`,
      path: `/p/a${i}`,
      dataDir: `/p/a${i}/data`,
    }));
    const g2Docs = [
      { ...PAPER, id: "x", title: "共用文献", path: "/p/x", dataDir: "/p/x/data" },
      { ...PAPER, id: "y", title: "乙库文献", path: "/p/y", dataDir: "/p/y/data" },
    ];
    const w = mountAssistant(
      [
        { id: "g1", name: "甲库", paperIds: many.map(({ id }) => id).concat("x") },
        { id: "g2", name: "乙库", paperIds: ["x", "y"] },
      ],
      [...many, ...g2Docs],
    );
    await flushPromises();
    // fill the scope from 甲库 (10 selected ≥ the old 8-cap)
    for (const { id } of many) await w.find(`[data-source-check="${id}"]`).setValue(true);
    // switch to 乙库: foreign ids must leave the scope, nothing stays disabled
    await w.get('[data-role="library-select"]').setValue("g2");
    await flushPromises();
    const x = w.get('[data-source-check="x"]');
    expect((x.element as HTMLInputElement).disabled).toBe(false);
    // the shared paper keeps its selection, 甲库-only ones are gone
    expect((x.element as HTMLInputElement).checked).toBe(false);
    await w.find('[data-source-check="y"]').setValue(true);
    expect((w.get('[data-source-check="y"]').element as HTMLInputElement).checked).toBe(true);
    w.unmount();
  });

  it("does not cap source selection at eight", async () => {
    const nine = Array.from({ length: 9 }, (_, i) => ({
      ...PAPER,
      id: `n${i}`,
      title: `文献${i}`,
      path: `/p/n${i}`,
      dataDir: `/p/n${i}/data`,
    }));
    const w = mountAssistant([{ id: "g1", name: "库", paperIds: nine.map(({ id }) => id) }], nine);
    await flushPromises();
    for (const { id } of nine) await w.find(`[data-source-check="${id}"]`).setValue(true);
    // unchecking one must not lock it against re-checking (old 8-cap did)
    await w.find('[data-source-check="n3"]').setValue(false);
    const box = w.get('[data-source-check="n3"]');
    expect((box.element as HTMLInputElement).disabled).toBe(false);
    await box.setValue(true);
    expect((box.element as HTMLInputElement).checked).toBe(true);
    w.unmount();
  });

  it("sends model-suggested questions under the answer immediately", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    const chips = w.findAll('[data-role="suggestion"]');
    expect(chips.length).toBe(3);
    await chips[0].trigger("click");
    await flushPromises();
    const sent = askMock.mock.calls[0][0] as ResearchRequest;
    expect(sent.question).toBe("滑动窗口相比全局注意力省了多少显存？");
    expect(sent.mode).toBe("closeReading");
    const card = w.get('[data-role="studio-card"]');
    await card.trigger("click");
    const sent2 = askMock.mock.calls[1][0] as ResearchRequest;
    expect(sent2.question).toContain("结构化研究报告");
    w.unmount();
  });

  it("turns [S#] markers into chips showing the article title, clickable to the source", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    const chip = w.find('sup[data-source="paper-demo"]');
    expect(chip.exists()).toBe(true);
    expect(chip.text()).toBe("Mistral 7B");
    expect(chip.attributes("title")).toContain("S1");
    await chip.trigger("click");
    expect(w.emitted("open-source")?.[0]?.[0]).toBe("paper-demo");
    w.unmount();
  });

  it("opens a saved note in the markdown reader, topic jump stays inside", async () => {
    const notebook: PaperNotebook = {
      id: "nb-1",
      title: "世界模型专题",
      question: "Q",
      sources: ["paper-demo"],
      notes: [{ id: "note-1", title: "滑动窗口注意力", text: "## 要点\n\n这是**核心**结论。" }],
    };
    loadNotebooksMock.mockResolvedValue([notebook]);
    const w = mountAssistant();
    await flushPromises();
    const note = w.get('[data-role="studio-note"]');
    expect(note.text()).toContain("滑动窗口注意力");
    expect(note.text()).toContain("1 个来源 · 世界模型专题");
    await note.get("button").trigger("click");
    const reader = w.get('[data-role="note-reader"]');
    expect(reader.text()).toContain("滑动窗口注意力");
    expect(reader.text()).toContain("1 个来源 · 世界模型专题");
    expect(reader.find(".reader-body").html()).toContain("<strong>核心</strong>");
    await reader.get('[data-action="open-topic"]').trigger("click");
    expect(w.emitted("open-topic")?.[0]).toEqual(["nb-1"]);
    expect(w.find('[data-role="note-reader"]').exists()).toBe(false);
    w.unmount();
  });

  it("restores the skill of a past turn when retrying it", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    expect((w.get('[data-role="skill-select"]').element as HTMLSelectElement).value).toBe("nature-paper-xray");
    w.unmount();
  });
});

  it("binds conversations to the open library and filters the switcher by group", async () => {
    const inGroup: ResearchConversation = { ...CONVERSATION, id: "conv-in", title: "库内对话", groupId: "g1" };
    const legacy: ResearchConversation = {
      ...CONVERSATION,
      id: "conv-legacy",
      title: "旧对话",
      groupId: null,
      sourceIds: ["paper-demo"],
    };
    const outside: ResearchConversation = {
      ...CONVERSATION,
      id: "conv-out",
      title: "别的库的对话",
      groupId: "g2",
      sourceIds: ["paper-demo"],
    };
    loadHistoryMock.mockResolvedValue([inGroup, legacy, outside]);
    const w = mountAssistant([{ id: "g1", name: "RAN 论文组", paperIds: ["paper-demo"] }]);
    await flushPromises();
    await w.get('[data-role="library-select"]').setValue("g1");
    await flushPromises();
    // Switching the library auto-opens THAT library's newest thread.
    expect((w.vm as unknown as { selected: string }).selected).toBe("conv-in");
    await w.get("textarea").setValue("这篇论文的方法？");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    const sent = askMock.mock.calls[0][0] as ResearchRequest;
    expect(sent.groupId).toBe("g1");
    w.unmount();
  });

describe("ResearchAssistant save to notebook", () => {
  it("saves the answer as a notebook note from the inline form", async () => {
    loadHistoryMock.mockResolvedValue([structuredClone(CONVERSATION)]);
    loadNotebooksMock.mockResolvedValue([{ id: "nb-1", title: "专题 A", notes: [] }]);
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-action="save-note"]').trigger("click");
    await flushPromises();
    const form = w.get("form.save-note");
    expect((form.get("select").element as HTMLSelectElement).value).toBe("nb-1");
    await form.get("input").setValue("我的笔记");
    await form.get("textarea").setValue("整理后的正文");
    await form.trigger("submit.prevent");
    await flushPromises();
    expect(saveNoteMock).toHaveBeenCalledWith({
      conversationId: "conv-1",
      turnId: "turn-1",
      notebookId: "nb-1",
      title: "我的笔记",
      text: "整理后的正文",
    });
    expect(w.find("form.save-note").exists()).toBe(false);
    expect(w.get('[role="status"]').text()).toContain("已保存到专题");
    w.unmount();
  });

  it("explains when there is no notebook to save into", async () => {
    loadHistoryMock.mockResolvedValue([structuredClone(CONVERSATION)]);
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-action="save-note"]').trigger("click");
    await flushPromises();
    expect(w.get("form.save-note").text()).toContain("请先在专题文献库创建专题");
    w.unmount();
  });
});

describe("ResearchAssistant memory", () => {
  it("lets the user review and delete long-term memories from the memory panel", async () => {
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
    await openConversation(w);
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

describe("ResearchAssistant panel collapse", () => {
  it("collapses and restores the sources panel, persisted in localStorage", async () => {
    const w = mountAssistant();
    await flushPromises();
    expect(w.find('[data-role="source-list"]').exists()).toBe(true);
    const toggle = () => w.get('[data-role="sources-collapse"]');
    expect(toggle().attributes("aria-expanded")).toBe("true");
    await toggle().trigger("click");
    expect(w.find('[data-role="source-list"]').exists()).toBe(false);
    expect(toggle().attributes("aria-expanded")).toBe("false");
    expect(w.get("main.research-page").classes()).toContain("sources-folded");
    expect(localStorage.getItem("research.sourcesPanel")).toBe("0");
    w.unmount();
    const w2 = mountAssistant();
    await flushPromises();
    expect(w2.find('[data-role="source-list"]').exists()).toBe(false);
    expect(w2.get("main.research-page").classes()).toContain("sources-folded");
    await w2.get('[data-role="sources-collapse"]').trigger("click");
    expect(w2.find('[data-role="source-list"]').exists()).toBe(true);
    expect(w2.get("main.research-page").classes()).not.toContain("sources-folded");
    expect(localStorage.getItem("research.sourcesPanel")).toBe("1");
    w2.unmount();
  });

  it("collapses and restores the studio panel body, persisted in localStorage", async () => {
    const w = mountAssistant();
    await flushPromises();
    expect(w.find('[data-role="studio-card"]').exists()).toBe(true);
    const toggle = () => w.get('[data-role="studio-collapse"]');
    expect(toggle().attributes("aria-expanded")).toBe("true");
    await toggle().trigger("click");
    expect(w.find('[data-role="studio-card"]').exists()).toBe(false);
    expect(w.find('[data-role="studio-notes"]').exists()).toBe(false);
    expect(toggle().attributes("aria-expanded")).toBe("false");
    expect(w.get("main.research-page").classes()).toContain("studio-folded");
    expect(localStorage.getItem("research.studioPanel")).toBe("0");
    w.unmount();
    const w2 = mountAssistant();
    await flushPromises();
    expect(w2.find('[data-role="studio-card"]').exists()).toBe(false);
    expect(w2.get("main.research-page").classes()).toContain("studio-folded");
    await w2.get('[data-role="studio-collapse"]').trigger("click");
    expect(w2.find('[data-role="studio-card"]').exists()).toBe(true);
    expect(w2.get("main.research-page").classes()).not.toContain("studio-folded");
    expect(localStorage.getItem("research.studioPanel")).toBe("1");
    w2.unmount();
  });
});
