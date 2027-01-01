import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import NewsView from "./NewsView.vue";
import { extractGithubRepo } from "../lib/distill";
import type { Course, FeedPaper } from "../api";

const discoverPapers = vi.fn();
const importPaper = vi.fn();
const translateMany = vi.fn();
const newsDigest = vi.fn();
const searchGithub = vi.fn();
const searchHn = vi.fn();
const searchHfDaily = vi.fn();
const fetchRadarRss = vi.fn();
const listIdeaCards = vi.fn();
const distillIdea = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    discoverPapers: (...a: unknown[]) => discoverPapers(...a),
    distillIdea: (...a: unknown[]) => distillIdea(...a),
    importPaper: (...a: unknown[]) => importPaper(...a),
    translateMany: (...a: unknown[]) => translateMany(...a),
    newsDigest: (...a: unknown[]) => newsDigest(...a),
    searchGithub: (...a: unknown[]) => searchGithub(...a),
    searchHn: (...a: unknown[]) => searchHn(...a),
    searchHfDaily: (...a: unknown[]) => searchHfDaily(...a),
    fetchRadarRss: (...a: unknown[]) => fetchRadarRss(...a),
    listIdeaCards: (...a: unknown[]) => listIdeaCards(...a),
  };
});

function paper(id: string, title: string, abstract = "An abstract about wireless AI."): FeedPaper {
  return {
    arxivId: id,
    version: `${id}v1`,
    title,
    authors: ["Alice", "Bob"],
    abstract,
    published: "2026-12-31",
    primaryCategory: "cs.LG",
    categories: [""].slice(0, 0),
    comment: "",
    journalRef: "",
    doi: "",
  };
}

const PAPERS: FeedPaper[] = [
  paper("2601.00001", "AI-RAN Beam Search"),
  paper("2601.00002", "Agentic Tool Use"),
];

async function mountView() {
  const w = mount(NewsView, {
    props: { visible: true } as never,
  });
  await flushPromises();
  return w;
}

beforeEach(() => {
  localStorage.clear();
  distillIdea.mockResolvedValue({ id: "idea-1", title: "门控 Idea", problem: "P1 算法验证" });
  // 默认两篇都「已入库」：既有用例只测手动提炼，不被自动提炼干扰
  listIdeaCards.mockResolvedValue([
    { id: "c1", sourceUrl: "https://arxiv.org/abs/2601.00001v1", title: "AI-RAN Beam Search" },
    { id: "c2", sourceUrl: "https://arxiv.org/abs/2601.00002", title: "Agentic Tool Use" },
  ]);
  vi.clearAllMocks();
  discoverPapers.mockResolvedValue({ query: "q", total: 2, papers: PAPERS });
  searchGithub.mockResolvedValue([{ kind: "github", title: "repo", url: "https://github.com/o/r", date: "2026-12-30", extra: "o/r · ★5 · Rust", summary: "repo" }]);
  searchHn.mockResolvedValue([{ kind: "hn", title: "story", url: "https://example.com", date: "2026-12-31", extra: "42 points · 7 comments", summary: "" }]);
  searchHfDaily.mockResolvedValue([{ kind: "hf", title: "HF paper", url: "https://huggingface.co/papers/2601.1", date: "2026-12-31", extra: "▲42", summary: "s" }]);
  fetchRadarRss.mockResolvedValue([{ kind: "rss", title: "NVIDIA post", url: "https://blogs.nvidia.com/1", date: "2026-12-30", extra: "", summary: "Aerial update" }]);
  translateMany.mockResolvedValue([]);
  newsDigest.mockResolvedValue("# 日报\n- 一条");
  importPaper.mockResolvedValue({ id: "c1", title: "AI-RAN Beam Search", kind: "paper" } as Course);
});

