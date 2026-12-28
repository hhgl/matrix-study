// Presentation helpers for the read-only Studio artifacts pulled from a
// NotebookLM notebook (kind icons/labels, relative timestamps, list meta).

const NOTEBOOK_STUDIO_META: Record<string, { label: string; icon: string }> = {
  audio: { label: "音频概览", icon: "🎧" },
  video: { label: "视频概览", icon: "🎬" },
  report: { label: "报告", icon: "📄" },
  interactive_report: { label: "交互式报告", icon: "📑" },
  mind_map: { label: "思维导图", icon: "🧠" },
  slide_deck: { label: "演示文稿", icon: "📊" },
  infographic: { label: "信息图", icon: "🖼️" },
  comic: { label: "漫画", icon: "📚" },
  quiz: { label: "测验", icon: "❓" },
  flashcards: { label: "闪卡", icon: "🃏" },
  data_table: { label: "数据表", icon: "📈" },
  site: { label: "网站", icon: "🌐" },
  file: { label: "文件", icon: "📎" },
};

export function remoteStudioMeta(kind: string | null | undefined): { label: string; icon: string } {
  return (kind && NOTEBOOK_STUDIO_META[kind]) || { label: kind || "产出物", icon: "📄" };
}

/// "刚刚 / N 分钟前 / N 小时前 / N 天前 / N 年前"；无效或缺失时间返回空串。
export function formatRelativeTime(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return "";
  const timestamp = Date.parse(iso);
  if (Number.isNaN(timestamp)) return "";
  const minutes = Math.max(0, Math.floor((now - timestamp) / 60_000));
  if (minutes < 1) return "刚刚";
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  const days = Math.floor(hours / 24);
  if (days < 365) return `${days} 天前`;
  return `${Math.floor(days / 365)} 年前`;
}

export interface RemoteStudioListMeta {
  sourceCount: number;
  createdAt?: string | null;
  status?: string | null;
}

const STATUS_LABELS: Record<string, string> = {
  in_progress: "生成中",
  queued: "排队中",
  failed: "生成失败",
};

/// "N 个来源 · 4 小时前"（来源数为 0 时省略来源段；进行中/失败时补状态）。
export function remoteStudioItemMeta(item: RemoteStudioListMeta, now = Date.now()): string {
  const parts: string[] = [];
  if (item.sourceCount > 0) parts.push(`${item.sourceCount} 个来源`);
  const relative = formatRelativeTime(item.createdAt, now);
  if (relative) parts.push(relative);
  const status = item.status ? STATUS_LABELS[item.status] : undefined;
  if (status) parts.push(status);
  return parts.join(" · ");
}

export interface NotebookSlideDeckPrompt {
  format: "detailed" | "slides";
  language: string;
  duration: string;
  description: string;
}

export interface NotebookLmSlideDeckOptions {
  slideFormat: "detailed_deck" | "presenter_slides";
  slideLength: "short" | "default";
  language: string;
  focusPrompt: string;
}

const DECK_DURATION_HINTS: Record<string, string> = {
  medium: "演示时长约 10 分钟，请控制页数和信息量。",
  long: "演示时长约 20 分钟，请控制页数和信息量。",
};

/// 把「演示文稿」对话框的选项转换成 NotebookLM `studio_create(slide_deck)` 的参数。
/// NotebookLM 只接受 short/default 两种长度，medium/long 作为描述里的时长提示交给它。
export function toNotebookLmSlideDeck(options: NotebookSlideDeckPrompt): NotebookLmSlideDeckOptions {
  const description = options.description.trim();
  const hint = DECK_DURATION_HINTS[options.duration] ?? "";
  const language = options.language === "zh"
    ? "zh-CN"
    : options.language.trim() || "zh-CN";
  return {
    slideFormat: options.format === "slides" ? "presenter_slides" : "detailed_deck",
    slideLength: options.duration === "short" ? "short" : "default",
    language,
    focusPrompt: [description, hint].filter(Boolean).join("\n"),
  };
}

interface NotebookMindMapNode {
  name?: unknown;
  children?: unknown;
}

/// NotebookLM 的思维导图下载是 JSON（`{"name", "children"}`），转换成
/// `MindMapView` 使用的嵌套列表 Markdown；解析失败时原样返回。
export function notebookMindMapMarkdown(text: string): string {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return text;
  }
  const lines: string[] = [];
  const walk = (node: unknown, depth: number) => {
    if (lines.length >= 400 || depth > 20) return;
    if (!node || typeof node !== "object") return;
    const { name, children } = node as NotebookMindMapNode;
    if (typeof name !== "string") return;
    const label = name.replace(/\s+/g, " ").trim();
    if (!label) return;
    lines.push(`${"  ".repeat(depth)}- ${label}`);
    if (Array.isArray(children)) {
      for (const child of children) walk(child, depth + 1);
    }
  };
  if (Array.isArray(parsed)) {
    for (const node of parsed) walk(node, 0);
  } else {
    walk(parsed, 0);
  }
  return lines.length ? lines.join("\n") : text;
}
