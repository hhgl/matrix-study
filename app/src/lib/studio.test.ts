import { describe, expect, it } from "vitest";
import {
  buildDeckOutlinePrompt,
  buildDeckPrompt,
  buildFlashcardsPrompt,
  buildReportPrompt,
  looksLikeHtmlDocument,
  buildMindmapPrompt,
  buildQuizPrompt,
  deriveArtifactTitle,
  extractHtmlDocument,
  isCompleteHtmlDocument,
  KIND_ICONS,
  layoutMindMap,
  parseFlashcards,
  parseMindMap,
  parseQuiz,
  STUDIO_CARDS,
} from "./studio";

describe("parseMindMap", () => {
  it("builds a tree from nested bullets with arbitrary indentation", () => {
    const roots = parseMindMap("- 根节点\n  - 分支 A\n    - 细项 A1\n  - 分支 B\n- 第二个根");
    expect(roots.length).toBe(2);
    expect(roots[0].text).toBe("根节点");
    expect(roots[0].children.map((n) => n.text)).toEqual(["分支 A", "分支 B"]);
    expect(roots[0].children[0].children.map((n) => n.text)).toEqual(["细项 A1"]);
  });

  it("falls back to heading hierarchy and ignores fences and blanks", () => {
    const roots = parseMindMap("```\n# 一级\n## 二级\n### 三级\n```");
    expect(roots.length).toBe(1);
    expect(roots[0].children[0].children[0].text).toBe("三级");
    expect(parseMindMap("没有结构的一段文字")).toEqual([]);
  });
});

describe("layoutMindMap", () => {
  it("centres parents on their children and grows columns by depth", () => {
    const roots = parseMindMap("- 根\n  - 子一\n  - 子二\n    - 孙");
    const layout = layoutMindMap(roots);
    expect(layout.nodes.length).toBe(4);
    expect(layout.edges.length).toBe(3);
    const byText = new Map(layout.nodes.map((n) => [n.text, n]));
    const root = byText.get("根")!;
    const one = byText.get("子一")!;
    const two = byText.get("子二")!;
    const grand = byText.get("孙")!;
    expect(root.y).toBe((one.y + two.y) / 2);
    expect(root.x).toBeLessThan(one.x);
    expect(grand.x).toBeGreaterThan(two.x);
    expect(grand.y).toBeGreaterThanOrEqual(two.y);
    // width covers every column plus node width and padding
    expect(layout.width).toBeGreaterThanOrEqual(grand.x + grand.width);
    expect(layout.height).toBeGreaterThan(root.y);
  });
});

describe("parseFlashcards", () => {
  it("parses 正面/背面 pairs, multiline backs and headings", () => {
    const cards = parseFlashcards(
      "### 卡片 1\n正面：什么是滑动窗口注意力？\n背面：只关注局部窗口。\n继续说明。\n\n**正面：** 如何省显存\n**背面：** 减少键值缓存",
    );
    expect(cards.length).toBe(2);
    expect(cards[0].front).toBe("什么是滑动窗口注意力？");
    expect(cards[0].back).toContain("只关注局部窗口。");
    expect(cards[0].back).toContain("继续说明。");
    expect(cards[1].front).toBe("如何省显存");
    expect(cards[1].back).toBe("减少键值缓存");
  });

  it("returns nothing for unlabelled markdown", () => {
    expect(parseFlashcards("## 标题\n\n一段普通文字")).toEqual([]);
  });

  it("parses NotebookLM exported Front/Back cards and ignores null image placeholders", () => {
    const cards = parseFlashcards(
      "# 无线网络 抽认卡\n\n## Card 1\n\n**Front:** 什么是波束赋形？\n[image: null]\n\n**Back:** 集中能量。\n[image: null]\n\n---\n\n## Card 2\n\n**Front:** CSI?\n\n**Back:** 信道状态信息。",
    );
    expect(cards).toEqual([
      { front: "什么是波束赋形？", back: "集中能量。" },
      { front: "CSI?", back: "信道状态信息。" },
    ]);
  });
});

