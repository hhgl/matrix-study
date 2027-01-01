import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import IdeaView from "./IdeaView.vue";
import type { BusinessProblem, IdeaCard } from "../api";

const listIdeaCards = vi.fn();
const saveIdeaCard = vi.fn();
const deleteIdeaCard = vi.fn();
const listBusinessProblems = vi.fn();
const addBusinessProblem = vi.fn();
const deleteBusinessProblem = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    listIdeaCards: (...a: unknown[]) => listIdeaCards(...a),
    saveIdeaCard: (...a: unknown[]) => saveIdeaCard(...a),
    deleteIdeaCard: (...a: unknown[]) => deleteIdeaCard(...a),
    listBusinessProblems: (...a: unknown[]) => listBusinessProblems(...a),
    addBusinessProblem: (...a: unknown[]) => addBusinessProblem(...a),
    deleteBusinessProblem: (...a: unknown[]) => deleteBusinessProblem(...a),
  };
});

function card(id: string, problem: string, maturity: IdeaCard["maturity"] = "green", topic = "通信 AI / AI-RAN"): IdeaCard {
  return {
    id,
    title: `卡片 ${id}`,
    trick: "置信度门控：残差超阈值才触发大模型",
    transfer: "质差根因分析的高频低时延回路",
    limits: "阈值需要在线标定",
    problem,
    techTags: ["动态门控", "状态解耦"],
    maturity,
    sourceTitle: "arXiv 2601.00001",
    sourceUrl: "https://arxiv.org/abs/2601.00001",
    affiliation: "东南大学",
    influence: "引用 1200+",
    heat: "hot",
    verified: "工业验证",
    openSource: "https://github.com/foo/bar",
    modelStructure: "复值 CNN 输入层 + 通道注意力 + 残差门控",
    mathTools: "复数域反向传播→不展开复数卷积的梯度推导",
    topic,
    createdAt: 1767000000000,
  };
}

const PROBLEMS: BusinessProblem[] = [
  { code: "P1", name: "多故障长尾质差识别" },
  { code: "P2", name: "端边侧算力约束" },
];

async function mountView() {
  const w = mount(IdeaView);
  await flushPromises();
  return w;
}

beforeEach(() => {
  vi.clearAllMocks();
  // 清掉上个用例记住的分类筛选（localStorage 持久化）
  localStorage.removeItem("idea.topic");
  listIdeaCards.mockResolvedValue([
    card("idea-1", "P2"),
    card("idea-2", "P1", "yellow"),
    card("idea-3", "P1", "green", "无线电地图"),
    card("idea-4", "P2", "yellow", ""),
  ]);
  listBusinessProblems.mockResolvedValue(PROBLEMS);
  addBusinessProblem.mockResolvedValue("P5");
  deleteBusinessProblem.mockResolvedValue(true);
  deleteIdeaCard.mockResolvedValue(true);
});

