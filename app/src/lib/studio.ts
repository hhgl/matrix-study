/**
 * Studio artifact parsing helpers.
 *
 * The research model produces artifacts as markdown following the formats
 * specified by the prompt (nested bullets for mind maps, 正面/背面 pairs for
 * flashcards, numbered questions with options for quizzes). These helpers turn
 * that markdown into structured data for the Studio viewers; when the model
 * drifts from the format the viewers fall back to plain markdown rendering.
 */
import type { StudioArtifactKind } from "../api";
import { stripCitationMarkers } from "./renderMarkdown";

export interface MindMapNode {
  id: string;
  text: string;
  children: MindMapNode[];
}

export interface MindMapPlaced {
  id: string;
  text: string;
  depth: number;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface MindMapEdge {
  from: string;
  to: string;
}

export interface MindMapLayout {
  nodes: MindMapPlaced[];
  edges: MindMapEdge[];
  width: number;
  height: number;
}

export interface Flashcard {
  front: string;
  back: string;
}

export interface QuizOption {
  label: string;
  text: string;
}

export type QuizKind = "single" | "multiple" | "fill" | "short";

export interface QuizQuestion {
  stem: string;
  options: QuizOption[];
  answer: string;
  answerLabel: string;
  /** All correct option labels (multiple for 多选题); empty for fill/short. */
  answerLabels: string[];
  /** Question type; derived from options/answer labels when the model omits 题型. */
  kind: QuizKind;
  explanation: string;
}

const BULLET = /^(\s*)(?:[-*+]|\d+[.)])\s+(.*)$/;
const HEADING = /^(#{1,6})\s+(.+?)\s*#*\s*$/;

/** Nested bullet outline → tree. Falls back to heading hierarchy when the
 * model returned headings instead of bullets. Returns [] when neither exists. */
export function parseMindMap(markdown: string): MindMapNode[] {
  let counter = 0;
  const make = (text: string): MindMapNode => ({
    id: `mm-${counter++}`,
    text: text.trim(),
    children: [],
  });
  const bullets: { indent: number; text: string }[] = [];
  for (const raw of markdown.split(/\r?\n/)) {
    const line = raw.replace(/\t/g, "  ");
    if (/^\s*(?:```|~~~)/.test(line)) continue;
    const match = BULLET.exec(line);
    if (match) bullets.push({ indent: match[1].length, text: match[2].trim() });
  }
  const roots: MindMapNode[] = [];
  if (bullets.length) {
    const stack: { indent: number; node: MindMapNode }[] = [];
    for (const entry of bullets) {
      while (stack.length && stack[stack.length - 1].indent >= entry.indent) stack.pop();
      const node = make(entry.text);
      if (stack.length) stack[stack.length - 1].node.children.push(node);
      else roots.push(node);
      stack.push({ indent: entry.indent, node });
    }
    return roots;
  }
  const headings: { depth: number; node: MindMapNode }[] = [];
  for (const raw of markdown.split(/\r?\n/)) {
    const match = HEADING.exec(raw.trim());
    if (!match) continue;
    const node = make(match[2]);
    const depth = match[1].length;
    while (headings.length && headings[headings.length - 1].depth >= depth) headings.pop();
    if (headings.length) headings[headings.length - 1].node.children.push(node);
    else roots.push(node);
    headings.push({ depth, node });
  }
  return roots;
}

const MM_WIDTH = 190;
const MM_COLUMN = 250;
const MM_GAP = 16;
const MM_PAD = 20;

function textWidth(text: string): number {
  let width = 0;
  for (const ch of text) width += /[\u2e80-\u9fff\uff00-\uffef]/.test(ch) ? 13 : 7;
  return width;
}

function nodeHeight(text: string): number {
  const usable = MM_WIDTH - 20;
  const lines = Math.max(1, Math.ceil(textWidth(text.replace(/[*`]/g, "")) / usable));
  return 12 + lines * 18;
}

/** Left-to-right tree layout: every leaf occupies a row, parents are centred
 * on their children. Deterministic so tests can assert geometry. */
