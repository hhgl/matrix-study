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
