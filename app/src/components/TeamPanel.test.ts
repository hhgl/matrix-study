import { describe, expect, it, vi, beforeEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";

const apiMocks = vi.hoisted(() => ({
  planTeam: vi.fn<(request: unknown) => Promise<unknown>>(),
  runTeam: vi.fn<(request: unknown) => Promise<unknown>>(),
  startTeam: vi.fn<(runId: string, options?: unknown) => Promise<unknown>>(),
  updateTeamPlan: vi.fn<(runId: string, plan: unknown) => Promise<unknown>>(),
  getTeamRun: vi.fn<(runId: string) => Promise<unknown>>(),
  listTeamRuns: vi.fn(async (_notebookId?: string) => [] as unknown[]),
  cancelTeam: vi.fn<(runId: string) => Promise<unknown>>(),
  reportTeam: vi.fn<(runId: string, options: unknown) => Promise<unknown>>(),
  retryTeamTask: vi.fn<(runId: string, paperId: string) => Promise<unknown>>(),
  onTeamProgress: vi.fn(async (_handler: (p: unknown) => void) => () => {}),
}));

vi.mock("../api", () => apiMocks);
import TeamPanel from "./TeamPanel.vue";
import type { TeamRunView } from "../api";

function runView(overrides: Partial<TeamRunView> = {}): TeamRunView {
  return {
    id: "run-1",
    notebookId: "nb-1",
    question: "问题？",
    sourceIds: ["p1"],
    options: { autoStart: false, autoReport: true, concurrency: null, reportFormat: null, reportTemplate: null },
    status: "awaitingPlan",
    plan: {
      summary: "计划摘要",
      tasks: [{ paperId: "p1", title: "论文一", focus: "重点", questions: ["Q1"] }],
      skipped: [],
    },
    synthesis: null,
    reportArtifactId: null,
    error: null,
    createdAt: 1,
    updatedAt: 1,
    tasks: [],
    report: null,
    ...overrides,
  };
}

const baseProps = {
  notebookId: "nb-1",
  notebookTitle: "测试专题",
  sourceIds: ["p1"],
  paperTitles: { p1: "论文一" },
};

beforeEach(() => {
  vi.clearAllMocks();
});

describe("TeamPanel", () => {
  it("submits a plan request without auto start", async () => {
    apiMocks.planTeam.mockResolvedValue(runView());
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("这几篇论文的共识？");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();
    expect(apiMocks.planTeam).toHaveBeenCalledTimes(1);
    const request = apiMocks.planTeam.mock.calls[0][0] as Parameters<typeof import("../api").planTeam>[0];
    expect(request.notebookId).toBe("nb-1");
    expect(request.sourceIds).toEqual(["p1"]);
    expect(request.options.autoStart).toBe(false);
    expect(wrapper.text()).toContain("等待确认计划");
  });

  it("runs directly when auto start is checked", async () => {
    apiMocks.runTeam.mockResolvedValue(runView({ status: "completed", reportArtifactId: "art-1" }));
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("问题");
    await wrapper.find('input[type="checkbox"]').setValue(true);
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();
    expect(apiMocks.runTeam).toHaveBeenCalledTimes(1);
    expect(apiMocks.planTeam).not.toHaveBeenCalled();
  });

  it("shows editable plan and starts with updated tasks", async () => {
    apiMocks.planTeam.mockResolvedValue(runView());
    apiMocks.updateTeamPlan.mockImplementation(async (_runId: string, _plan: unknown) => {
      return runView();
    });
    apiMocks.startTeam.mockResolvedValue(runView({ status: "completed", reportArtifactId: "art-1" }));
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("问题");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();

    const focusInput = wrapper.find('input[aria-label="细读重点"]');
    expect(focusInput.exists()).toBe(true);
    await focusInput.setValue("新的重点");
    await wrapper.find('[data-action="team-begin"]').trigger("click");
    await flushPromises();
    expect(apiMocks.updateTeamPlan).toHaveBeenCalledTimes(1);
    const planArg = apiMocks.updateTeamPlan.mock.calls[0][1] as import("../api").TeamPlan;
    expect(planArg.tasks[0].focus).toBe("新的重点");
    expect(apiMocks.startTeam).toHaveBeenCalledTimes(1);
    expect(apiMocks.startTeam.mock.calls[0][0]).toBe("run-1");
  });

  it("shows per-task progress and latest step during reading", async () => {
    const view = runView({
      status: "reading",
      plan: null,
      tasks: [
        {
          id: "t1",
          runId: "run-1",
          paperId: "p1",
          title: "论文一",
          status: "running",
          digest: null,
          steps: [{ kind: "tool", name: "read_section", input: "1 Introduction", summary: "读取了引言" }],
          error: null,
          attempts: 1,
          startedAt: 1,
          finishedAt: null,
          updatedAt: 1,
        },
      ],
    });
    apiMocks.planTeam.mockResolvedValue(view);
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("问题");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();
    expect(wrapper.find('[data-task-id="p1"]').classes()).toContain("running");
    expect(wrapper.text()).toContain("read_section");
    expect(wrapper.text()).toContain("读取了引言");
    expect(wrapper.find('[data-action="team-cancel"]').exists()).toBe(true);
  });

  it("renders synthesis with consensus, conflicts and reading path", async () => {
    const view = runView({
      status: "ready",
      plan: null,
      synthesis: {
        overview: "总体结论",
        methodComparison: [],
        consensus: [{ point: "两篇都认为 X", paperIds: ["p1"], evidenceRefs: [] }],
        conflicts: [
          {
            topic: "方法选择",
            positions: [{ paperIds: ["p1"], claim: "A 更好", evidenceRefs: [] }],
          },
        ],
        gaps: ["缺少消融实验"],
        readingPath: [{ paperId: "p1", why: "基础", order: 1 }],
        coverage: { total: 1, completed: 1, failed: [], skipped: [], truncated: false },
      },
    });
    apiMocks.planTeam.mockResolvedValue(view);
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("问题");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();
    expect(wrapper.text()).toContain("总体结论");
    expect(wrapper.text()).toContain("两篇都认为 X");
    expect(wrapper.text()).toContain("方法选择");
    expect(wrapper.text()).toContain("A 更好");
    expect(wrapper.text()).toContain("缺少消融实验");
    expect(wrapper.text()).toContain("论文一：基础");
    expect(wrapper.find('[data-action="team-report"]').exists()).toBe(true);
  });

  it("requests the report from a ready run", async () => {
    const ready = runView({
      status: "ready",
      plan: null,
      tasks: [
        {
          id: "t1",
          runId: "run-1",
          paperId: "p1",
          title: "论文一",
          status: "completed",
          digest: null,
          steps: [],
          error: null,
          attempts: 1,
          startedAt: 1,
          finishedAt: 1,
          updatedAt: 1,
        },
      ],
      synthesis: {
        overview: "总",
        methodComparison: [],
        consensus: [],
        conflicts: [],
        gaps: [],
        readingPath: [],
        coverage: { total: 1, completed: 1, failed: [], skipped: [], truncated: false },
      },
    });
    apiMocks.planTeam.mockResolvedValue(ready);
    apiMocks.reportTeam.mockResolvedValue(
      runView({
        status: "completed",
        plan: null,
        reportArtifactId: "art-9",
        report: {
          id: "art-9",
          notebookId: "nb-1",
          kind: "report",
          title: "协同研读报告",
          content: "# 报告内容",
          sourceIds: ["p1"],
          createdAt: 1,
        },
      }),
    );
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("问题");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();
    await wrapper.find('[data-action="team-report"]').trigger("click");
    await flushPromises();
    expect(apiMocks.reportTeam).toHaveBeenCalledWith("run-1", expect.anything());
    expect(wrapper.text()).toContain("协同研读报告");
  });

  it("retries a failed task from the run view", async () => {
    const task = {
      id: "t1", runId: "run-1", paperId: "p1", title: "论文一",
      status: "failed" as const, digest: null, steps: [], error: "模型未返回内容，请重试。",
      attempts: 2, startedAt: 1, finishedAt: 2, updatedAt: 2,
    };
    apiMocks.planTeam.mockResolvedValue(runView({ status: "failed", plan: null, tasks: [task], error: "所有论文的细读都失败了。" }));
    const retried = runView({ status: "ready", plan: null, tasks: [{ ...task, status: "completed" as const, error: null }] });
    apiMocks.retryTeamTask.mockResolvedValue(retried);
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("问题");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();
    const btn = wrapper.find('[data-action="team-retry-task"]');
    expect(btn.exists()).toBe(true);
    await btn.trigger("click");
    await flushPromises();
    expect(apiMocks.retryTeamTask).toHaveBeenCalledWith("run-1", "p1");
    expect(wrapper.text()).toContain("汇总完成");
  });

  it("cancels an active run", async () => {
    apiMocks.planTeam.mockResolvedValue(runView({ status: "reading", plan: null }));
    apiMocks.cancelTeam.mockResolvedValue(runView({ status: "cancelled", plan: null }));
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("问题");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();
    await wrapper.find('[data-action="team-cancel"]').trigger("click");
    await flushPromises();
    expect(apiMocks.cancelTeam).toHaveBeenCalledWith("run-1");
    expect(wrapper.text()).toContain("已取消");
  });

  it("shows run errors from the backend", async () => {
    apiMocks.planTeam.mockResolvedValue(
      runView({ status: "failed", plan: null, error: "所有论文的细读都失败了。" }),
    );
    const wrapper = mount(TeamPanel, { props: baseProps });
    await wrapper.find("#team-question").setValue("问题");
    await wrapper.find("form").trigger("submit.prevent");
    await flushPromises();
    expect(wrapper.text()).toContain("所有论文的细读都失败了。");
  });

  it("lists and reopens history runs", async () => {
    apiMocks.listTeamRuns.mockResolvedValue([
      {
        id: "run-old",
        notebookId: "nb-1",
        question: "历史问题",
        sourceIds: ["p1"],
        options: { autoStart: true, autoReport: true, concurrency: null, reportFormat: null, reportTemplate: null },
        status: "completed",
        plan: null,
        synthesis: null,
        reportArtifactId: null,
        error: null,
        createdAt: 1,
        updatedAt: 2,
      },
    ]);
    apiMocks.getTeamRun.mockResolvedValue(runView({ status: "completed", reportArtifactId: "art-1" }));
    const wrapper = mount(TeamPanel, { props: baseProps });
    await flushPromises();
    expect(apiMocks.listTeamRuns).toHaveBeenCalledWith("nb-1");
    const historyButton = wrapper.findAll(".team-history button")[0];
    await historyButton.trigger("click");
    await flushPromises();
    expect(apiMocks.getTeamRun).toHaveBeenCalledWith("run-old");
    expect(wrapper.text()).toContain("已完成");
  });
});