export function layoutMindMap(roots: MindMapNode[]): MindMapLayout {
  const nodes: MindMapPlaced[] = [];
  const edges: MindMapEdge[] = [];
  let cursor = MM_PAD;
  let maxDepth = 0;

  const place = (node: MindMapNode, depth: number) => {
    maxDepth = Math.max(maxDepth, depth);
    const height = nodeHeight(node.text);
    const x = MM_PAD + depth * MM_COLUMN;
    let y: number;
    let top: number;
    let bottom: number;
    if (!node.children.length) {
      y = cursor + height / 2;
      cursor += height + MM_GAP;
      top = y - height / 2;
      bottom = y + height / 2;
    } else {
      const placed = node.children.map((child) => {
        edges.push({ from: node.id, to: child.id });
        return place(child, depth + 1);
      });
      const first = placed[0];
      const last = placed[placed.length - 1];
      y = (first.y + last.y) / 2;
      top = Math.min(y - height / 2, first.top);
      bottom = Math.max(y + height / 2, last.bottom);
      cursor = Math.max(cursor, bottom + MM_GAP);
    }
    nodes.push({ id: node.id, text: node.text, depth, x, y, width: MM_WIDTH, height });
    return { y, top, bottom };
  };

  for (const root of roots) place(root, 0);
  return {
    nodes,
    edges,
    width: MM_PAD * 2 + maxDepth * MM_COLUMN + MM_WIDTH,
    height: Math.max(cursor + MM_PAD - MM_GAP, 80),
  };
}

/** 正面：… / 背面：… pairs → cards. Blank lines end a field. Returns [] when
 * no labelled card exists, so the viewer can fall back to markdown. */