describe("NewsView", () => {
  it("renders the five preset channels and loads the first one", async () => {
    const w = await mountView();
    const tabs = w.findAll("[data-channel]").map((t) => t.text());
    expect(tabs).toEqual(["通信 AI / AI-RAN", "Agentic AI", "大模型架构 / 推理系统", "无线电地图", "通信世界模型"]);
    expect(discoverPapers).toHaveBeenCalledTimes(2); // 列表拉取 + 近30天窗口池各一次
    expect(w.findAll("[data-role='news-list'] li")).toHaveLength(2);
    expect(w.find("[data-role='news-error']").exists()).toBe(false);
  });

  it("switching channels loads that channel's query", async () => {
    const w = await mountView();
    discoverPapers.mockClear();
    await w.get("[data-channel='agentic']").trigger("click");
    await flushPromises();
    expect(discoverPapers).toHaveBeenCalledTimes(2); // 列表拉取 + 近30天窗口池各一次
    expect(discoverPapers.mock.calls[0][0]).toContain("agentic");
    // 新频道：无线电地图 / 通信世界模型各自带检索式
    discoverPapers.mockClear();
    await w.get("[data-channel='radiomap']").trigger("click");
    await flushPromises();
    expect(discoverPapers.mock.calls[0][0]).toContain("channel knowledge map");
    discoverPapers.mockClear();
    await w.get("[data-channel='worldmodel']").trigger("click");
    await flushPromises();
    expect(discoverPapers.mock.calls[0][0]).toContain("channel foundation model");
  });

  it("translates listing when 双语 stays on", async () => {
    translateMany.mockResolvedValue(["AI-RAN 波束搜索", "摘要一", "摘要二"]);
    const w = await mountView();
    await flushPromises();
    expect(translateMany).toHaveBeenCalled();
    expect(w.text()).toContain("AI-RAN 波束搜索");
  });

  it("AI 日报 calls newsDigest with the loaded papers", async () => {
    const w = await mountView();
    await w.get("[data-action='news-digest']").trigger("click");
    await flushPromises();
    expect(newsDigest).toHaveBeenCalledTimes(1);
    const sent = newsDigest.mock.calls[0][0] as FeedPaper[];
    expect(sent).toHaveLength(2);
    expect(w.find("[data-role='news-digest-body']").text()).toContain("日报");
  });

  it("import calls importPaper with the arxiv id and emits imported", async () => {
    const w = await mountView();
    await w.find("[data-action='news-import']").trigger("click");
    await flushPromises();
    expect(importPaper).toHaveBeenCalledWith("2601.00001v1");
    expect(w.emitted("imported")).toEqual([[expect.objectContaining({ id: "c1" })]]);
  });

  it("editing the query applies a custom search and persists it", async () => {
    const w = await mountView();
    discoverPapers.mockClear();
    await w.get("[data-action='news-query-edit']").trigger("click");
    await w.get("[data-role='news-query-input']").setValue('cat:cs.NI AND abs:"O-RAN"');
    await w.get("[data-action='news-query-apply']").trigger("click");
    await flushPromises();
    expect(discoverPapers.mock.calls[0][0]).toContain('abs:"O-RAN"');
    expect(JSON.parse(localStorage.getItem("news.queries.v2") || "{}").comm).toContain("O-RAN");
  });

  it("shows the fetch error in the error slot", async () => {
    discoverPapers.mockRejectedValue(new Error("arXiv 限流"));
    const w = mount(NewsView, { props: { visible: true } as never });
    await flushPromises();
    expect(w.find("[data-role='news-error']").text()).toContain("arXiv 限流");
  });
});

describe("NewsView multi-source", () => {
  it("GitHub 源调用 searchGithub 并渲染仓库条目", async () => {
    const w = await mountView();
    searchGithub.mockClear();
    await w.get("[data-source='github']").trigger("click");
    await flushPromises();
    expect(searchGithub).toHaveBeenCalledTimes(1);
    expect(searchGithub.mock.calls[0][0]).toContain('"AI-RAN"');
    expect(searchGithub.mock.calls[0][0]).toContain("pushed:");
    expect(w.findAll("[data-role='news-items'] li")).toHaveLength(1);
    expect(w.text()).toContain("★5");
  });

  it("HN 源调用 searchHn", async () => {
    const w = await mountView();
    searchHn.mockClear();
    await w.get("[data-source='hn']").trigger("click");
    await flushPromises();
    expect(searchHn).toHaveBeenCalledTimes(1);
    expect(searchHn.mock.calls[0][0]).toContain('"');
    expect(w.findAll("[data-role='news-items'] li")).toHaveLength(1);
  });

  it("切回论文源恢复 arXiv 列表", async () => {
    const w = await mountView();
    await w.get("[data-source='github']").trigger("click");
    await flushPromises();
    discoverPapers.mockClear();
    await w.get("[data-source='arxiv']").trigger("click");
    await flushPromises();
    expect(discoverPapers).toHaveBeenCalledTimes(2); // 列表拉取 + 近30天窗口池各一次
    expect(w.findAll("[data-role='news-list'] li")).toHaveLength(2);
  });
});

