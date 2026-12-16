// Prompt templates for acting on a text selection inside a PDF (论文 or 教材).
// Kept in one place so App stays presentation-only and the wording is covered
// by tests.
//
// Only a question typed into the selection popover reaches the chat. 翻译 /
// 解释 are comments in the margin card (Word-style) and 精读 is answered in its
// own tab; none of them become chat messages.

/** The picked passage, quoted, with its page: what a question is about. */
export function quotePrompt(text: string, page: number): string {
  const quote = text.replace(/\s+/g, " ").trim();
  if (!quote) return "";
  const where = page > 0 ? `p.${page}` : "当前页";
  return `关于这段原文（${where}）：\n「${quote}」\n\n`;
}

/** The chat message for a question asked about a passage; empty when there is nothing to send. */
export function askPrompt(text: string, page: number, question: string): string {
  const asked = question.trim();
  const quote = quotePrompt(text, page);
  if (!asked || !quote) return "";
  return `${quote}${asked}`;
}
