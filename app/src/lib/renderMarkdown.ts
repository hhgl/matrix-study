// Renders assistant chat text as Markdown with KaTeX math (inline $..$ and
// block $$..$$). Pure function so the markup can be unit-tested without a DOM.
// The output is raw HTML: callers (e.g. ChatPanel) must use v-html and trust
// the source — in this app only the LLM stream flows through here, never raw
// user input.

import MarkdownIt from "markdown-it";
// markdown-it-katex is published as a CJS module whose export IS the plugin
// function. The `* as` form yields a Module namespace which markdown-it's
// `use()` rejects, so we import the default and pass it through.
import mdKatex from "markdown-it-katex";
import "katex/dist/katex.min.css";
import { autoWrapMath } from "./autoWrapMath";

const md = new MarkdownIt({
  html: false, // escape raw HTML; the LLM output is not trusted
  linkify: true,
  breaks: false,
  typographer: false,
});

md.use(mdKatex);

export function renderMarkdown(src: string): string {
  if (!src) return "";
  // Repair any bare LaTeX the model emitted without $...$ delimiters before
  // markdown runs, otherwise it shows as raw text (and markdown's text
  // escaping mangles the backslashes). Already-delimited math/code is left
  // untouched by autoWrapMath.
  return md.render(autoWrapMath(src));
}
