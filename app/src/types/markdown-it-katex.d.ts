declare module "markdown-it-katex" {
  import type MarkdownIt from "markdown-it";
  const plugin: (md: MarkdownIt, options?: Record<string, unknown>) => MarkdownIt;
  export default plugin;
}