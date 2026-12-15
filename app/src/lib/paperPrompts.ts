// Prompt templates for acting on a text selection inside a PDF (论文 or 教材).
// Kept in one place so PdfViewer/App stay presentation-only and the wording is
// covered by tests.
//
// Only two actions reach the chat side. 翻译 / 解释 / 精读 are comments in the
// margin card (Word-style) and never become chat messages; PdfViewer handles
// them itself.

/** 精读 is a real call whose result stays in the margin card, not a chat draft. */
export type TextAction = "ask" | "reading";

export function textActionPrompt(action: TextAction, text: string, page: number): string {
  const quote = text.replace(/\s+/g, " ").trim();
  if (!quote || action === "reading") return "";
  const where = page > 0 ? `p.${page}` : "当前页";
  return `关于这段原文（${where}）：\n「${quote}」\n\n`;
}