describe("parseQuiz", () => {
  it("parses questions, options, answer letter and explanation", () => {
    const questions = parseQuiz(
      "1. 滑动窗口注意力的复杂度是？\nA. O(n^2)\nB. O(n·w)\nC. O(1)\nD. O(log n)\n答案：B\n解析：只计算窗口 w 内。\n\n### 2. 中文标题题\n- **A.** 选项甲\n- **B.** 选项乙\n**答案：** A\n**解析：** 因为甲。",
    );
    expect(questions.length).toBe(2);
    expect(questions[0].stem).toBe("滑动窗口注意力的复杂度是？");
    expect(questions[0].options.map((o) => o.label)).toEqual(["A", "B", "C", "D"]);
    expect(questions[0].answer).toBe("B");
    expect(questions[0].answerLabel).toBe("B");
    expect(questions[0].explanation).toBe("只计算窗口 w 内。");
    expect(questions[1].stem).toBe("中文标题题");
    expect(questions[1].answerLabel).toBe("A");
    expect(questions[1].options.length).toBe(2);
  });

  it("resolves an answer given as option text, and returns [] for plain prose", () => {
    const questions = parseQuiz("1. 题\nA. 甲\nB. 乙\n答案：乙");
    expect(questions[0].answerLabel).toBe("B");
    expect(parseQuiz("只有一段话")).toEqual([]);
  });

  it("parses multiple-answer, fill-in and short-answer questions", () => {
    const questions = parseQuiz(
      "1. 下列哪些属于结构化先验？\n题型：多选题\nA. 图拓扑\nB. 黑盒拟合\nC. 稀疏连接\nD. 随机初始化\n答案：A、C\n解析：图与稀疏连接都是显式先验。\n\n2. NCP 的全称是 ____。\n题型：填空题\n答案：神经电路策略（Neural Circuit Policies）\n解析：来自 NCP 论文。\n\n3. 简述世界模型如何支持节能控制。\n题型：简答题\n答案：预测候选动作后果，在约束下滚动规划。\n解析：见 S4。",
    );
    expect(questions.length).toBe(3);
    expect(questions[0].kind).toBe("multiple");
    expect(questions[0].answerLabels).toEqual(["A", "C"]);
    expect(questions[0].answerLabel).toBe("A");
    expect(questions[1].kind).toBe("fill");
    expect(questions[1].options).toEqual([]);
    expect(questions[1].answer).toContain("神经电路策略");
    expect(questions[2].kind).toBe("short");
    expect(questions[2].answer).toContain("滚动规划");
  });

  it("infers a multiple-answer question when several answer letters are given", () => {
    const questions = parseQuiz("1. 题\nA. 甲\nB. 乙\nC. 丙\n答案：A,C");
    expect(questions[0].kind).toBe("multiple");
    expect(questions[0].answerLabels).toEqual(["A", "C"]);
  });
});

describe("extractHtmlDocument and deriveArtifactTitle", () => {
  it("strips a fence around a full document", () => {
    expect(extractHtmlDocument("```html\n<!DOCTYPE html><html></html>\n```")).toBe(
      "<!DOCTYPE html><html></html>",
    );
    expect(extractHtmlDocument("<!DOCTYPE html><html></html>")).toBe(
      "<!DOCTYPE html><html></html>",
    );
  });

  it("flags HTML documents that were cut off before </html>", () => {
    expect(isCompleteHtmlDocument("<!DOCTYPE html><html><body>ok</body></html>")).toBe(true);
    expect(isCompleteHtmlDocument("<!DOCTYPE html><html><head><style>body{")).toBe(false);
  });

  it("derives titles from headings, bullets, labels and HTML titles", () => {
    expect(deriveArtifactTitle("report", "## 研究报告\n\n正文", "报告")).toBe("研究报告");
    expect(deriveArtifactTitle("mindmap", "- 根节点\n  - 子", "导图")).toBe("根节点");
    expect(deriveArtifactTitle("flashcards", "正面：什么是 X？\n背面：Y", "闪卡")).toBe("什么是 X？");
    expect(deriveArtifactTitle("quiz", "1. 第一题\nA. 甲", "测验")).toBe("第一题");
    expect(deriveArtifactTitle("html", "<!DOCTYPE html><html><head><title>交互图</title></head></html>", "演示文稿")).toBe("交互图");
    expect(deriveArtifactTitle("report", "正文没有标题", "报告")).toBe("正文没有标题");
  });

  it("offers the HTML kind as a slides presentation instead of a web page", () => {
    const card = STUDIO_CARDS.find((item) => item.kind === "html");
    expect(card?.label).toBe("演示文稿");
    expect(card?.text).toContain('<section class="slide">');
    expect(card?.text).toContain("16:9");
  });
});

