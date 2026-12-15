// Prompt templates for acting on a text selection inside a PDF (论文 or 教材).
// Kept in one place so PdfViewer/App stay presentation-only and the wording is
// covered by tests.

/** 精读 is a real call whose result stays in the margin card, not a chat draft. */
export type TextAction = "explain" | "translate" | "ask" | "reading";

export function textActionPrompt(action: TextAction, text: string, page: number): string {
  const quote = text.replace(/\s+/g, " ").trim();
  if (!quote) return "";
  const where = page > 0 ? `p.${page}` : "当前页";
  switch (action) {
    case "explain":
      return `解释这段原文（${where}）：\n「${quote}」\n\n用中文说明它的含义、在上下文里的作用；涉及公式时给出符号含义。`;
    case "translate":
      return `把这段原文翻译成中文（${where}），专业术语保留英文并括注：\n「${quote}」`;
    case "ask":
      return `关于这段原文（${where}）：\n「${quote}」\n\n`;
    case "reading":
      return "";
  }
}