export function parseFlashcards(markdown: string): Flashcard[] {
  const cards: Flashcard[] = [];
  let current: Flashcard | null = null;
  let field: "front" | "back" | null = null;
  const flush = () => {
    if (current && current.front.trim()) {
      cards.push({ front: current.front.trim(), back: current.back.trim() });
    }
    current = null;
    field = null;
  };
  for (const raw of markdown.split(/\r?\n/)) {
    if (/^\s*(?:```|~~~)/.test(raw)) continue;
    const bare = raw.replace(/\*\*/g, "").trim();
    if (!bare) {
      field = null;
      continue;
    }
    // NotebookLM 导出的闪卡里图片占位可能为 null（形如 "[image: null]"），忽略。
    if (/^\[image:\s*null\]$/i.test(bare)) continue;
    if (/^#{1,6}\s+/.test(bare)) {
      flush();
      continue;
    }
    const host = bare.replace(/^(?:[-*+]|\d+[.)])\s+/, "").trim();
    const front = /^(?:正面|问题|Q|Front)\s*[：:]\s*(.*)$/i.exec(host);
    if (front) {
      flush();
      current = { front: front[1], back: "" };
      field = "front";
      continue;
    }
    const back = /^(?:背面|答案|A|Back)\s*[：:]\s*(.*)$/i.exec(host);
    if (back && current) {
      current.back = back[1];
      field = "back";
      continue;
    }
    if (current && field) current[field] += `\n${bare}`;
  }
  flush();
  return cards;
}

function resolveAnswerLabels(answer: string, options: QuizOption[]): string[] {
  const text = answer.trim();
  if (!text) return [];
  const labels = new Set<string>();
  // "A、C" / "A,C" / "A C" / "A;C" — a letter at the start or after a separator.
  for (const match of text.matchAll(/(?:^|[\s,，、;；/])[（(]?([A-Fa-f])(?=$|[\s,，、;；/.。:：)）])/g)) {
    labels.add(match[1].toUpperCase());
  }
  if (!labels.size && /^[A-Fa-f]{1,6}$/.test(text)) {
    for (const char of text) labels.add(char.toUpperCase());
  }
  if (labels.size) return [...labels].sort();
  const match = options.find((opt) => text === opt.text || text.startsWith(opt.text));
  return match ? [match.label] : [];
}

function quizKindOf(explicit: string, options: QuizOption[], answerLabels: string[]): QuizKind {
  if (explicit === "single" || explicit === "multiple" || explicit === "fill" || explicit === "short") {
    return explicit;
  }
  if (options.length > 0) return answerLabels.length > 1 ? "multiple" : "single";
  return "short";
}

const QUIZ_KIND_ALIASES: Record<string, QuizKind> = {
  单选: "single", 单选题: "single", single: "single",
  多选: "multiple", 多选题: "multiple", multiple: "multiple",
  填空: "fill", 填空题: "fill", fill: "fill",
  简答: "short", 简答题: "short", 问答: "short", 问答题: "short", short: "short",
};

/** Numbered questions → options/答案/解析. Accepts bold and heading markers.
 *  Supports 单选/多选 (答案：B or 答案：A、C) and 填空/简答 (no options). */
export function parseQuiz(markdown: string): QuizQuestion[] {
  const questions: QuizQuestion[] = [];
  let current: {
    stem: string;
    options: QuizOption[];
    answer: string;
    explicitKind: string;
    explanation: string;
    field: "stem" | "explanation" | "option" | null;
    optionIndex: number;
  } | null = null;
  let fenced = false;
  const push = () => {
    if (current && current.stem.trim()) {
      const answerLabels = resolveAnswerLabels(current.answer, current.options);
      questions.push({
        stem: current.stem.trim(),
        options: current.options,
        answer: current.answer.trim(),
        answerLabel: answerLabels[0] ?? "",
        answerLabels,
        kind: quizKindOf(current.explicitKind, current.options, answerLabels),
        explanation: current.explanation.trim(),
      });
    }
    current = null;
  };
  for (const raw of markdown.split(/\r?\n/)) {
    if (/^\s*(?:```|~~~)/.test(raw)) {
      fenced = !fenced;
      continue;
    }
    if (fenced) continue;
    const heading = /^\s*#{1,6}\s+/.test(raw);
    const line = raw.replace(/\*\*/g, "").replace(/^\s*#{1,6}\s+/, "").replace(/^\s*[-*+]\s+/, "").trim();
    if (!line) continue;
    const question = /^(\d+)\s*[.、)]\s*(.*)$/.exec(line);
    if (question) {
      push();
      current = {
        stem: question[2],
        options: [],
        answer: "",
        explicitKind: "",
        explanation: "",
        field: "stem",
        optionIndex: -1,
      };
      continue;
    }
    if (heading) continue;
    if (!current) continue;
    const kindLine = /^(?:题型|类型)\s*[：:]\s*(.*)$/.exec(line);
    if (kindLine) {
      const normalized = kindLine[1].trim().toLowerCase();
      current.explicitKind = QUIZ_KIND_ALIASES[kindLine[1].trim()] ?? QUIZ_KIND_ALIASES[normalized] ?? "";
      current.field = "explanation";
      continue;
    }
    const option = /^([A-Fa-f])\s*[.、)]\s*(.*)$/.exec(line);
    if (option) {
      current.options.push({ label: option[1].toUpperCase(), text: option[2].trim() });
      current.field = "option";
      current.optionIndex = current.options.length - 1;
      continue;
    }
    const answer = /^(?:答案|正确答案|Answer)\s*[：:]\s*(.*)$/i.exec(line);
    if (answer) {
      current.answer = answer[1].trim();
      current.field = "explanation";
      continue;
    }
    const explanation = /^(?:解析|说明|Explanation)\s*[：:]\s*(.*)$/i.exec(line);
    if (explanation) {
      current.explanation = explanation[1].trim();
      current.field = "explanation";
      continue;
    }
    if (current.field === "stem") current.stem = `${current.stem}\n${line}`;
    else if (current.field === "explanation") {
      current.explanation = current.explanation ? `${current.explanation}\n${line}` : line;
    } else if (current.field === "option" && current.optionIndex >= 0) {
      current.options[current.optionIndex].text += `\n${line}`;
    }
  }
  push();
  return questions;
}

/** Strip a ```html fence some models wrap a full document in. */
/** Whether an HTML artifact carries a closing </html> — truncated model
 * output otherwise renders as a blank page inside the sandboxed frame. */
export function isCompleteHtmlDocument(content: string): boolean {
  return /<\/html>\s*$/i.test(extractHtmlDocument(content));
}

