import { describe, it, expect, beforeEach, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import ResearchAssistant from "./ResearchAssistant.vue";
import type { AgentStep, Course, NotebookLmStudioItem, PaperNotebook, ResearchConversation, ResearchProgress, ResearchRequest, SkillCatalog, StudioArtifact } from "../api";

const listLmNotebooksMock = vi.hoisted(() =>
  vi.fn((): Promise<{ id: string; title: string }[]> => Promise.resolve([])));
const listLmSourcesMock = vi.hoisted(() =>
  vi.fn((): Promise<{ id: string; title: string }[]> => Promise.resolve([])));
const listLmStudioMock = vi.hoisted(() => vi.fn());
const openUrlMock = vi.hoisted(() => vi.fn((..._args: unknown[]) => Promise.resolve()));
const downloadStudioMock = vi.hoisted(() => vi.fn());
const createDeckMock = vi.fn();
const getStudioItemMock = vi.fn();

const askMock = vi.fn();
const cancelMock = vi.fn();
const loadHistoryMock = vi.fn();
let progressHandlers: ((progress: ResearchProgress) => void)[] = [];
const listSkillsMock = vi.fn();
const listMindsMock = vi.fn();
const deleteMindMock = vi.fn();
const saveMindMock = vi.fn();
const prefsMock = vi.fn();
const setPrefsMock = vi.fn();
const setCandidateMock = vi.fn();
const loadNotebooksMock = vi.fn();
const saveNoteMock = vi.fn();
const listArtifactsMock = vi.fn();
const listTasksMock = vi.fn();
const deleteTaskMock = vi.fn();
const saveArtifactMock = vi.fn();
const deleteArtifactMock = vi.fn();
const renameArtifactMock = vi.fn();
const exportArtifactMock = vi.fn();
const openArtifactPageMock = vi.fn();
const reviseArtifactMock = vi.fn();
const stateMemoryMock = vi.fn();
const pinMemoryMock = vi.fn();
const items0fixture = {
  id: "mem-1", scope: "notebook:n1", title: "公式约定", content: "R = A·B",
  sourceIds: ["paper-demo"], createdAt: 1, updatedAt: 2,
  kind: "verified", state: "active", pinned: true,
};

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

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: (...a: unknown[]) => openUrlMock(...a),
}));

