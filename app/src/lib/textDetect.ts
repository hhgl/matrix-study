/** Cheap language check used to skip auto-translation for Chinese text. */
export function looksChinese(text: string): boolean {
  const cjk = text.match(/[\u4e00-\u9fff]/g)?.length ?? 0;
  return cjk / Math.max(1, text.length) > 0.3;
}