/** Whether content is an HTML document regardless of its artifact kind
 *  (interactive reports are saved as `report` but rendered in the iframe). */
export function looksLikeHtmlDocument(content: string): boolean {
  return /^\s*(?:<!DOCTYPE html|<html[\s>])/i.test(extractHtmlDocument(content));
}

export function extractHtmlDocument(content: string): string {
  const trimmed = content.trim();
  const fenced = /^```(?:html)?\s*\n([\s\S]*?)\n```$/i.exec(trimmed);
  if (fenced) return fenced[1].trim();
  return trimmed;
}

/** A short, human title for an artifact: first heading/bullet/label, or an
 * HTML <title>/<h1>, truncated to fit the Studio list. */
export function deriveArtifactTitle(
  kind: StudioArtifactKind,
  content: string,
  fallback: string,
): string {
  const clean = (text: string) =>
    stripCitationMarkers(text).replace(/[`*_]/g, "").replace(/\s+/g, " ").trim();
  let candidate = "";
  if (kind === "html" || looksLikeHtmlDocument(content)) {
    const title = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(content);
    const h1 = /<h1[^>]*>([\s\S]*?)<\/h1>/i.exec(content);
    candidate = clean(title?.[1] ?? h1?.[1] ?? "");
    if (!candidate) {
      const heading = /^#{1,6}\s+(.+)$/m.exec(content);
      candidate = clean(heading?.[1] ?? "");
    }
  }
  if (!candidate) {
    for (const raw of content.split(/\r?\n/)) {
      const line = raw.trim();
      if (!line || /^(?:```|~~~|<!DOCTYPE)/i.test(line)) continue;
      const heading = /^#{1,6}\s+(.+)$/.exec(line);
      if (heading) {
        candidate = heading[1];
        break;
      }
      const bullet = /^(?:[-*+]|\d+[.)])\s+(.*)$/.exec(line);
      if (bullet) {
        candidate = bullet[1];
        break;
      }
      const label = /^(?:正面|背面|答案|解析|问题)\s*[：:]\s*(.+)$/.exec(line);
      if (label) {
        candidate = label[1];
        break;
      }
      candidate = line.replace(/<[^>]+>/g, "");
      break;
    }
  }
  const title = clean(candidate) || fallback;
  return title.length > 60 ? `${title.slice(0, 59)}…` : title;
}

export interface StudioCardDef {
  kind: StudioArtifactKind;
  label: string;
  icon: string;
  mode: "closeReading" | "claimCheck";
  text: string;
}

export const STUDIO_CARDS: StudioCardDef[] = [
  {
    kind: "report",
    label: "报告",
    icon: "📄",
    mode: "closeReading",
    text: "请基于所选文献写一份结构化研究报告（Markdown）：研究问题、方法、关键证据与结论、局限与后续方向。不要输出 [S1] 这类引用编号。",
  },
  {
    kind: "mindmap",
    label: "思维导图",
    icon: "🧠",
    mode: "closeReading",
    text: "请基于所选文献生成一个思维导图层级大纲。严格只输出 Markdown 无序列表（以 - 开头，按层级缩进 2 个空格，第一行是根节点，其余为子节点，每项简洁），不要输出标题、表格或代码围栏，不要输出其他说明文字。",
  },
  {
    kind: "flashcards",
    label: "闪卡",
    icon: "🃏",
    mode: "closeReading",
    text: "请从所选文献提炼 8–10 张闪卡。严格按以下格式输出每张卡片，卡片之间空一行：\n正面：概念或问题\n背面：基于原文的简要回答\n不要输出其他内容，不要使用 [S1] 编号。",
  },
  {
    kind: "quiz",
    label: "测验",
    icon: "❓",
    mode: "claimCheck",
    text: "请基于所选文献出 5 道自测题。严格按以下格式输出每道题：\n1. 题干\nA. 选项\nB. 选项\nC. 选项\nD. 选项\n答案：B\n解析：简要说明依据\n不要输出其他内容。",
  },
  {
    kind: "html",
    label: "演示文稿",
    icon: "📊",
    mode: "closeReading",
    text: "请基于所选文献生成一套 HTML 演示文稿（自包含单页 HTML，含全部 CSS 与 JavaScript，不引用任何外部资源或脚本库），使用中文。要求：\n- 每张幻灯片是一个 <section class=\"slide\">，整套演示放在 <div class=\"deck\"> 中；\n- 16:9 比例（.slide { width: 100%; aspect-ratio: 16 / 9; }），页面居中、不出现滚动条；\n- 至少包含一张封面页（标题 + 副标题）和多张内容页（要点/图表/对比），总页数 6–10 页；\n- 提供「上一页 / 下一页」按钮，并支持键盘 ← / → 翻页，角标显示「当前页 / 总页数」；\n- 只输出完整 HTML（从 <!DOCTYPE html> 到 </html>），不要代码围栏或解释文字。",
  },
];

