/**
 * Idea 蒸馏的客观信号组装（前端侧）。
 * 模型判断热度 / 开源字段时只允许用这些信号，不许凭空编。
 */

/** 从摘要文本提取 GitHub 仓库链接。 */
export function extractGithubRepo(text: string): string {
  const match = text.match(/https?:\/\/(?:www\.)?github\.com\/[\w.-]+\/[\w.-]+/);
  return match ? match[0] : "";
}

/** 组装蒸馏的客观信号：热度（赞数/星数/讨论量）与开源仓库。 */
export function distillContext(
  kind: "arxiv" | "github" | "hn" | "hf" | "rss",
  extra: string,
  url: string,
  abstract: string,
): string {
  const signals: string[] = [];
  const trimmed = extra.trim();
  if (trimmed && trimmed !== "-") {
    if (kind === "github") signals.push(`开源仓库星数：${trimmed}`);
    else if (kind === "hf") signals.push(`HuggingFace 热度信号：${trimmed}`);
    else if (kind === "hn") signals.push(`社区讨论热度：${trimmed}`);
    else signals.push(`平台信号：${trimmed}`);
  }
  const repo = kind === "github" ? url : extractGithubRepo(abstract);
  if (repo) signals.push(`开源仓库：${repo}`);
  return signals.join("；");
}