describe("NewsView phrase fallback", () => {
  it("GitHub 第一个短语空结果时回退到下一个短语", async () => {
    searchGithub.mockReset();
    searchGithub.mockResolvedValueOnce([]); // "AI-RAN" 空
    searchGithub.mockResolvedValueOnce([{ kind: "github", title: "ran", url: "https://github.com/o/ran", date: "2026-12-30", extra: "o/ran", summary: "" }]);
    const w = await mountView();
    await w.get("[data-source='github']").trigger("click");
    await flushPromises();
    expect(searchGithub).toHaveBeenCalledTimes(2);
    expect(searchGithub.mock.calls[1][0]).toContain('"AI-native RAN"');
    expect(w.findAll("[data-role='news-items'] li")).toHaveLength(1);
  });

  it("渲染风向标导航并随频道切换", async () => {
    const w = await mountView();
    const radar = w.find("[data-role='news-radar']");
    expect(radar.exists()).toBe(true);
    expect(radar.text()).toContain("AI-RAN Alliance");
    await w.get("[data-channel='agentic']").trigger("click");
    await flushPromises();
    expect(w.find("[data-role='news-radar']").text()).toContain("AGNTCon");
  });
});

describe("NewsView idea distill", () => {
  it("论文条目点「✦ 提炼」调 distillIdea 并标记已入库", async () => {
    const w = await mountView();
    await w.get("[data-action='news-distill']").trigger("click");
    await flushPromises();
    expect(distillIdea).toHaveBeenCalledTimes(1);
    const arg = distillIdea.mock.calls[0][0] as { title: string; sourceText: string; url: string };
    expect(arg.title).toBe("AI-RAN Beam Search");
    expect(arg.url).toContain("arxiv.org/abs/2601.00001v1");
    expect(w.get("[data-action='news-distill']").text()).toBe("✓ 已入库");
  });

  it("提炼失败时把错误写进提示条", async () => {
    distillIdea.mockRejectedValue(new Error("模型没有返回文本"));
    const w = await mountView();
    await w.get("[data-action='news-distill']").trigger("click");
    await flushPromises();
    expect(w.text()).toContain("模型没有返回文本");
  });

  it("资讯条目（HN）也能提炼，摘要作为原料", async () => {
    const w = await mountView();
    await w.get("[data-source='hn']").trigger("click");
    await flushPromises();
    await w.get("[data-action='news-distill']").trigger("click");
    await flushPromises();
    const arg = distillIdea.mock.calls[0][0] as { title: string; sourceText: string };
    expect(arg.title).toBe("story");
    // HN 条目没有摘要时用标题兜底作为原料
    expect(arg.sourceText).toBe("story");
    // 客观信号：HN 讨论热度传给模型
    expect((arg as { extraContext?: string }).extraContext).toContain("42 points");
  });

  it("GitHub 源提炼时传星数与仓库链接作为客观信号", async () => {
    const w = await mountView();
    await w.get("[data-source='github']").trigger("click");
    await flushPromises();
    await w.get("[data-action='news-distill']").trigger("click");
    await flushPromises();
    const arg = distillIdea.mock.calls[0][0] as { extraContext: string };
    expect(arg.extraContext).toContain("★5");
    expect(arg.extraContext).toContain("https://github.com/o/r");
  });

  it("HF 热榜提炼时传 ▲赞数信号", async () => {
    const w = await mountView();
    await w.get("[data-source='hf']").trigger("click");
    await flushPromises();
    await w.get("[data-action='news-distill']").trigger("click");
    await flushPromises();
    const arg = distillIdea.mock.calls[0][0] as { extraContext: string };
    expect(arg.extraContext).toContain("▲42");
  });

  it("extractGithubRepo 从摘要里挖出仓库链接", () => {
    expect(extractGithubRepo("代码见 https://github.com/org/repo 与更多。")).toBe("https://github.com/org/repo");
    expect(extractGithubRepo("没有任何链接")).toBe("");
  });
});