export const KIND_LABELS: Record<StudioArtifactKind, string> = {
  report: "报告",
  mindmap: "思维导图",
  flashcards: "闪卡",
  quiz: "测验",
  html: "演示文稿",
};

/** Type icon shown in the Studio list (and reader) for each artifact kind. */
export const KIND_ICONS: Record<StudioArtifactKind, string> = {
  report: "📄",
  mindmap: "🧠",
  flashcards: "🃏",
  quiz: "❓",
  html: "📊",
};

/** Prompt for the mind-map card: the card's base outline instructions plus
 *  the dialog's language and optional topic. */
export function buildMindmapPrompt(topic: string, language: string): string {
  const base = STUDIO_CARDS.find(card => card.kind === "mindmap")?.text ?? "";
  const languageLine = language === "en"
    ? "使用英文（English）输出所有节点文字。"
    : "使用中文（简体）输出所有节点文字。";
  const subject = topic.trim();
  return `${base}\n${languageLine}${subject ? `\n主题：${subject}` : ""}`;
}

export interface FlashcardPromptOptions {
  /** "few" | "standard" | "many" */
  count: string;
  /** "easy" | "medium" | "hard" */
  difficulty: string;
  /** "include" | "none" */
  images: string;
  language: string;
  topic: string;
}

const FLASHCARD_COUNT_LABELS: Record<string, string> = {
  few: "约 5 张",
  standard: "约 8–10 张",
  many: "约 15 张",
};

const FLASHCARD_DIFFICULTY_LINES: Record<string, string> = {
  easy: "难度：简单，主要考查概念的直接记忆与识别。",
  medium: "难度：中等，考查概念理解并给出简要解释。",
  hard: "难度：困难，需要跨文献综合、推理或应用。",
};

/** Prompt for the flashcards dialog: base card instructions plus count,
 *  difficulty, image preference, language and optional topic. */
export function buildFlashcardsPrompt(options: FlashcardPromptOptions): string {
  const base = STUDIO_CARDS.find(card => card.kind === "flashcards")?.text ?? "";
  const count = FLASHCARD_COUNT_LABELS[options.count] ?? FLASHCARD_COUNT_LABELS.standard;
  const difficulty = FLASHCARD_DIFFICULTY_LINES[options.difficulty] ?? FLASHCARD_DIFFICULTY_LINES.medium;
  const images = options.images === "none"
    ? "不包含图片或图像说明。"
    : "包含图片：如涉及图像或图表，在背面补充一句简短的图像描述（以「图：」开头），只使用文献中明确出现的信息，没有依据时写「图：无可靠配图」。";
  const languageLine = options.language === "en"
    ? "使用英文（English）输出全部文字。"
    : "使用中文（简体）输出全部文字。";
  const subject = options.topic.trim();
  return [
    base,
    `卡片数量：${count}。`,
    difficulty,
    images,
    languageLine,
    subject ? `主题：${subject}` : "",
  ].filter(Boolean).join("\n");
}

export interface QuizPromptOptions {
  /** "few" | "standard" | "many" */
  count: string;
  /** "easy" | "medium" | "hard" */
  difficulty: string;
  /** "include" | "none" */
  images: string;
  /** Any of "single" | "multiple" | "fill" | "short"; empty means all types. */
  types: string[];
  language: string;
  topic: string;
}

const QUIZ_COUNT_LABELS: Record<string, string> = {
  few: "约 5 题",
  standard: "约 8–10 题",
  many: "约 12–15 题",
};