describe("IdeaView", () => {
  it("loads cards and problems, lists every card with maturity and problem badge", async () => {
    const w = await mountView();
    expect(listIdeaCards).toHaveBeenCalledWith(null);
    expect(w.findAll('[data-role="idea-cards"] .idea-card')).toHaveLength(4);
    expect(w.get('[data-idea-id="idea-1"] .card-title').text()).toContain("卡片 idea-1");
    expect(w.get('[data-idea-id="idea-1"] .card-problem').text()).toBe("P2");
    expect(w.get('[data-idea-id="idea-1"] .card-dot').classes()).toContain("green");
    // 溯源五元组：单位 / 热度 / 验证 / 开源 / 影响力
    const prov = w.get('[data-role="card-prov"]');
    expect(prov.text()).toContain("东南大学");
    expect(prov.text()).toContain("🔥 高热");
    expect(prov.text()).toContain("工业验证");
    expect(prov.get(".prov-item.repo").attributes("href")).toBe("https://github.com/foo/bar");
    expect(w.get('[data-idea-id="idea-1"] [data-role="card-influence"]').text()).toContain("引用 1200+");
    // 模型结构 + 数学工具两行
    expect(w.get('[data-idea-id="idea-1"] [data-role="card-model"]').text()).toContain("通道注意力");
    expect(w.get('[data-idea-id="idea-1"] [data-role="card-math"]').text()).toContain("复数域反向传播");
    // 业务问题 chips：全部 + P1 + P2
    expect(w.findAll("[data-problem]").map((chip) => chip.attributes("data-problem")))
      .toEqual(["", "P1", "P2"]);
  });

  it("filters cards by source topic chips", async () => {
    const w = await mountView();
    // 分类行只出现卡片里实际有过的分类（去空、去重、保序）
    expect(w.findAll("[data-role='idea-topics'] [data-topic]").map((chip) => chip.attributes("data-topic")))
      .toEqual(["", "通信 AI / AI-RAN", "无线电地图"]);
    // 卡片头部显示 topic 标签
    expect(w.get('[data-idea-id="idea-3"] .card-topic').text()).toBe("无线电地图");
    // 点分类过滤
    await w.get("[data-topic='无线电地图']").trigger("click");
    const shown = w.findAll('[data-role="idea-cards"] .idea-card');
    expect(shown).toHaveLength(1);
    expect(shown[0].attributes("data-idea-id")).toBe("idea-3");
    // 与业务问题双过滤叠加：P1 ∩ 无线电地图 = idea-3 一张
    await w.get('[data-problem="P1"]').trigger("click");
    const both = w.findAll('[data-role="idea-cards"] .idea-card');
    expect(both).toHaveLength(1);
    expect(both[0].attributes("data-idea-id")).toBe("idea-3");
    // 回到全部分类（业务问题 P1 仍生效 → idea-2、idea-3）
    await w.get('[data-topic=""]').trigger("click");
    expect(w.findAll('[data-role="idea-cards"] .idea-card')).toHaveLength(2);
    // 本地过滤，不重新请求
    expect(listIdeaCards).toHaveBeenCalledTimes(1);
  });

  it("filters cards by the picked business problem", async () => {
    const w = await mountView();
    await w.get('[data-problem="P1"]').trigger("click");
    const shown = w.findAll('[data-role="idea-cards"] .idea-card');
    expect(shown).toHaveLength(2);
    expect(shown.map((c) => c.attributes("data-idea-id"))).toEqual(["idea-2", "idea-3"]);
    // 本地过滤，不重新请求
    expect(listIdeaCards).toHaveBeenCalledTimes(1);
  });

  it("deletes a card and drops it from the list", async () => {
    const w = await mountView();
    await w.get('[data-action="idea-delete-idea-1"]').trigger("click");
    await flushPromises();
    expect(deleteIdeaCard).toHaveBeenCalledWith("idea-1");
    expect(w.findAll('[data-role="idea-cards"] .idea-card')).toHaveLength(3);
  });

  it("shows the empty-state hint when nothing is stored yet", async () => {
    listIdeaCards.mockResolvedValue([]);
    const w = await mountView();
    expect(w.get('[data-role="idea-empty"]').text()).toContain("提炼");
  });

  it("adds a business problem through the manage form", async () => {
    const w = await mountView();
    await w.get('[data-action="ideas-manage"]').trigger("click");
    const form = w.get('[data-role="idea-problem-add"]');
    await form.get('[data-input="idea-problem-code"]').setValue("p5");
    await form.get('[data-input="idea-problem-name"]').setValue("车联网协同感知");
    await form.get('[data-action="idea-problem-save"]').trigger("submit");
    await flushPromises();
    expect(addBusinessProblem).toHaveBeenCalledWith("p5", "车联网协同感知");
    expect(listBusinessProblems).toHaveBeenCalledTimes(2);
  });

  it("deletes a business problem in manage mode and clears the filter", async () => {
    const w = await mountView();
    await w.get('[data-problem="P1"]').trigger("click");
    await w.get('[data-action="ideas-manage"]').trigger("click");
    await w.get('[data-action="idea-problem-delete-P1"]').trigger("click");
    await flushPromises();
    expect(deleteBusinessProblem).toHaveBeenCalledWith("P1");
    // 当前筛选被清空
    expect(w.findAll('[data-role="idea-cards"] .idea-card')).toHaveLength(4);
  });
});