describe("NewsView auto distill", () => {
  it("刷新后自动提炼未入库的新论文并按 problem 归类", async () => {
    listIdeaCards.mockResolvedValue([]); // 两篇都是新论文
    const w = await mountView();
    await flushPromises();
    expect(distillIdea).toHaveBeenCalledTimes(2);
    const note = w.get("[data-role='news-import-note']").text();
    expect(note).toContain("自动提炼完成");
    expect(note).toContain("P1 算法验证×2");
    // 入库后按钮标记 ✓
    expect(w.get("[data-action='news-distill']").text()).toBe("✓ 已入库");
  });

  it("已入库的论文不重复提炼，按钮直接显示已入库", async () => {
    const w = await mountView();
    await flushPromises();
    expect(distillIdea).not.toHaveBeenCalled();
    expect(w.get("[data-action='news-distill']").text()).toBe("✓ 已入库");
  });

  it("开关关闭时不自动提炼", async () => {
    localStorage.setItem("news.autodistill", "0");
    listIdeaCards.mockResolvedValue([]);
    await mountView();
    await flushPromises();
    expect(distillIdea).not.toHaveBeenCalled();
  });

  it("提炼最近一个月内所有未入库论文（不再限 8 篇）", async () => {
    listIdeaCards.mockResolvedValue([]);
    const many = Array.from({ length: 11 }, (_, i) => paper(`2601.0001${i}`, `论文 ${i}`));
    discoverPapers.mockResolvedValue({ query: "q", total: 11, papers: many });
    await mountView();
    await flushPromises();
    expect(distillIdea).toHaveBeenCalledTimes(11);
  });

  it("窗口外（一个月以前）的论文不提炼", async () => {
    listIdeaCards.mockResolvedValue([]);
    const oldPaper = paper("2506.00009", "旧论文");
    oldPaper.published = "2025-06-01";
    discoverPapers.mockResolvedValue({ query: "q", total: 2, papers: [paper("2601.00009", "新论文"), oldPaper] });
    await mountView();
    await flushPromises();
    expect(distillIdea).toHaveBeenCalledTimes(1);
    expect((distillIdea.mock.calls[0][0] as { title: string }).title).toBe("新论文");
  });

  it("开关按钮切换并持久化", async () => {
    const w = await mountView();
    expect(w.get("[data-action='news-autodistill']").text()).toBe("自动提炼·开");
    await w.get("[data-action='news-autodistill']").trigger("click");
    expect(w.get("[data-action='news-autodistill']").text()).toBe("自动提炼·关");
    expect(localStorage.getItem("news.autodistill")).toBe("0");
  });
});

describe("NewsView HF source and radar pull", () => {
  it("HF 热榜源调用 searchHfDaily 并渲染 ▲赞数", async () => {
    const w = await mountView();
    searchHfDaily.mockClear();
    await w.get("[data-source='hf']").trigger("click");
    await flushPromises();
    expect(searchHfDaily).toHaveBeenCalledTimes(1);
    expect(w.text()).toContain("▲42");
  });

  it("风向标 NVIDIA 博客点「拉取」读 RSS 并显示返回条", async () => {
    const w = await mountView();
    await w.get("[data-radar-pull='NVIDIA 博客']").trigger("click");
    await flushPromises();
    expect(fetchRadarRss).toHaveBeenCalledWith("https://blogs.nvidia.com/feed/", "AI", 20);
    expect(w.find("[data-role='radar-items']").exists()).toBe(true);
    expect(w.text()).toContain("NVIDIA post");
    await w.get("[data-action='radar-back']").trigger("click");
    expect(w.find("[data-role='radar-items']").exists()).toBe(false);
  });
});