const QUIZ_DIFFICULTY_LINES: Record<string, string> = {
  easy: "难度：简单，侧重基本概念与事实辨认。",
  medium: "难度：中等，需要理解概念并能在不同表述间做判断。",
  hard: "难度：困难，包含跨文献比较、边界条件或需要推理的题目。",
};

const QUIZ_TYPE_LABELS: Record<string, string> = {
  single: "单选题",
  multiple: "多选题",
  fill: "填空题",
  short: "简答题",
};

const QUIZ_TYPE_FORMATS: Record<string, string> = {
  single: "单选题：题干后给出 A–D 四个选项，答案为单个字母（答案：B）。",
  multiple: "多选题：题干后给出 A–D 多个选项，答案用、分隔的多个字母（答案：A、C）。",
  fill: "填空题：题干中用「____」表示空位，不给选项，答案写出应填内容。",
  short: "简答题：不给选项，答案用一至两句简要回答。",
};

/** Prompt for the quiz card: count, difficulty, image option, question types,
 *  language and optional topic. */
const QUIZ_BASE_FORMAT =
  "请基于所选文献出一套自测题。严格按以下格式输出每道题，题目之间空一行：\n" +
  "1. 题干\n题型：单选题/多选题/填空题/简答题\nA. 选项（仅单选、多选题需要）\nB. 选项\nC. 选项\nD. 选项\n答案：...\n解析：简要说明依据\n不要输出其他内容，不要使用 [S1] 编号。";

export function buildQuizPrompt(options: QuizPromptOptions): string {
  const base = QUIZ_BASE_FORMAT;
  const count = QUIZ_COUNT_LABELS[options.count] ?? QUIZ_COUNT_LABELS.standard;
  const difficulty = QUIZ_DIFFICULTY_LINES[options.difficulty] ?? QUIZ_DIFFICULTY_LINES.medium;
  const images = options.images === "none"
    ? "不包含图片或图表描述。"
    : "包含图片：如题目涉及图像或图表，在题干或解析中补充一句简短的图像描述（以「图：」开头），只使用文献中明确出现的信息，没有依据时写「图：无可靠配图」。";
  const chosenTypes = options.types.filter(type => QUIZ_TYPE_LABELS[type]);
  const typeLines = chosenTypes.length
    ? [
      `题型：只出以下题型：${chosenTypes.map(type => QUIZ_TYPE_LABELS[type]).join("、")}。`,
      ...chosenTypes.map(type => `- ${QUIZ_TYPE_FORMATS[type]}`),
      "每道题先写一行「题型：题型名」，再写题干、选项（如有）、答案和解析。",
    ]
    : ["题型：可以使用单选题、多选题、填空题和简答题。"];
  const languageLine = options.language === "en"
    ? "使用英文（English）输出全部文字。"
    : "使用中文（简体）输出全部文字。";
  const subject = options.topic.trim();
  return [
    base,
    `题目数量：${count}。`,
    difficulty,
    images,
    ...typeLines,
    languageLine,
    subject ? `主题：${subject}` : "",
  ].filter(Boolean).join("\n");
}

export type DeckFormat = "detailed" | "slides";

export interface DeckPromptOptions {
  format: DeckFormat;
  language: string;
  /** "default" | "short" | "medium" | "long" */
  duration: string;
  description: string;
  /** When the user asked to review an outline first, the edited outline to follow. */
  outline?: string;
}

const DECK_RULES =
  "请基于所选文献生成一套 HTML 演示文稿（自包含单页 HTML，含全部 CSS 与 JavaScript，不引用任何外部资源或脚本库）。要求：\n" +
  "- 每张幻灯片是一个 <section class=\"slide\">，整套演示放在 <div class=\"deck\"> 中；\n" +
  "- 16:9 比例（.slide { width: 100%; aspect-ratio: 16 / 9; }），页面居中、不出现滚动条；\n" +
  "- 提供「上一页 / 下一页」按钮，并支持键盘 ← / → 翻页，角标显示「当前页 / 总页数」；\n" +
  "- 只输出完整 HTML（从 <!DOCTYPE html> 到 </html>），不要代码围栏或解释文字。";