vi.mock("./PdfPages.vue", () => ({
  default: {
    name: "PdfPages",
    props: ["src"],
    template: '<div data-role="pdf-pages" :data-src="src" />',
  },
}));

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
    listNotebookLmNotebooks: listLmNotebooksMock,
    listNotebookLmSources: listLmSourcesMock,
    listNotebookLmStudio: listLmStudioMock,
    createNotebookLmSlideDeck: (...a: unknown[]) => createDeckMock(...a),
    getNotebookLmStudioItem: (...a: unknown[]) => getStudioItemMock(...a),
    downloadNotebookLmStudioItem: (...a: unknown[]) => downloadStudioMock(...a),
    toAssetUrl: (path: string) => `asset://localhost/${encodeURIComponent(path)}`,
    listSkills: (...a: unknown[]) => listSkillsMock(...a),
    listAgentMemories: (...a: unknown[]) => listMindsMock(...a),
    deleteAgentMemory: (...a: unknown[]) => deleteMindMock(...a),
    saveAgentMemory: (...a: unknown[]) => saveMindMock(...a),
    getLlmConfig: vi.fn(() => new Promise(() => {})),
    listModels: vi.fn(() => Promise.resolve([])),
    saveResearchNote: (...a: unknown[]) => saveNoteMock(...a),
    listStudioArtifacts: (...a: unknown[]) => listArtifactsMock(...a),
    listStudioTasks: (...a: unknown[]) => listTasksMock(...a),
    deleteStudioTask: (...a: unknown[]) => deleteTaskMock(...a),
    saveStudioArtifact: (...a: unknown[]) => saveArtifactMock(...a),
    deleteStudioArtifact: (...a: unknown[]) => deleteArtifactMock(...a),
    renameStudioArtifact: (...a: unknown[]) => renameArtifactMock(...a),
    exportStudioArtifact: (...a: unknown[]) => exportArtifactMock(...a),
    openStudioArtifactPage: (...a: unknown[]) => openArtifactPageMock(...a),
    reviseStudioArtifact: (...a: unknown[]) => reviseArtifactMock(...a),
    setAgentMemoryState: (...a: unknown[]) => stateMemoryMock(...a),
    setAgentMemoryPinned: (...a: unknown[]) => pinMemoryMock(...a),
    getUserPreferences: (...a: unknown[]) => prefsMock(...a),
    setCrossSessionRecall: (...a: unknown[]) => setPrefsMock(...a),
    setCandidateExtractionEnabled: (...a: unknown[]) => setCandidateMock(...a),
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
  listLmNotebooksMock.mockReset().mockResolvedValue([]);
  listLmSourcesMock.mockReset().mockResolvedValue([]);
  listLmStudioMock.mockReset().mockResolvedValue({ notebookUrl: null, items: [] });
  createDeckMock.mockReset().mockResolvedValue({ artifactId: "deck-new", status: "queued" });
  getStudioItemMock.mockReset();
  downloadStudioMock.mockReset();
  openUrlMock.mockReset().mockResolvedValue(undefined);
  deleteMindMock.mockReset().mockResolvedValue(true);
  prefsMock.mockReset().mockResolvedValue({ crossSessionRecall: false });
  setPrefsMock.mockReset().mockImplementation(async (enabled: boolean) => ({ crossSessionRecall: enabled }));
  loadNotebooksMock.mockReset().mockResolvedValue([]);
  saveNoteMock.mockReset().mockResolvedValue(undefined);
  listArtifactsMock.mockReset().mockResolvedValue([]);
  listTasksMock.mockReset().mockResolvedValue([]);
  deleteTaskMock.mockReset().mockResolvedValue(true);
  saveArtifactMock.mockReset().mockImplementation(async (artifact: Omit<StudioArtifact, "id" | "createdAt">) => ({
    id: "artifact-1",
    createdAt: Date.now(),
    ...artifact,
  }));
  deleteArtifactMock.mockReset().mockResolvedValue(true);
  renameArtifactMock.mockReset().mockImplementation(async (_id: string, title: string) => title);
  exportArtifactMock.mockReset().mockResolvedValue("已导出 PDF 文档：/tmp/deck.pdf (10 bytes)");
  openArtifactPageMock.mockReset().mockResolvedValue("/tmp/deck.html");
  reviseArtifactMock.mockReset();
  stateMemoryMock.mockReset();
  pinMemoryMock.mockReset();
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


  it("attaches a pasted screenshot to a research question and shows it on the turn", async () => {
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { setSources: (ids: string[]) => void };
    assistant.setSources(["paper-demo"]);
    await flushPromises();
    const file = new File(["abc"], "shot.png", { type: "image/png" });
    await w.get("textarea").trigger("paste", { clipboardData: { files: [file] } });
    await flushPromises();
    expect(w.find('[data-role="pending-images"]').exists()).toBe(true);
    expect(w.find('[data-role="pending-images"] img').attributes("src")).toBe("data:image/png;base64,YWJj");
    const withImages = structuredClone(CONVERSATION);
    withImages.turns = [{
      ...withImages.turns[0],
      images: [{ mediaType: "image/png", path: "/tmp/shot.png", assetUrl: "asset://localhost/%2Ftmp%2Fshot.png" }],
    }];
    askMock.mockResolvedValueOnce(withImages);
    await w.get("textarea").setValue("看这张截图回答问题");
    await w.get("form.composer").trigger("submit.prevent");
    await flushPromises();
    const sent = askMock.mock.calls[0][0] as ResearchRequest;
    expect(sent.images).toEqual([{ mediaType: "image/png", dataBase64: btoa("abc") }]);
    expect(w.find('[data-role="pending-images"]').exists()).toBe(false);
    const turnImages = w.find('[data-role="turn-images"]');
    expect(turnImages.exists()).toBe(true);
    expect(turnImages.find("img").attributes("src")).toBe("asset://localhost/%2Ftmp%2Fshot.png");
    w.unmount();
  });

  it("removes a pending screenshot before sending", async () => {
    const w = mountAssistant();
    await flushPromises();
    const file = new File(["abc"], "shot.png", { type: "image/png" });
    await w.get("textarea").trigger("paste", { clipboardData: { files: [file] } });
    await flushPromises();
    await w.get('[data-action="remove-research-image"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="pending-images"]').exists()).toBe(false);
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

  it("continues the open knowledge base's thread after entering it from the library", async () => {
    const groupConversation: ResearchConversation = { ...CONVERSATION, id: "conv-grp2", groupId: "grp-2", title: "库二旧话题" };
    loadHistoryMock.mockResolvedValue([groupConversation, CONVERSATION]);
    const w = mountAssistant([
      { id: "grp-1", name: "库一", paperIds: ["paper-demo"] },
      { id: "grp-2", name: "库二", paperIds: ["paper-demo"] },
    ]);
    await flushPromises();
    const assistant = w.getComponent(ResearchAssistant).vm as unknown as {
      setSources: (ids: string[], topicId?: string) => void;
    };
    assistant.setSources(["paper-demo"], "grp-2");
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
    expect(w.find('[data-role="library-select"]').exists()).toBe(false);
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

  it("scopes sources to the open library only, never all papers", async () => {
    const paperTwo: Course = { ...PAPER, id: "paper-two", title: "另一篇论文", path: "/papers/two", dataDir: "/papers/two/data" };
    const w = mountAssistant(
      [
        { id: "g1", name: "库 A", paperIds: ["paper-demo"] },
        { id: "g2", name: "库 B", paperIds: ["paper-two"] },
      ],
      [PAPER, paperTwo],
    );
    await flushPromises();
    // the knowledge base is fixed by the entry point: no in-page library picker
    expect(w.find('[data-role="library-select"]').exists()).toBe(false);
    expect(w.get('[data-role="library-name"]').text()).toBe("库 A");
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
    expect(w.get('[data-role="library-name"]').text()).toBe("库 B");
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
    // 甲库 disappears from the library list: the page falls back to 乙库
    // and foreign ids must leave the scope, nothing stays disabled
    await w.setProps({ paperGroups: [{ id: "g2", name: "乙库", paperIds: ["x", "y"] }] });
    await flushPromises();
    expect(w.get('[data-role="library-name"]').text()).toBe("乙库");
    const x = w.get('[data-source-check="x"]');
    expect((x.element as HTMLInputElement).disabled).toBe(false);
    // the shared paper is offered again and selectable, 甲库-only ones are gone
    expect((x.element as HTMLInputElement).checked).toBe(false);
    await w.find('[data-source-check="y"]').setValue(true);
    expect((w.get('[data-source-check="y"]').element as HTMLInputElement).checked).toBe(true);
    expect(w.find('[data-source-check="a0"]').exists()).toBe(false);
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
    await w.get('[data-role="report-dialog"] [data-action="generate"]').trigger("click");
    await flushPromises();
    const sent2 = askMock.mock.calls[1][0] as ResearchRequest;
    expect(sent2.question).toContain("互动式报告");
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
    // Opening the library auto-opens THAT library's newest thread.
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

  it("shows memory kinds and lifecycle actions with pinned/paused/invalidated handling", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listMindsMock.mockResolvedValue([
      {
        id: "mem-1", scope: "notebook:n1", title: "公式约定", content: "R = A·B",
        sourceIds: ["paper-demo"], createdAt: 1, updatedAt: 2,
        kind: "verified", state: "active", pinned: true,
      },
      {
        id: "mem-2", scope: "notebook:n1", title: "待验证", content: "猜想 B 优于 A",
        sourceIds: ["paper-demo"], createdAt: 3, updatedAt: 4,
        kind: "hypothesis", state: "invalidated", stateReason: "用户纠正：结论有误",
      },
    ]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.get('[data-role="memory-toggle"]').trigger("click");
    await flushPromises();
    const panel = w.get('[data-role="memory-panel"]');
    expect(panel.get('[data-role="memory-kind"]').text()).toContain("已核实结论");
    expect(panel.get('[data-role="memory-state-reason"]').text()).toContain("用户纠正");
    // 失效记录不提供暂停/置顶等操作
    const items = panel.findAll('[data-role="memory-item"]');
    expect(items[1].find('[data-action="pause-memory"]').exists()).toBe(false);
    // 置顶态按钮为取消置顶
    expect(items[0].get('[data-action="pin-memory"]').text()).toContain("取消置顶");
    pinMemoryMock.mockResolvedValue({ ...items0fixture, pinned: false });
    await items[0].get('[data-action="pin-memory"]').trigger("click");
    await flushPromises();
    expect(pinMemoryMock).toHaveBeenCalledWith("mem-1", false);
    // 暂停 → 后端调用
    stateMemoryMock.mockResolvedValue({});
    await items[0].get('[data-action="pause-memory"]').trigger("click");
    await flushPromises();
    expect(stateMemoryMock).toHaveBeenCalledWith("mem-1", "paused", "");
    // 标记失效：输入原因后确认
    await items[0].get('[data-action="invalidate-memory"]').trigger("click");
    await items[0].get('[data-role="memory-invalidate-reason"]').setValue("结论被新论文推翻");
    await items[0].get('[data-action="confirm-invalidate"]').trigger("click");
    await flushPromises();
    expect(stateMemoryMock).toHaveBeenCalledWith("mem-1", "invalidated", "结论被新论文推翻");
    w.unmount();
  });

  it("toggles cross-session recall from the memory panel, defaulting to off", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listMindsMock.mockResolvedValue([]);
    prefsMock.mockResolvedValue({ crossSessionRecall: false });
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-role="memory-toggle"]').trigger("click");
    await flushPromises();
    // 默认「记忆」tab：列表可见、开关不可见；切「设置」后反之
    expect(w.find('[data-role="memory-tab-list"]').exists()).toBe(true);
    expect(w.find('[data-role="memory-new-scope"]').exists()).toBe(true);
    expect(w.find('[data-role="cross-session-toggle"]').exists()).toBe(false);
    await w.get('[data-role="memory-tab-settings"]').trigger("click");
    expect(w.find('[data-role="cross-session-toggle"]').exists()).toBe(true);
    expect(w.find('[data-role="memory-new-scope"]').exists()).toBe(false);
    const toggle = w.get('[data-role="cross-session-toggle"] input[type="checkbox"]');
    expect((toggle.element as HTMLInputElement).checked).toBe(false);
    await toggle.setValue(true);
    await flushPromises();
    expect(setPrefsMock).toHaveBeenCalledWith(true);
    expect((w.get('[data-role="cross-session-toggle"] input[type="checkbox"]').element as HTMLInputElement).checked).toBe(true);
    w.unmount();
  });

  it("PR6：候选候选进「待审核」组，确认转生效、拒绝删除，不进召回也不误伤 lifecycle 按钮", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listMindsMock.mockResolvedValue([
      {
        id: "cand-1", scope: "conversation:c1", title: "偏好中文回答", content: "回答用中文",
        sourceIds: ["turn-9"], createdAt: 1, updatedAt: 2,
        state: "pending", origin: "model_candidate", evidenceQuote: "以后都用中文回答",
      },
      {
        id: "mem-2", scope: "conversation:c1", title: "已生效", content: "正文",
        sourceIds: [], createdAt: 3, updatedAt: 4, state: "active",
      },
    ]);
    prefsMock.mockResolvedValue({ crossSessionRecall: false, candidateExtractionEnabled: true });
    setCandidateMock.mockResolvedValue({ crossSessionRecall: false, candidateExtractionEnabled: false });
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.get('[data-role="memory-toggle"]').trigger("click");
    await flushPromises();
    const panel = w.get('[data-role="memory-panel"]');
    // 待审核组置顶，展示证据摘录
    const groups = panel.findAll(".memory-group-title").map(g => g.text());
    expect(groups[0]).toContain("待审核");
    const pending = panel.get('[data-action="confirm-candidate"]').element.closest("li")!;
    expect(pending.querySelector('[data-role="memory-evidence"]')?.textContent).toContain("以后都用中文回答");
    expect(pending.querySelector('[data-role="memory-origin"]')?.textContent).toContain("候选");
    // 确认 → active
    stateMemoryMock.mockResolvedValue({});
    await panel.get('[data-action="confirm-candidate"]').trigger("click");
    await flushPromises();
    expect(stateMemoryMock).toHaveBeenCalledWith("cand-1", "active", "");
    // 关闭试点开关 → 后端调用（设置 tab）
    await w.get('[data-role="memory-tab-settings"]').trigger("click");
    const toggle = w.get('[data-role="candidate-extraction-toggle"] input[type="checkbox"]');
    await toggle.setValue(false);
    await flushPromises();
    expect(setCandidateMock).toHaveBeenCalledWith(false);
    // 拒绝 → 删除（切回记忆列表 tab）
    await w.get('[data-role="memory-tab-list"]').trigger("click");
    deleteMindMock.mockResolvedValue(true);
    await panel.get('[data-action="reject-candidate"]').trigger("click");
    await flushPromises();
    expect(deleteMindMock).toHaveBeenCalledWith("cand-1");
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

describe("ResearchAssistant Studio artifacts", () => {
  it("surfaces interrupted studio generations with retry and dismiss", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listTasksMock.mockResolvedValue([{
      id: "task-1", kind: "report", mode: "closeReading", question: "生成综述",
      sourceIds: ["paper-demo"], notebookId: "", status: "failed",
      error: "上游 500", createdAt: 1, updatedAt: 2,
    }]);
    const w = mountAssistant();
    await flushPromises();
    const banner = w.get('[data-role="studio-task"]');
    expect(banner.text()).toContain("上次生成失败");
    expect(banner.text()).toContain("报告");

    // 重试：同一任务 ID 重发 studio 请求，artifactKind/mode 透传
    askMock.mockResolvedValue(structuredClone(CONVERSATION));
    await w.get('[data-role="studio-task-retry"]').trigger("click");
    await flushPromises();
    expect(askMock).toHaveBeenCalledWith(expect.objectContaining({
      requestId: "task-1",
      studio: true,
      artifactKind: "report",
      mode: "closeReading",
    }));
    expect(listTasksMock.mock.calls.length).toBeGreaterThanOrEqual(2);

    // 重试成功会打开产物阅读器；关闭后回到任务面板
    await w.get('[data-action="close-reader"]').trigger("click");
    await flushPromises();

    // 忽略：删除检查点并从面板移除
    await w.get('[data-role="studio-task-dismiss"]').trigger("click");
    await flushPromises();
    expect(deleteTaskMock).toHaveBeenCalledWith("task-1");
    expect(w.find('[data-role="studio-task"]').exists()).toBe(false);
    w.unmount();
  });

  it("lists Studio artifacts and opens each kind in its own viewer", async () => {
    const artifact: StudioArtifact = {
      id: "art-1",
      notebookId: "nb-1",
      kind: "flashcards",
      title: "注意力闪卡",
      content: "正面：什么是滑动窗口注意力？\n背面：只在局部窗口内计算注意力。",
      sourceIds: ["paper-demo"],
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    loadNotebooksMock.mockResolvedValue([{ id: "nb-1", title: "专题 A", notes: [] }]);
    const w = mountAssistant();
    await flushPromises();
    const item = w.get('[data-role="studio-artifact"]');
    expect(item.text()).toContain("注意力闪卡");
    expect(item.text()).toContain("1 个来源 · 专题 A");
    const icon = item.get('[data-role="artifact-icon"]');
    expect(icon.text()).toBe("🃏");
    expect(icon.attributes("data-kind")).toBe("flashcards");
    await item.get("button").trigger("click");
    const reader = w.get('[data-role="note-reader"]');
    expect(reader.find('[data-role="flashcards"]').exists()).toBe(true);
    expect(reader.findAll('[data-role="flashcard"]').length).toBe(1);
    expect(reader.find('[data-action="delete-artifact"]').exists()).toBe(true);
    w.unmount();
  });

  it("opens a configuration dialog for the mind map card and generates on confirm", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    askMock.mockImplementation(async (request: ResearchRequest) => {
      const base = structuredClone(CONVERSATION);
      base.turns = [{
        ...base.turns[0],
        id: request.requestId,
        question: request.question,
        text: "- 根节点\n  - 子节点",
        suggestedQuestions: [],
      }];
      return base;
    });
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.findAll('[data-role="studio-card"]')[1].trigger("click");
    expect(askMock).not.toHaveBeenCalled();
    const dialog = w.get('[data-role="mindmap-dialog"]');
    expect(dialog.text()).toContain("思维导图");
    expect(dialog.get('[data-role="mindmap-sources"]').text()).toContain("1 个来源");
    await dialog.get('[data-role="mindmap-language"]').setValue("en");
    await dialog.get('[data-role="mindmap-topic"]').setValue("注意力机制");
    expect((dialog.get('[data-role="mindmap-language"]').element as HTMLSelectElement).value).toBe("en");
    await dialog.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="mindmap-dialog"]').exists()).toBe(false);
    const request = askMock.mock.calls[0][0] as ResearchRequest;
    expect(request.question).toContain("注意力机制");
    expect(request.question).toContain("英文");
    expect(request.mode).toBe("closeReading");
    expect(saveArtifactMock).toHaveBeenCalledTimes(1);
    const payload = saveArtifactMock.mock.calls[0][0] as Omit<StudioArtifact, "id" | "createdAt">;
    expect(payload.kind).toBe("mindmap");
    expect(w.get('[data-role="note-reader"]').find('[data-role="mindmap"]').exists()).toBe(true);
    w.unmount();
  });

  it("closes the mind map dialog without generating when cancelled", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.findAll('[data-role="studio-card"]')[1].trigger("click");
    expect(w.find('[data-role="mindmap-dialog"]').exists()).toBe(true);
    await w.get('[data-action="later"]').trigger("click");
    expect(w.find('[data-role="mindmap-dialog"]').exists()).toBe(false);
    expect(askMock).not.toHaveBeenCalled();
    w.unmount();
  });

  it("opens the flashcards dialog and generates on confirm", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    askMock.mockImplementation(async (request: ResearchRequest) => {
      const base = structuredClone(CONVERSATION);
      base.turns = [{
        ...base.turns[0],
        id: request.requestId,
        question: request.question,
        text: "正面：Q1 [S1]\n背面：A1",
        suggestedQuestions: [],
      }];
      return base;
    });
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.findAll('[data-role="studio-card"]')[2].trigger("click");
    expect(askMock).not.toHaveBeenCalled();
    const dialog = w.get('[data-role="flashcard-dialog"]');
    expect(dialog.text()).toContain("抽认卡");
    expect(dialog.get('[data-role="flashcard-sources"]').text()).toContain("1 个来源");
    await dialog.get('[data-role="flashcard-count"]').setValue("many");
    await dialog.get('[data-role="flashcard-difficulty"]').setValue("hard");
    await dialog.get('[data-role="flashcard-images"]').setValue("none");
    await dialog.get('[data-role="flashcard-language"]').setValue("en");
    await dialog.get('[data-role="flashcard-topic"]').setValue("注意力机制");
    await dialog.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="flashcard-dialog"]').exists()).toBe(false);
    const request = askMock.mock.calls[0][0] as ResearchRequest;
    expect(request.question).toContain("约 15 张");
    expect(request.question).toContain("困难");
    expect(request.question).toContain("不包含图片");
    expect(request.question).toContain("英文");
    expect(request.question).toContain("注意力机制");
    expect(request.mode).toBe("closeReading");
    expect(saveArtifactMock).toHaveBeenCalledTimes(1);
    const payload = saveArtifactMock.mock.calls[0][0] as Omit<StudioArtifact, "id" | "createdAt">;
    expect(payload.kind).toBe("flashcards");
    expect(payload.content).not.toContain("[S1]");
    expect(w.get('[data-role="note-reader"]').find('[data-role="flashcards"]').exists()).toBe(true);
    w.unmount();
  });

  it("closes the flashcards dialog without generating when cancelled", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.findAll('[data-role="studio-card"]')[2].trigger("click");
    expect(w.find('[data-role="flashcard-dialog"]').exists()).toBe(true);
    await w.get('[data-action="later"]').trigger("click");
    expect(w.find('[data-role="flashcard-dialog"]').exists()).toBe(false);
    expect(askMock).not.toHaveBeenCalled();
    w.unmount();
  });

  it("opens the quiz dialog and generates on confirm", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    askMock.mockImplementation(async (request: ResearchRequest) => {
      const base = structuredClone(CONVERSATION);
      base.turns = [{
        ...base.turns[0],
        id: request.requestId,
        question: request.question,
        text: "1. 术语 ____ 指神经电路策略。\n题型：填空题\n答案：NCP\n解析：原文缩写。",
        suggestedQuestions: [],
      }];
      return base;
    });
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.get('textarea[aria-label="研究问题"]').setValue("保留此研究草稿");
    await w.findAll('[data-role="studio-card"]')[3].trigger("click");
    expect(askMock).not.toHaveBeenCalled();
    const dialog = w.get('[data-role="quiz-dialog"]');
    expect(dialog.text()).toContain("测验");
    expect(dialog.get('[data-role="quiz-sources"]').text()).toContain("1 个来源");
    await dialog.findAll('[data-role="quiz-type-option"]')[1].trigger("click");
    await dialog.findAll('[data-role="quiz-type-option"]')[2].trigger("click");
    await dialog.get('[data-role="quiz-count"]').setValue("many");
    await dialog.get('[data-role="quiz-difficulty"]').setValue("hard");
    await dialog.get('[data-role="quiz-topic"]').setValue("RAN 架构");
    await dialog.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="quiz-dialog"]').exists()).toBe(false);
    const request = askMock.mock.calls[0][0] as ResearchRequest;
    expect(request.question).toContain("约 12–15 题");
    expect(request.question).toContain("困难");
    expect(request.question).toContain("只出以下题型：单选题、填空题");
    expect(request.question).toContain("主题：RAN 架构");
    expect(request.mode).toBe("claimCheck");
    expect(request).toMatchObject({ studio: true });
    expect(w.findAll('article > .question').map(node => node.text())).not.toContain(request.question);
    expect(w.findAll('article > .question').map(node => node.text())).toContain(CONVERSATION.turns[0].question);
    expect((w.get('textarea[aria-label="研究问题"]').element as HTMLTextAreaElement).value).toBe("保留此研究草稿");
    expect(saveArtifactMock).toHaveBeenCalledTimes(1);
    const payload = saveArtifactMock.mock.calls[0][0] as Omit<StudioArtifact, "id" | "createdAt">;
    expect(payload.kind).toBe("quiz");
    expect(w.get('[data-role="note-reader"]').find('[data-role="quiz"]').exists()).toBe(true);
    w.unmount();
  });

  it("closes the quiz dialog without generating when cancelled", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.findAll('[data-role="studio-card"]')[3].trigger("click");
    expect(w.find('[data-role="quiz-dialog"]').exists()).toBe(true);
    await w.get('[data-action="later"]').trigger("click");
    expect(w.find('[data-role="quiz-dialog"]').exists()).toBe(false);
    expect(askMock).not.toHaveBeenCalled();
    w.unmount();
  });

  it("opens the presentation dialog and saves the deck from the prompt", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    askMock.mockImplementation(async (request: ResearchRequest) => {
      const base = structuredClone(CONVERSATION);
      base.turns = [{
        ...base.turns[0],
        id: request.requestId,
        question: request.question,
        text: "<!DOCTYPE html><html><head><title>幻灯片</title></head><body>ok</body></html>",
        suggestedQuestions: [],
      }];
      return base;
    });
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.findAll('[data-role="studio-card"]')[4].trigger("click");
    expect(askMock).not.toHaveBeenCalled();
    const dialog = w.get('[data-role="deck-dialog"]');
    expect(dialog.text()).toContain("自定义演示文稿");
    expect(dialog.get('[data-role="deck-sources"]').text()).toContain("1 个来源");
    await dialog.findAll('[data-role="deck-format"]')[1].trigger("click");
    await dialog.get('[data-role="deck-duration"]').setValue("medium");
    await dialog.get('[data-role="deck-description"]').setValue("面向新手");
    await dialog.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="deck-dialog"]').exists()).toBe(false);
    const request = askMock.mock.calls[0][0] as ResearchRequest;
    expect(request.question).toContain("演示用幻灯片");
    expect(request.question).toContain("约 10 分钟");
    expect(request.question).toContain("面向新手");
    expect(saveArtifactMock).toHaveBeenCalledTimes(1);
    expect((saveArtifactMock.mock.calls[0][0] as Omit<StudioArtifact, "id" | "createdAt">).kind).toBe("html");
    w.unmount();
  });

  it("checks the outline first when requested, then generates from it", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    let call = 0;
    askMock.mockImplementation(async (request: ResearchRequest) => {
      call += 1;
      const base = structuredClone(CONVERSATION);
      base.turns = [{
        ...base.turns[0],
        id: request.requestId,
        question: request.question,
        text: call === 1
          ? "- 第 1 页：封面\n- 第 2 页：方法"
          : "<!DOCTYPE html><html><body>ok</body></html>",
        suggestedQuestions: [],
      }];
      return base;
    });
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.findAll('[data-role="studio-card"]')[4].trigger("click");
    await w.get('[data-role="deck-outline-toggle"]').trigger("click");
    await w.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(saveArtifactMock).not.toHaveBeenCalled();
    const first = askMock.mock.calls[0][0] as ResearchRequest;
    expect(first.question).toContain("幻灯片大纲");
    expect(first.question).toContain("不要生成 HTML");
    const outlineDialog = w.get('[data-role="deck-outline-dialog"]');
    const textarea = outlineDialog.get('[data-role="deck-outline-text"]');
    expect((textarea.element as HTMLTextAreaElement).value).toContain("- 第 1 页：封面");
    await textarea.setValue("- 第 1 页：封面（已修改）\n- 第 2 页：方法");
    await outlineDialog.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="deck-outline-dialog"]').exists()).toBe(false);
    const second = askMock.mock.calls[1][0] as ResearchRequest;
    expect(second.question).toContain("请严格依据以下幻灯片大纲生成");
    expect(second.question).toContain("- 第 1 页：封面（已修改）");
    expect(saveArtifactMock).toHaveBeenCalledTimes(1);
    w.unmount();
  });

  it("saves a Studio card's answer as an artifact and opens it", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    askMock.mockImplementation(async (request: ResearchRequest) => {
      const base = structuredClone(CONVERSATION);
      base.turns = [{
        ...base.turns[0],
        id: request.requestId,
        question: request.question,
        text: "## 研究报告\n\n这是结论 [S1]。",
        suggestedQuestions: [],
      }];
      return base;
    });
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.get('[data-role="studio-card"]').trigger("click");
    const dialog = w.get('[data-role="report-dialog"]');
    expect(dialog.text()).toContain("创建报告");
    await dialog.find('[data-value="document"]').trigger("click");
    await dialog.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(saveArtifactMock).toHaveBeenCalledTimes(1);
    const payload = saveArtifactMock.mock.calls[0][0] as Omit<StudioArtifact, "id" | "createdAt">;
    expect(payload.kind).toBe("report");
    expect(payload.title).toBe("研究报告");
    expect(payload.content).toContain("## 研究报告");
    expect(payload.content).not.toContain("[S1]");
    const reader = w.get('[data-role="note-reader"]');
    expect(reader.find(".reader-body").html()).toContain("这是结论");
    w.unmount();
  });

  it("opens the report dialog and generates an interactive HTML report with the edited template", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    askMock.mockImplementation(async (request: ResearchRequest) => {
      const base = structuredClone(CONVERSATION);
      base.turns = [{
        ...base.turns[0],
        id: request.requestId,
        question: request.question,
        text: "<!DOCTYPE html><html><head><title>学习概览</title></head><body>交互内容</body></html>",
        suggestedQuestions: [],
      }];
      return base;
    });
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.get('[data-role="studio-card"]').trigger("click");
    expect(askMock).not.toHaveBeenCalled();
    const dialog = w.get('[data-role="report-dialog"]');
    expect(dialog.findAll('[data-role="report-format"]').length).toBe(2);
    expect(dialog.findAll('[data-role="report-format"]')[0].classes()).toContain("selected");
    await dialog.get('[data-action="edit-template"]').trigger("click");
    await dialog.get('[data-role="report-template-name"]').setValue("专题速览");
    await dialog.get('[data-role="report-template-description"]').setValue("只看核心结论");
    await dialog.get('[data-action="save-template"]').trigger("click");
    await dialog.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(w.find('[data-role="report-dialog"]').exists()).toBe(false);
    const request = askMock.mock.calls[0][0] as ResearchRequest;
    expect(request.question).toContain("HTML 互动式报告");
    expect(request.question).toContain("专题速览——只看核心结论");
    expect(saveArtifactMock).toHaveBeenCalledTimes(1);
    const payload = saveArtifactMock.mock.calls[0][0] as Omit<StudioArtifact, "id" | "createdAt">;
    expect(payload.kind).toBe("report");
    expect(payload.title).toBe("学习概览");
    expect(w.get('[data-role="note-reader"]').find('[data-role="artifact-frame"]').exists()).toBe(true);
    w.unmount();
  });

  it("closes the report dialog without generating when cancelled", async () => {
    loadHistoryMock.mockResolvedValue([CONVERSATION]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.get('[data-role="studio-card"]').trigger("click");
    expect(w.find('[data-role="report-dialog"]').exists()).toBe(true);
    await w.get('[data-role="report-dialog"] [data-action="later"]').trigger("click");
    expect(w.find('[data-role="report-dialog"]').exists()).toBe(false);
    expect(askMock).not.toHaveBeenCalled();
    w.unmount();
  });

  it("turns an HTML answer into a slim launcher instead of raw markup", async () => {
    loadHistoryMock.mockResolvedValue([{
      ...CONVERSATION,
      turns: [{
        ...CONVERSATION.turns[0],
        id: "html-turn",
        question: "生成 HTML",
        text: "<!DOCTYPE html><html><head><title>图谱</title></head><body>ok</body></html>",
      }],
    }]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    expect(w.find(".answer").text()).not.toContain("<!DOCTYPE html>");
    const link = w.get('[data-role="artifact-link"]');
    expect(link.text()).toContain("图谱");
    await link.trigger("click");
    const reader = w.get('[data-role="note-reader"]');
    expect(reader.find('[data-role="artifact-frame"]').attributes("srcdoc")).toContain("<!DOCTYPE html>");
    w.unmount();
  });

  it("reveals the Studio column when a chat launcher opens a reader", async () => {
    loadHistoryMock.mockResolvedValue([{
      ...CONVERSATION,
      turns: [{
        ...CONVERSATION.turns[0],
        id: "html-turn",
        question: "生成演示文稿",
        text: "<!DOCTYPE html><html><head><title>图谱</title></head><body>ok</body></html>",
      }],
    }]);
    const w = mountAssistant();
    await flushPromises();
    await openConversation(w);
    await w.get('[data-role="studio-toggle"]').trigger("click");
    expect(w.find('[data-role="studio"]').exists()).toBe(false);
    await w.get('[data-role="artifact-link"]').trigger("click");
    expect(w.find('[data-role="studio"]').exists()).toBe(true);
    expect(w.find('[data-role="studio"] [data-role="note-reader"]').exists()).toBe(true);
    w.unmount();
  });

  it("lets the Studio reading pane be resized by dragging its edge", async () => {
    const artifact: StudioArtifact = {
      id: "art-drag",
      notebookId: "",
      kind: "report",
      title: "拖拽测试",
      content: "## 结论\n\n正文",
      sourceIds: [],
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-role="studio-artifact"] button').trigger("click");
    expect(w.find('[data-role="studio-resizer"]').exists()).toBe(true);
    const resizer = w.get('[data-role="studio-resizer"]');
    await resizer.trigger("pointerdown", { clientX: 1000, clientY: 100, button: 0 });
    window.dispatchEvent(new MouseEvent("pointermove", { clientX: 900, bubbles: true }));
    await flushPromises();
    expect(w.get("main").attributes("style")).toContain("520px");
    expect(w.get("main").classes()).toContain("studio-resizing");
    window.dispatchEvent(new MouseEvent("pointerup", { clientX: 900, bubbles: true }));
    await flushPromises();
    expect(w.get("main").classes()).not.toContain("studio-resizing");
    expect(document.body.style.cursor).toBe("");
    w.unmount();
  });

  it("toggles fullscreen for the inline Studio reader", async () => {
    const artifact: StudioArtifact = {
      id: "art-full",
      notebookId: "",
      kind: "html",
      title: "幻灯片",
      content: "<!DOCTYPE html><html><body>ok</body></html>",
      sourceIds: [],
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-role="studio-artifact"] button').trigger("click");
    await w.get('[data-action="toggle-fullscreen"]').trigger("click");
    expect(w.get(".reader-inline").classes()).toContain("reader-fullscreen");
    expect(w.find('[data-role="studio-resizer"]').exists()).toBe(false);
    await w.get('[data-action="toggle-fullscreen"]').trigger("click");
    expect(w.get(".reader-inline").classes()).not.toContain("reader-fullscreen");
    expect(w.find('[data-role="studio-resizer"]').exists()).toBe(true);
    w.unmount();
  });

  it("opens an artifact inside the Studio column instead of a modal overlay", async () => {
    const artifact: StudioArtifact = {
      id: "art-inline",
      notebookId: "nb-1",
      kind: "report",
      title: "结构化报告",
      content: "## 结论\n\n正文",
      sourceIds: ["a"],
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    loadNotebooksMock.mockResolvedValue([{ id: "nb-1", title: "专题 A", notes: [] }]);
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-role="studio-artifact"] button').trigger("click");
    const studio = w.get('[data-role="studio"]');
    expect(studio.find('[data-role="note-reader"]').exists()).toBe(true);
    expect(studio.find(".reader-inline").exists()).toBe(true);
    expect(w.find(".reader-overlay").exists()).toBe(false);
    expect(w.get("main").classes()).toContain("studio-reading");
    expect(studio.text()).not.toContain("演示文稿");
    w.unmount();
  });

  it("revises one section from the reader and keeps the original", async () => {
    const artifact: StudioArtifact = {
      id: "art-r",
      notebookId: "",
      kind: "report",
      title: "调研报告",
      content: "# 报告\n\n## 背景\n背景内容。\n\n## 方法\n旧方法内容。\n\n## 结论\n结论内容。\n",
      sourceIds: ["paper-demo"],
      createdAt: 1,
    };
    const revised: StudioArtifact = { ...artifact, id: "art-r2", createdAt: 2, content: "# 报告\n\n## 背景\n背景内容。\n\n## 方法\n新的两步闭环。\n\n## 结论\n结论内容。\n", prompt: "修订自 art-r（## 方法）：把方法改成两步闭环" };
    listArtifactsMock.mockResolvedValue([artifact]);
    reviseArtifactMock.mockResolvedValue(revised);
    const w = mountAssistant();
    await flushPromises();
    await w.findAll('[data-role="studio-artifact"] button')[0]!.trigger("click");
    expect(w.find('[data-role="note-reader"]').exists()).toBe(true);
    await w.get('[data-action="revise-artifact"]').trigger("click");
    const form = w.get('[data-role="revise-form"]');
    await form.get('[data-role="revise-instruction"]').setValue("把方法改成两步闭环");
    await form.get('[data-role="revise-section"]').setValue("## 方法");
    await form.get('[data-action="revise-submit"]').trigger("click");
    await flushPromises();
    expect(reviseArtifactMock).toHaveBeenCalledWith("art-r", "把方法改成两步闭环", "## 方法");
    expect(w.get('[data-role="note-reader"]').text()).toContain("新的两步闭环");
    expect(w.get('[data-role="artifact-notice"]').text()).toContain("原版保留");
    await w.get('[data-action="close-reader"]').trigger("click");
    expect(w.findAll('[data-role="studio-artifact"]').length).toBe(2);
    w.unmount();
  });

  it("deletes an artifact from the Studio list", async () => {
    const artifact: StudioArtifact = {
      id: "art-9",
      notebookId: "",
      kind: "html",
      title: "交互网页",
      content: "<!DOCTYPE html><html><body>hi</body></html>",
      sourceIds: [],
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-role="studio-artifact"] [data-action="artifact-menu"]').trigger("click");
    await w.get('[data-role="studio-artifact"] [data-action="delete-artifact"]').trigger("click");
    await flushPromises();
    expect(deleteArtifactMock).toHaveBeenCalledWith("art-9");
    expect(w.find('[data-role="studio-artifact"]').exists()).toBe(false);
    w.unmount();
  });
  it("opens a presentation context menu with slideshow, export, info and tab actions", async () => {
    const artifact: StudioArtifact = {
      id: "art-deck",
      notebookId: "",
      kind: "html",
      title: "结构化图谱",
      content: '<!DOCTYPE html><html><body><section class="slide"><h1>封面</h1></section></body></html>',
      sourceIds: ["paper-demo"],
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    const w = mountAssistant();
    await flushPromises();
    const item = w.get('[data-role="studio-artifact"]');
    await item.get('[data-action="artifact-menu"]').trigger("click");
    const menu = item.get('[data-role="artifact-menu"]');
    for (const action of ["start-slideshow", "rename-artifact", "export-pdf", "export-pptx", "artifact-info", "open-artifact-tab", "delete-artifact"]) {
      expect(menu.find(`[data-action="${action}"]`).exists(), action).toBe(true);
    }
    expect(menu.text()).not.toContain("分享");
    expect(menu.text()).not.toContain("修改");
    await item.get('[data-action="artifact-menu"]').trigger("click");
    expect(item.find('[data-role="artifact-menu"]').exists()).toBe(false);

    await item.get('[data-action="artifact-menu"]').trigger("click");
    await item.get('[data-action="export-pdf"]').trigger("click");
    await flushPromises();
    expect(exportArtifactMock).toHaveBeenCalledWith("art-deck", "pdf");
    expect(w.get('[data-role="artifact-notice"]').text()).toContain("已导出 PDF");

    await item.get('[data-action="artifact-menu"]').trigger("click");
    await item.get('[data-action="export-pptx"]').trigger("click");
    await flushPromises();
    expect(exportArtifactMock).toHaveBeenCalledWith("art-deck", "pptx");

    await item.get('[data-action="artifact-menu"]').trigger("click");
    await item.get('[data-action="open-artifact-tab"]').trigger("click");
    await flushPromises();
    expect(openArtifactPageMock).toHaveBeenCalledWith("art-deck");

    await item.get('[data-action="artifact-menu"]').trigger("click");
    await item.get('[data-action="artifact-info"]').trigger("click");
    const info = w.get('[data-role="artifact-info"]');
    expect(info.get('[data-role="artifact-prompt"]').text()).toContain("没有记录提示词");
    expect(info.get('[data-role="artifact-sources"]').text()).toContain("Mistral 7B");
    await info.get('[data-action="close-info"]').trigger("click");
    expect(w.find('[data-role="artifact-info"]').exists()).toBe(false);
    w.unmount();
  });

  it("keeps presentation-only actions hidden for non-HTML artifacts", async () => {
    const artifact: StudioArtifact = {
      id: "art-report",
      notebookId: "",
      kind: "report",
      title: "研究报告",
      content: "## 结论\n\n正文",
      sourceIds: [],
      prompt: "写一份研究报告",
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    const w = mountAssistant();
    await flushPromises();
    const item = w.get('[data-role="studio-artifact"]');
    await item.get('[data-action="artifact-menu"]').trigger("click");
    const menu = item.get('[data-role="artifact-menu"]');
    for (const action of ["start-slideshow", "export-pdf", "export-pptx", "open-artifact-tab"]) {
      expect(menu.find(`[data-action="${action}"]`).exists(), action).toBe(false);
    }
    expect(menu.find('[data-action="rename-artifact"]').exists()).toBe(true);
    expect(menu.find('[data-action="artifact-info"]').exists()).toBe(true);
    expect(menu.find('[data-action="delete-artifact"]').exists()).toBe(true);
    await item.get('[data-action="artifact-info"]').trigger("click");
    expect(w.get('[data-role="artifact-info"] [data-role="artifact-prompt"]').text()).toContain("写一份研究报告");
    w.unmount();
  });

  it("renames an artifact inline and starts the slideshow in fullscreen", async () => {
    const artifact: StudioArtifact = {
      id: "art-deck",
      notebookId: "",
      kind: "html",
      title: "旧标题",
      content: '<!DOCTYPE html><html><body><section class="slide"><h1>封面</h1></section></body></html>',
      sourceIds: [],
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    const w = mountAssistant();
    await flushPromises();
    const item = w.get('[data-role="studio-artifact"]');
    await item.get('[data-action="artifact-menu"]').trigger("click");
    await item.get('[data-action="rename-artifact"]').trigger("click");
    const form = item.get('[data-role="artifact-rename"]');
    await form.get('[data-role="rename-input"]').setValue("新标题");
    await form.trigger("submit.prevent");
    await flushPromises();
    expect(renameArtifactMock).toHaveBeenCalledWith("art-deck", "新标题");
    expect(w.get('[data-role="studio-artifact"]').text()).toContain("新标题");
    expect(w.find('[data-role="artifact-rename"]').exists()).toBe(false);

    await w.get('[data-role="studio-artifact"] [data-action="artifact-menu"]').trigger("click");
    await w.get('[data-role="studio-artifact"] [data-action="start-slideshow"]').trigger("click");
    expect(w.get(".reader-inline").classes()).toContain("reader-fullscreen");
    expect(w.get('[data-role="note-reader"]').find('[data-role="artifact-frame"]').exists()).toBe(true);
    w.unmount();
  });

  it("cancels an inline rename with Escape and ignores cancelled exports", async () => {
    const artifact: StudioArtifact = {
      id: "art-deck",
      notebookId: "",
      kind: "html",
      title: "旧标题",
      content: "<!DOCTYPE html><html><body>ok</body></html>",
      sourceIds: [],
      createdAt: 1,
    };
    listArtifactsMock.mockResolvedValue([artifact]);
    exportArtifactMock.mockRejectedValueOnce("已取消保存");
    const w = mountAssistant();
    await flushPromises();
    const item = w.get('[data-role="studio-artifact"]');
    await item.get('[data-action="artifact-menu"]').trigger("click");
    await item.get('[data-action="rename-artifact"]').trigger("click");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await flushPromises();
    expect(w.find('[data-role="artifact-rename"]').exists()).toBe(false);
    expect(renameArtifactMock).not.toHaveBeenCalled();

    await item.get('[data-action="artifact-menu"]').trigger("click");
    await item.get('[data-action="export-pdf"]').trigger("click");
    await flushPromises();
    expect(w.find('[role="alert"]').exists()).toBe(false);
    w.unmount();
  });

  it("shows only the open knowledge base's Studio artifacts, notes and tasks", async () => {
    loadNotebooksMock.mockResolvedValue([
      { id: "g1", title: "库一", sources: ["paper-demo"], notes: [{ id: "n1", title: "笔记一", text: "甲" }] },
      { id: "g2", title: "库二", sources: ["paper-two"], notes: [{ id: "n2", title: "笔记二", text: "乙" }] },
    ]);
    const artifact = (id: string, notebookId: string, title: string) => ({
      id, notebookId, kind: "report", title, content: "## 正文", sourceIds: ["paper-demo"], createdAt: 1,
    });
    listArtifactsMock.mockResolvedValue([artifact("art-g1", "g1", "库一产出"), artifact("art-g2", "g2", "库二产出")]);
    const task = (id: string, notebookId: string, kind: string) => ({
      id, kind, mode: "closeReading", question: "生成", sourceIds: [], notebookId,
      status: "failed", error: "x", createdAt: 1, updatedAt: 2,
    });
    listTasksMock.mockResolvedValue([task("t-g1", "g1", "report"), task("t-g2", "g2", "quiz")]);
    const w = mountAssistant([
      { id: "g1", name: "库一", paperIds: ["paper-demo"] },
      { id: "g2", name: "库二", paperIds: ["paper-two"] },
    ]);
    await flushPromises();
    expect(listArtifactsMock).toHaveBeenCalledWith("g1");
    expect(w.get('[data-role="studio-artifacts"]').text()).toContain("库一产出");
    expect(w.text()).not.toContain("库二产出");
    expect(w.get('[data-role="studio-note"]').text()).toContain("笔记一");
    expect(w.text()).not.toContain("笔记二");
    expect(w.findAll('[data-role="studio-task"]').length).toBe(1);
    expect(w.get('[data-role="studio-task"]').text()).toContain("报告");
    expect(w.get('[data-role="studio-tasks"]').text()).not.toContain("测验");

    const assistant = w.vm as unknown as { setSources: (ids: string[], topic?: string) => void };
    assistant.setSources(["paper-two"], "g2");
    await flushPromises();
    expect(listArtifactsMock).toHaveBeenLastCalledWith("g2");
    expect(w.get('[data-role="studio-artifacts"]').text()).toContain("库二产出");
    expect(w.text()).not.toContain("库一产出");
    expect(w.get('[data-role="studio-note"]').text()).toContain("笔记二");
    expect(w.findAll('[data-role="studio-task"]').length).toBe(1);
    expect(w.get('[data-role="studio-task"]').text()).toContain("测验");
    w.unmount();
  });

  it("scopes Studio content to a standalone NotebookLM notebook", async () => {
    listArtifactsMock.mockResolvedValue([
      { id: "art-local", notebookId: "g1", kind: "report", title: "本地产出", content: "a", sourceIds: [], createdAt: 1 },
      { id: "art-remote", notebookId: "notebooklm:nb-9", kind: "report", title: "远端产出", content: "b", sourceIds: [], createdAt: 2 },
    ]);
    const w = mountAssistant([{ id: "g1", name: "库一", paperIds: ["paper-demo"] }]);
    await flushPromises();
    expect(w.text()).toContain("本地产出");
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-9", "波束空间论文");
    await flushPromises();
    expect(listArtifactsMock).toHaveBeenLastCalledWith("notebooklm:nb-9");
    expect(w.get('[data-role="studio-artifacts"]').text()).toContain("远端产出");
    expect(w.text()).not.toContain("本地产出");
    w.unmount();
  });

  it("groups memories by active/paused/invalidated with counts", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listMindsMock.mockResolvedValue([
      { id: "mem-a", scope: "paper:p", title: "生效", content: "c", sourceIds: [], createdAt: 1, updatedAt: 1, state: "active" },
      { id: "mem-b", scope: "paper:p", title: "暂停", content: "c", sourceIds: [], createdAt: 2, updatedAt: 2, state: "paused", stateReason: "用户暂停" },
      { id: "mem-c", scope: "paper:p", title: "失效", content: "c", sourceIds: [], createdAt: 3, updatedAt: 3, state: "invalidated", stateReason: "结论有误" },
    ]);
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-role="memory-toggle"]').trigger("click");
    await flushPromises();
    const panel = w.get('[data-role="memory-panel"]');
    expect(panel.get('[data-role="memory-group-active"]').text()).toContain("生效中（1）");
    expect(panel.get('[data-role="memory-group-paused"]').text()).toContain("已暂停（1）");
    expect(panel.get('[data-role="memory-group-invalidated"]').text()).toContain("已失效（1）");
    w.unmount();
  });

  it("creates a memory manually from the panel form", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listMindsMock.mockResolvedValue([]);
    saveMindMock.mockResolvedValue({
      id: "mem-new", scope: "paper:demo", title: "记号", content: "R = A·B",
      sourceIds: [], createdAt: 9, updatedAt: 9, state: "active",
    });
    const w = mountAssistant();
    await flushPromises();
    await w.get('[data-role="memory-toggle"]').trigger("click");
    await flushPromises();
    const form = w.get('[data-role="memory-create"]');
    // scope 现在是下拉；options: 全局 + （当前会话无 notebook/单论文时）当前论文
    const scopeSelect = form.get('[data-role="memory-new-scope"]') as unknown as { element: HTMLSelectElement; findAll: (s: string) => { element: { value: string } }[]; setValue: (v: string) => Promise<void>; trigger: (e: string) => Promise<void> };
    const optionValues = scopeSelect.findAll('option').map(o => o.element.value);
    expect(optionValues).toContain("global");
    const opt = document.createElement("option");
    opt.value = "paper:demo";
    scopeSelect.element.appendChild(opt);
    scopeSelect.element.value = "paper:demo";
    await scopeSelect.trigger("change");
    expect((scopeSelect.element as HTMLSelectElement).value).toBe("paper:demo");
    await form.get('[data-role="memory-new-title"]').setValue("记号");
    await form.get('[data-role="memory-new-content"]').setValue("R = A·B");
    await form.get('[data-role="memory-new-kind"]').setValue("preference");
    await form.trigger("submit");
    await flushPromises();
    expect(saveMindMock).toHaveBeenCalledWith({ scope: "paper:demo", title: "记号", content: "R = A·B", kind: "preference" });
    const panel = w.get('[data-role="memory-panel"]');
    expect(panel.text()).toContain("记号");
    w.unmount();
  });

  it("asks once before attaching local memories to a NotebookLM prompt", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listMindsMock.mockResolvedValue([
      { id: "mem-a", scope: "conversation:conv-1", title: "偏好", content: "先给结论", sourceIds: [], createdAt: 1, updatedAt: 1, state: "active" },
    ]);
    const conversation: ResearchConversation = {
      ...structuredClone(CONVERSATION),
      turns: [{ ...structuredClone(CONVERSATION.turns[0]), provider: "notebooklm" }],
    };
    askMock.mockResolvedValue(conversation);
    localStorage.setItem("matrixstudy.notebooklm.standalone", JSON.stringify({
      notebookId: "nb-1", sources: { "paper-demo": "remote-1" },
    }));
    const w = mountAssistant();
    await flushPromises();
    // 先打开记忆面板让 memories 装载；选中来源后引擎自动路由到 NotebookLM
    await w.get('[data-role="memory-toggle"]').trigger("click");
    await flushPromises();
    await w.find('[data-source-check="paper-demo"]').setValue(true);
    await flushPromises();
    expect(w.get('[data-role="engine-chip"]').attributes("data-engine")).toBe("notebooklm");
    const toggle = w.get('[data-role="attach-memory-toggle"]');
    expect(toggle.text()).toContain("将发送至 NotebookLM");
    await toggle.get('input[type="checkbox"]').setValue(true);
    const input = w.find('textarea[aria-label="研究问题"]');
    expect(input.exists()).toBe(true);
    await input.setValue("总结一下");
    await w.get('form.composer button[type="submit"]').trigger("submit");
    await flushPromises();
    const calls = askMock.mock.calls;
    const request = calls[calls.length - 1][0] as { attachMemory?: boolean };
    expect(request.attachMemory).toBe(true);
    w.unmount();
  });

  it("auto-routes a fully bound topic to NotebookLM with no engine picker", async () => {
    loadHistoryMock.mockResolvedValue([]);
    localStorage.setItem("matrixstudy.notebooklm.topic-1", JSON.stringify({
      notebookId: "nb-9", sources: { "paper-demo": "remote-9" },
    }));
    const w = mountAssistant([{ id: "topic-1", name: "爱立信文献", paperIds: ["paper-demo"] }]);
    await flushPromises();
    const assistant = w.vm as unknown as { setSources: (ids: string[], topicId?: string) => void };
    assistant.setSources(["paper-demo"], "topic-1");
    await flushPromises();
    // 不再出现引擎下拉；芯片自动指向 NotebookLM，给出扩展入口。
    expect(w.find(".engine-label").exists()).toBe(false);
    const chip = w.get('[data-role="engine-chip"]');
    expect(chip.attributes("data-engine")).toBe("notebooklm");
    expect(chip.text()).toContain("NotebookLM");
    expect(w.get('[data-action="engine-extend"]').text()).toContain("MatrixStudy");
    askMock.mockResolvedValue({
      ...structuredClone(CONVERSATION),
      turns: [{ ...structuredClone(CONVERSATION.turns[0]), provider: "notebooklm" }],
    });
    await w.find('textarea[aria-label="研究问题"]').setValue("总结");
    await w.get('form.composer button[type="submit"]').trigger("submit");
    await flushPromises();
    const calls = askMock.mock.calls;
    const request = calls[calls.length - 1][0] as { notebooklm?: unknown };
    expect(request.notebooklm).toBeDefined();
    w.unmount();
  });

  it("routes unbound threads to MatrixStudy without a manual binding panel", async () => {
    loadHistoryMock.mockResolvedValue([]);
    const w = mountAssistant([{ id: "topic-1", name: "爱立信文献", paperIds: ["paper-demo"] }]);
    await flushPromises();
    const assistant = w.vm as unknown as { setSources: (ids: string[], topicId?: string) => void };
    assistant.setSources(["paper-demo"], "topic-1");
    await flushPromises();
    const chip = w.get('[data-role="engine-chip"]');
    expect(chip.attributes("data-engine")).toBe("matrixstudy");
    expect(chip.text()).toContain("MatrixStudy");
    expect(w.find('[data-action="engine-bind"]').exists()).toBe(false);
    expect(w.find("fieldset").exists()).toBe(false);
    w.unmount();
  });

  it("auto-binds a remote notebook whose title matches the topic", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmNotebooksMock.mockResolvedValue([{ id: "nb-match", title: "爱立信文献" }]);
    const w = mountAssistant([{ id: "topic-1", name: "爱立信文献", paperIds: ["paper-demo"] }]);
    await flushPromises();
    const assistant = w.vm as unknown as { setSources: (ids: string[], topicId?: string) => void };
    assistant.setSources(["paper-demo"], "topic-1");
    await flushPromises();
    await flushPromises();
    const binding = JSON.parse(localStorage.getItem("matrixstudy.notebooklm.topic-1")!) as { notebookId: string };
    expect(binding.notebookId).toBe("nb-match");
    // 没有手动绑定面板。
    expect(w.find("fieldset").exists()).toBe(false);
    w.unmount();
  });

  it("shows only the opened NotebookLM notebook's sources and checks them all by default", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmSourcesMock.mockResolvedValue([
      { id: "src-a", title: "笔记本来源 A" },
      { id: "src-b", title: "笔记本来源 B" },
    ]);
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("8945ee75-e023-49db-95ac-ef2bb3f121e4", "波束空间论文");
    await flushPromises();
    expect(listLmSourcesMock).toHaveBeenCalledWith("8945ee75-e023-49db-95ac-ef2bb3f121e4");
    // 本地文献不出现在来源栏，只展示笔记本自己的来源。
    expect(w.find('[data-source-check="paper-demo"]').exists()).toBe(false);
    expect(w.get('[data-role="source-list"]').text()).toContain("笔记本来源 A");
    expect(w.get('[data-role="source-list"]').text()).toContain("笔记本来源 B");
    expect((w.get('[data-source-check="src-a"]').element as HTMLInputElement).checked).toBe(true);
    expect((w.get('[data-source-check="src-b"]').element as HTMLInputElement).checked).toBe(true);
    expect((w.get('[data-role="source-all"] input').element as HTMLInputElement).checked).toBe(true);
    // 取消勾选一篇后发送：只把剩余来源 ID 传给 NotebookLM。
    await w.find('[data-source-check="src-a"]').setValue(false);
    askMock.mockResolvedValue({
      ...structuredClone(CONVERSATION),
      turns: [{ ...structuredClone(CONVERSATION.turns[0]), provider: "notebooklm" }],
    });
    await w.find('textarea[aria-label="研究问题"]').setValue("这份资料主要讲什么？");
    await w.get('form.composer button[type="submit"]').trigger("submit");
    await flushPromises();
    const calls = askMock.mock.calls;
    const request = calls[calls.length - 1]?.[0] as ResearchRequest;
    expect(request.notebooklm?.notebookId).toBe("8945ee75-e023-49db-95ac-ef2bb3f121e4");
    expect(request.notebooklm?.sourceIds).toEqual(["src-b"]);
    w.unmount();
  });

  it("pulls the NotebookLM notebook's generated Studio items into the Studio panel", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmStudioMock.mockResolvedValue({
      notebookUrl: "https://notebook.google.com/notebook/nb-1",
      items: [
        {
          id: "deck-1", kind: "slide_deck", title: "t-SNE 数学原理可视化解析", status: "completed",
          createdAt: new Date(Date.now() - 4 * 3600_000).toISOString(), sourceCount: 51,
          errorReason: null, artifactUrl: "https://notebook.google.com/notebook/nb-1/artifact/deck-1",
        },
        {
          id: "mm-1", kind: "mind_map", title: "思维导图", status: "completed",
          createdAt: null, sourceCount: 0, errorReason: null, artifactUrl: null,
        },
      ],
    });
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-1", "波束空间论文");
    await flushPromises();
    await flushPromises();
    expect(listLmStudioMock).toHaveBeenCalledWith("nb-1");
    const list = w.get('[data-role="remote-studio"]');
    expect(list.text()).toContain("t-SNE 数学原理可视化解析");
    expect(list.text()).toContain("51 个来源");
    expect(list.text()).toContain("思维导图");
    // 点击演示文稿：下载后在应用内以 PDF 阅读器显示，不再跳转浏览器。
    downloadStudioMock.mockResolvedValue({
      artifactId: "deck-1", kind: "slide_deck", preview: "pdf",
      path: "/app/generated/notebooklm/nb-1/deck-1.pdf", text: null,
    });
    await w.get('[data-role="remote-studio-item"][data-kind="slide_deck"] button').trigger("click");
    await flushPromises();
    expect(downloadStudioMock).toHaveBeenCalledWith("nb-1", "deck-1", "slide_deck");
    expect(openUrlMock).not.toHaveBeenCalled();
    const reader = w.get('[data-role="note-reader"]');
    expect(reader.text()).toContain("t-SNE 数学原理可视化解析");
    expect(reader.get('[data-role="pdf-pages"]').attributes("data-src"))
      .toContain("deck-1.pdf");
    await reader.get('[data-action="close-reader"]').trigger("click");
    await flushPromises();
    // 思维导图 JSON 转换成嵌套列表后交给 MindMapView。
    downloadStudioMock.mockResolvedValue({
      artifactId: "mm-1", kind: "mind_map", preview: "mindmap",
      path: "/app/generated/notebooklm/nb-1/mm-1.json",
      text: JSON.stringify({ name: "根节点", children: [{ name: "分支一" }] }),
    });
    await w.get('[data-role="remote-studio-item"][data-kind="mind_map"] button').trigger("click");
    await flushPromises();
    expect(downloadStudioMock).toHaveBeenLastCalledWith("nb-1", "mm-1", "mind_map");
    expect(w.get('[data-role="note-reader"]').text()).toContain("根节点");
    expect(w.get('[data-role="note-reader"]').text()).toContain("分支一");
    w.unmount();
  });

  it("renders a downloaded NotebookLM report as markdown in the reader", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmStudioMock.mockResolvedValue({
      notebookUrl: "https://notebook.google.com/notebook/nb-1",
      items: [
        {
          id: "rpt-1", kind: "interactive_report", title: "交互式报告", status: "completed",
          createdAt: null, sourceCount: 3, errorReason: null, artifactUrl: null,
        },
      ],
    });
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-1", "波束空间论文");
    await flushPromises();
    await flushPromises();
    downloadStudioMock.mockResolvedValue({
      artifactId: "rpt-1", kind: "interactive_report", preview: "markdown",
      path: "/app/generated/notebooklm/nb-1/rpt-1.md", text: "## 报告要点\n\n这是**要点**。",
    });
    await w.get('[data-role="remote-studio-item"][data-kind="interactive_report"] button').trigger("click");
    await flushPromises();
    expect(downloadStudioMock).toHaveBeenCalledWith("nb-1", "rpt-1", "interactive_report");
    const reader = w.get('[data-role="note-reader"]');
    expect(reader.text()).toContain("交互式报告");
    expect(reader.html()).toContain("<strong>要点</strong>");
    expect(openUrlMock).not.toHaveBeenCalled();
    w.unmount();
  });

  it("keeps the Studio panel usable when downloading a NotebookLM item fails", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmStudioMock.mockResolvedValue({
      notebookUrl: "https://notebook.google.com/notebook/nb-1",
      items: [
        {
          id: "deck-1", kind: "slide_deck", title: "演示文稿", status: "completed",
          createdAt: null, sourceCount: 1, errorReason: null, artifactUrl: null,
        },
      ],
    });
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-1", "波束空间论文");
    await flushPromises();
    await flushPromises();
    downloadStudioMock.mockRejectedValue("下载超时");
    await w.get('[data-role="remote-studio-item"][data-kind="slide_deck"] button').trigger("click");
    await flushPromises();
    expect(w.text()).toContain("无法读取 NotebookLM 产出物：下载超时");
    // 失败后可以再次点击。
    expect(w.get('[data-role="remote-studio-item"][data-kind="slide_deck"] button').attributes("disabled")).toBeUndefined();
    expect(w.find('[data-role="note-reader"]').exists()).toBe(false);
    w.unmount();
  });

  it("shows an empty state when the NotebookLM notebook has not generated Studio content yet", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmStudioMock.mockResolvedValue({ notebookUrl: "https://notebook.google.com/notebook/nb-1", items: [] });
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-1", "波束空间论文");
    await flushPromises();
    await flushPromises();
    expect(w.get('[data-role="remote-studio-empty"]').text()).toContain("还没有生成内容");
    w.unmount();
  });

  it("keeps the Studio panel usable when the NotebookLM Studio list fails", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmStudioMock.mockRejectedValue("NotebookLM 请求超时，请稍后重试。");
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-1", "波束空间论文");
    await flushPromises();
    await flushPromises();
    expect(w.get('[data-role="remote-studio-error"]').text()).toContain("NotebookLM 请求超时");
    expect(w.get('[data-role="studio"]').text()).toContain("报告");
    w.unmount();
  });

  it("submits the deck dialog to NotebookLM for a notebook library and shows the finished deck", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmSourcesMock.mockResolvedValue([
      { id: "src-a", title: "来源 A" },
      { id: "src-b", title: "来源 B" },
    ]);
    listLmStudioMock.mockResolvedValue({ notebookUrl: "https://notebook.google.com/notebook/nb-1", items: [] });
    createDeckMock.mockResolvedValue({ artifactId: "deck-new", status: "in_progress" });
    const completed: NotebookLmStudioItem = {
      id: "deck-new", kind: "slide_deck", title: "状态估计新视角", status: "completed",
      createdAt: new Date().toISOString(), sourceCount: 2, errorReason: null,
      artifactUrl: "https://notebook.google.com/notebook/nb-1/artifact/deck-new",
    };
    getStudioItemMock.mockResolvedValue(completed);
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-1", "波束空间论文");
    await flushPromises();
    await flushPromises();
    const cards = w.findAll('[data-role="studio-card"]');
    await cards[4].trigger("click");
    // 远程 NotebookLM 不支持「检查幻灯片大纲」。
    expect(w.find('[data-role="deck-dialog"] [data-role="deck-outline-toggle"]').exists()).toBe(false);
    expect(w.get('[data-role="deck-sources"]').text()).toContain("2 个来源");
    const formats = w.findAll('[data-role="deck-format"]');
    await formats[1].trigger("click");
    await w.get('[data-role="deck-duration"]').setValue("short");
    await w.get('[data-role="deck-description"]').setValue("面向新手");
    await w.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    await flushPromises();
    expect(askMock).not.toHaveBeenCalled();
    expect(createDeckMock).toHaveBeenCalledWith({
      notebookId: "nb-1",
      sourceIds: ["src-a", "src-b"],
      slideFormat: "presenter_slides",
      slideLength: "short",
      language: "zh-CN",
      focusPrompt: "面向新手",
    });
    expect(getStudioItemMock).toHaveBeenCalledWith("nb-1", "deck-new");
    expect(w.get('[data-role="remote-studio"]').text()).toContain("状态估计新视角");
    expect(w.find('[data-role="remote-deck-status"]').exists()).toBe(false);
    expect(w.get('[data-role="artifact-notice"]').text()).toContain("演示文稿已生成");
    expect(w.find('[data-role="deck-dialog"]').exists()).toBe(false);
    w.unmount();
  });

  it("shows the pending deck immediately and replaces it when the poll finishes", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmSourcesMock.mockResolvedValue([{ id: "src-a", title: "来源 A" }]);
    listLmStudioMock.mockResolvedValue({ notebookUrl: "https://notebook.google.com/notebook/nb-1", items: [] });
    createDeckMock.mockResolvedValue({ artifactId: "deck-new", status: "queued" });
    let finish!: (item: NotebookLmStudioItem) => void;
    getStudioItemMock.mockImplementationOnce(() => new Promise<NotebookLmStudioItem>(resolve => { finish = resolve; }));
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-1", "波束空间论文");
    await flushPromises();
    await flushPromises();
    await w.findAll('[data-role="studio-card"]')[4].trigger("click");
    await w.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(w.get('[data-role="remote-deck-status"]').text()).toContain("正在 NotebookLM 生成演示文稿");
    const pending = w.get('[data-role="remote-studio-item"][data-status="queued"]');
    expect(pending.text()).toContain("正在生成演示文稿");
    finish({
      id: "deck-new", kind: "slide_deck", title: "最终演示文稿", status: "completed",
      createdAt: new Date().toISOString(), sourceCount: 1, errorReason: null,
      artifactUrl: "https://notebook.google.com/notebook/nb-1/artifact/deck-new",
    });
    await flushPromises();
    const done = w.get('[data-role="remote-studio-item"][data-status="completed"]');
    expect(done.text()).toContain("最终演示文稿");
    expect(w.find('[data-role="remote-studio-item"][data-status="queued"]').exists()).toBe(false);
    expect(w.find('[data-role="remote-deck-status"]').exists()).toBe(false);
    w.unmount();
  });

  it("reports the NotebookLM deck submission error without calling the local model", async () => {
    loadHistoryMock.mockResolvedValue([]);
    listLmSourcesMock.mockResolvedValue([{ id: "src-a", title: "来源 A" }]);
    createDeckMock.mockRejectedValue("NotebookLM 请求超时，请稍后重试。");
    const w = mountAssistant();
    await flushPromises();
    const assistant = w.vm as unknown as { openNotebookLmNotebook: (id: string, title?: string) => Promise<void> };
    await assistant.openNotebookLmNotebook("nb-1", "波束空间论文");
    await flushPromises();
    await flushPromises();
    await w.findAll('[data-role="studio-card"]')[4].trigger("click");
    await w.get('[data-action="generate"]').trigger("click");
    await flushPromises();
    expect(askMock).not.toHaveBeenCalled();
    expect(w.get('[data-role="remote-deck-error"]').text()).toContain("提交 NotebookLM 演示文稿失败");
    expect(w.get('[data-role="remote-deck-error"]').text()).toContain("NotebookLM 请求超时");
    w.unmount();
  });

  it("lets the user switch an auto-bound thread to MatrixStudy extension analysis", async () => {
    loadHistoryMock.mockResolvedValue([]);
    localStorage.setItem("matrixstudy.notebooklm.topic-1", JSON.stringify({
      notebookId: "nb-9", sources: { "paper-demo": "remote-9" },
    }));
    const w = mountAssistant([{ id: "topic-1", name: "爱立信文献", paperIds: ["paper-demo"] }]);
    await flushPromises();
    const assistant = w.vm as unknown as { setSources: (ids: string[], topicId?: string) => void };
    assistant.setSources(["paper-demo"], "topic-1");
    await flushPromises();
    await w.get('[data-action="engine-extend"]').trigger("click");
    expect(w.get('[data-role="engine-chip"]').attributes("data-engine")).toBe("matrixstudy");
    expect(w.get('[data-action="engine-auto"]').text()).toContain("NotebookLM");
    askMock.mockResolvedValue(structuredClone(CONVERSATION));
    await w.find('textarea[aria-label="研究问题"]').setValue("扩展");
    await w.get('form.composer button[type="submit"]').trigger("submit");
    await flushPromises();
    const calls = askMock.mock.calls;
    const request = calls[calls.length - 1][0] as { notebooklm?: unknown };
    expect(request.notebooklm).toBeUndefined();
    w.unmount();
  });


  it("renders LaTeX in the question bubble and the suggested-question chips", async () => {
    const conv = structuredClone(CONVERSATION);
    conv.turns[0].question = "S6 注意力 \\(\\alpha_{ij}\\) 怎么算？";
    conv.turns[0].suggestedQuestions = ["\\(\\alpha_{ij}\\) 与 \\(\\otimes\\) 的关系？"];
    loadHistoryMock.mockResolvedValue([conv]);
    const w = mountAssistant();
    await flushPromises();
    const question = w.get("p.question");
    expect(question.find(".katex").exists()).toBe(true);
    expect(question.text()).not.toContain("\\(");
    const chip = w.get('[data-role="suggestion"]');
    expect(chip.find(".katex").exists()).toBe(true);
    expect(chip.text()).not.toContain("\\(");
    w.unmount();
  });

});