describe("buildMindmapPrompt", () => {
  it("adds the language and optional topic to the base outline instructions", () => {
    const zh = buildMindmapPrompt("注意力机制", "zh");
    expect(zh).toContain("Markdown 无序列表");
    expect(zh).toContain("中文");
    expect(zh).toContain("主题：注意力机制");
    const en = buildMindmapPrompt("  ", "en");
    expect(en).toContain("英文");
    expect(en).not.toContain("主题：");
  });
});

describe("buildDeckPrompt", () => {
  it("reflects format, language, duration, description and outline", () => {
    const detailed = buildDeckPrompt({
      format: "detailed",
      language: "zh",
      duration: "medium",
      description: "面向新手，分步说明",
    });
    expect(detailed).toContain("详细演示文稿");
    expect(detailed).toContain("10–16 页");
    expect(detailed).toContain("中文");
    expect(detailed).toContain("约 10 分钟");
    expect(detailed).toContain("面向新手，分步说明");
    expect(detailed).toContain("<section class=\"slide\">");

    const slides = buildDeckPrompt({
      format: "slides",
      language: "en",
      duration: "default",
      description: "",
      outline: "- 第 1 页：封面",
    });
    expect(slides).toContain("演示用幻灯片");
    expect(slides).toContain("6–10 页");
    expect(slides).toContain("英文");
    expect(slides).not.toContain("演示时长");
    expect(slides).toContain("请严格依据以下幻灯片大纲生成");
    expect(slides).toContain("- 第 1 页：封面");
  });
});

describe("buildDeckOutlinePrompt", () => {
  it("asks for a Markdown outline only, without HTML", () => {
    const prompt = buildDeckOutlinePrompt({
      format: "slides",
      language: "zh",
      duration: "long",
      description: "突出对比",
    });
    expect(prompt).toContain("幻灯片大纲");
    expect(prompt).toContain("不要生成 HTML");
    expect(prompt).toContain("约 20 分钟");
    expect(prompt).toContain("突出对比");
  });
});

describe("buildFlashcardsPrompt", () => {
  it("maps count, difficulty, images, language and topic into the prompt", () => {
    const prompt = buildFlashcardsPrompt({
      count: "many",
      difficulty: "hard",
      images: "none",
      language: "en",
      topic: "注意力机制",
    });
    expect(prompt).toContain("正面：概念或问题");
    expect(prompt).toContain("约 15 张");
    expect(prompt).toContain("困难");
    expect(prompt).toContain("不包含图片");
    expect(prompt).toContain("英文");
    expect(prompt).toContain("主题：注意力机制");
  });

  it("defaults to the standard count, medium difficulty and image descriptions", () => {
    const prompt = buildFlashcardsPrompt({
      count: "standard",
      difficulty: "medium",
      images: "include",
      language: "zh",
      topic: "",
    });
    expect(prompt).toContain("约 8–10 张");
    expect(prompt).toContain("中等");
    expect(prompt).toContain("以「图：」开头");
    expect(prompt).toContain("中文（简体）");
    expect(prompt).not.toContain("主题：");
  });
});