const DECK_DURATION_LABELS: Record<string, string> = {
  short: "约 5 分钟",
  medium: "约 10 分钟",
  long: "约 20 分钟",
};

function degreeFormatLine(format: DeckFormat): string {
  return format === "detailed"
    ? "格式：详细演示文稿，总页数 10–16 页，每页包含完整的讲解文字、数据与细节，适合单独阅读或邮件发送。"
    : "格式：演示用幻灯片，总页数 6–10 页，要点式简洁表达，适合口头讲解。";
}

function deckLanguageLine(language: string): string {
  return language === "en"
    ? "使用英文（English）输出全部文字。"
    : "使用中文（简体）输出全部文字。";
}

/** Prompt for the presentation dialog: format, language, duration, optional
 *  description and (when present) the outline the user reviewed. */
export function buildDeckPrompt(options: DeckPromptOptions): string {
  const description = options.description.trim();
  const outline = options.outline?.trim();
  const duration = DECK_DURATION_LABELS[options.duration];
  return [
    DECK_RULES,
    degreeFormatLine(options.format),
    deckLanguageLine(options.language),
    duration ? `演示时长${duration}，按此时长控制页数和信息量。` : "",
    description ? `用户要求：${description}` : "",
    outline ? `请严格依据以下幻灯片大纲生成：\n${outline}` : "",
  ].filter(Boolean).join("\n");
}

/** Prompt for the "check the outline first" step: Markdown outline only,
 *  no HTML. The user can edit it before generating the deck. */
export function buildDeckOutlinePrompt(options: Omit<DeckPromptOptions, "outline">): string {
  const description = options.description.trim();
  const duration = DECK_DURATION_LABELS[options.duration];
  return [
    "请基于所选文献先给出演示文稿的幻灯片大纲，供用户预览与修改。不要生成 HTML。",
    "按每页一条输出 Markdown 列表（第 N 页：标题——3–5 个要点），覆盖封面、主体与总结。",
    degreeFormatLine(options.format),
    deckLanguageLine(options.language),
    duration ? `演示时长${duration}，按此时长控制页数和信息量。` : "",
    description ? `用户要求：${description}` : "",
    "只输出大纲列表，不要其他说明文字。",
  ].filter(Boolean).join("\n");
}

export type ReportFormat = "interactive" | "document";

export interface ReportPromptOptions {
  format: ReportFormat;
  template: string;
  templateDescription: string;
}

export const DEFAULT_REPORT_TEMPLATE = {
  name: "学习概览",
  description: "结合 Studio 内容总结关键概念，帮助您学习",
};

/** Prompt for the report dialog: interactive HTML report (embedded Studio
 *  content) or a plain structured markdown document, organized by template. */
export function buildReportPrompt(options: ReportPromptOptions): string {
  const name = options.template.trim() || DEFAULT_REPORT_TEMPLATE.name;
  const description = options.templateDescription.trim() || DEFAULT_REPORT_TEMPLATE.description;
  if (options.format === "interactive") {
    return [
      "请基于所选文献生成一份自包含的 HTML 互动式报告（含全部 CSS 与 JavaScript，不引用任何外部资源或脚本库），使用中文。",
      `报告模板：${name}——${description}。请严格围绕该模板组织内容。`,
      "互动式要求：\n- 页面具有清晰的导航和分节结构；\n- 包含可交互元素（例如可折叠的细节、可切换的标签页、术语提示、小测验或交互式图表）；\n- 内嵌「Studio」式内容块：关键概念卡片、要点清单与可展开的来源引用；\n- 只输出完整 HTML（从 <!DOCTYPE html> 到 </html>），不要代码围栏或解释文字。",
    ].join("\n");
  }
  return [
    "请基于所选文献写一份结构化研究报告（Markdown）。",
    `报告模板：${name}——${description}。请严格围绕该模板组织内容。`,
    "包含标题、研究问题、方法、关键证据与结论、局限与后续方向。不要输出 [S1] 这类引用编号。",
    "只输出报告正文，不要代码围栏包裹全文。",
  ].join("\n");
}