describe("buildQuizPrompt", () => {
  it("maps count, difficulty, images, question types, language and topic into the prompt", () => {
    const prompt = buildQuizPrompt({
      count: "many",
      difficulty: "hard",
      images: "none",
      types: ["single", "multiple", "fill", "short"],
      language: "en",
      topic: "RAN 代理 fabric 职责",
    });
    expect(prompt).toContain("约 12–15 题");
    expect(prompt).toContain("困难");
    expect(prompt).toContain("不包含图片");
    expect(prompt).toContain("单选题、多选题、填空题、简答题");
    expect(prompt).toContain("答案：A、C");
    expect(prompt).toContain("____");
    expect(prompt).toContain("英文");
    expect(prompt).toContain("主题：RAN 代理 fabric 职责");
  });

  it("defaults to standard count, medium difficulty and the selected types only", () => {
    const prompt = buildQuizPrompt({
      count: "standard",
      difficulty: "medium",
      images: "include",
      types: ["single", "multiple"],
      language: "zh",
      topic: "",
    });
    expect(prompt).toContain("约 8–10 题");
    expect(prompt).toContain("中等");
    expect(prompt).toContain("以「图：」开头");
    expect(prompt).toContain("只出以下题型：单选题、多选题");
    expect(prompt).not.toContain("填空题：");
    expect(prompt).toContain("中文（简体）");
    expect(prompt).not.toContain("主题：");
  });

  it("does not restrict types when none are selected", () => {
    const prompt = buildQuizPrompt({
      count: "few",
      difficulty: "easy",
      images: "include",
      types: [],
      language: "zh",
      topic: "",
    });
    expect(prompt).toContain("约 5 题");
    expect(prompt).toContain("可以使用单选题、多选题、填空题和简答题");
  });

  it("keeps the Studio card icons and artifact icons in sync", () => {
    for (const card of STUDIO_CARDS) {
      expect(card.icon).toBe(KIND_ICONS[card.kind]);
    }
  });

  it("strips citation markers requirement from the base format", () => {
    const prompt = buildQuizPrompt({
      count: "standard",
      difficulty: "medium",
      images: "include",
      types: ["single"],
      language: "zh",
      topic: "",
    });
    expect(prompt).toContain("不要使用 [S1] 编号");
  });
});

describe("buildReportPrompt", () => {
  it("builds an interactive HTML report prompt with the template", () => {
    const prompt = buildReportPrompt({
      format: "interactive",
      template: "专题速览",
      templateDescription: "只看核心结论",
    });
    expect(prompt).toContain("HTML 互动式报告");
    expect(prompt).toContain("报告模板：专题速览——只看核心结论");
    expect(prompt).toContain("可交互元素");
    expect(prompt).toContain("<!DOCTYPE html>");
    expect(prompt).toContain("</html>");
  });

  it("builds a markdown document report prompt and falls back to the default template", () => {
    const prompt = buildReportPrompt({ format: "document", template: " ", templateDescription: " " });
    expect(prompt).toContain("结构化研究报告（Markdown）");
    expect(prompt).toContain("学习概览");
    expect(prompt).toContain("结合 Studio 内容总结关键概念");
    expect(prompt).toContain("不要输出 [S1] 这类引用编号");
    expect(prompt).not.toContain("<!DOCTYPE html>");
  });
});

describe("looksLikeHtmlDocument", () => {
  it("detects complete and fenced HTML content", () => {
    expect(looksLikeHtmlDocument("<!DOCTYPE html><html></html>")).toBe(true);
    expect(looksLikeHtmlDocument("```html\n<!DOCTYPE html><html></html>\n```")).toBe(true);
    expect(looksLikeHtmlDocument("## 研究报告\n\n结论")).toBe(false);
  });

  it("lets deriveArtifactTitle read the HTML title for a report", () => {
    const title = deriveArtifactTitle(
      "report",
      "<!DOCTYPE html><html><head><title>专题速览</title></head><body></body></html>",
      "报告",
    );
    expect(title).toBe("专题速览");
  });
});
