// Best-effort repair for LLM output that contains bare LaTeX (commands like
// `\boldsymbol{\alpha}` or `\mathbf{0}` WITHOUT the `$...$` / `$$...$$`
// delimiters that markdown-it-katex needs). Such output otherwise renders as
// raw text. This is a last-resort preprocessor: it must not touch math that is
// already correctly delimited or code spans, and must leave plain prose alone.
//
// The heuristic is anchored on backslash LaTeX commands (the unambiguous
// signal). From each command we expand to a maximal math run, consuming brace
// groups, operators, numbers and latin variables, but stopping at CJK
// characters and sentence punctuation. A run that occupies an entire line is
// wrapped as a display block ($$...$$); otherwise it is wrapped inline
// ($...$). The system prompt still asks the model to delimit math; this just
// repairs cases where it forgets.

type Mask = { placeholder: string; original: string };

// Private-use sentinels that will never appear in model output.
const MASK_OPEN = "M";
const MASK_CLOSE = "";

/**
 * Masks spans we must not modify, returning the masked string and a list of
 * placeholders to restore later. Order matters: $$ before $, fences before
 * inline code.
 *
 * Streaming caveat: a display-math block must be CLOSED to be masked. An
 * unclosed `$$` (very common mid-stream — the model opens `$$`, the closing
 * `$$` arrives several chunks later) is left in place verbatim; otherwise
 * wrapRuns would treat everything from the unclosed opener until the next
 * newline as orphaned LaTeX and inject a stray single `$`, producing the
 * malformed `$$ $\forall...$` sandwich that markdown-it-katex refuses to
 * render.
 */
function maskProtected(src: string): { text: string; masks: Mask[] } {
  const masks: Mask[] = [];
  let text = src;

  // First, fence out every PAIRED $$..$$ (non-greedy, single occurrence) by
  // replacing them with a sentinel; any UNPAIRED $$ is left as-is so the
  // surrounding prose can still wrap bare commands normally.
  text = text.replace(/\$\$[\s\S]*?\$\$/g, (match) => {
    const placeholder = MASK_OPEN + masks.length + MASK_CLOSE;
    masks.push({ placeholder, original: match });
    return placeholder;
  });

  const patterns: RegExp[] = [
    /```[\s\S]*?```/g, // fenced code blocks
    /`[^`\n]*`/g, // inline code
    /\$[^\$\n]+?\$/g, // inline math (single line)
  ];

  for (const re of patterns) {
    text = text.replace(re, (match) => {
      const placeholder = MASK_OPEN + masks.length + MASK_CLOSE;
      masks.push({ placeholder, original: match });
      return placeholder;
    });
  }
  return { text, masks };
}

function restoreMasks(text: string, masks: Mask[]): string {
  let out = text;
  for (const m of masks) {
    out = out.split(m.placeholder).join(m.original);
  }
  return out;
}

function isCommandChar(s: string, i: number): boolean {
  if (s[i] !== "\\") return false;
  const next = s[i + 1];
  if (next === undefined) return false;
  // A LaTeX command is `\` + letters, or `\` + a single non-letter symbol
  // (e.g. `\{`, `\,`, `\\`).
  return /[a-zA-Z]/.test(next) || /[{}[\]()|.,;:! ]/.test(next);
}

function consumeCommand(s: string, i: number): number {
  // Assumes s[i] === '\\'.
  let j = i + 1;
  // BOUND CHECK IS CRITICAL: without `j < s.length`, when a command name is
  // truncated at the end of the string (common mid-stream, e.g. the model has
  // emitted "\b" but not yet "oldsymbol"), s[j] becomes undefined and
  // /[a-zA-z]/.test(undefined) is TRUE (undefined coerces to "undefined",
  // which contains letters) — an infinite loop that freezes the JS thread.
  if (j < s.length && /[a-zA-Z]/.test(s[j])) {
    while (j < s.length && /[a-zA-Z]/.test(s[j])) j++;
  } else {
    j++; // single-symbol command
  }
  return j;
}

function consumeBalanced(
  s: string,
  i: number,
  open: string,
  close: string,
): number {
  // Assumes s[i] === open. Consumes through the matching close, nesting.
  let depth = 0;
  let j = i;
  for (; j < s.length; j++) {
    if (s[j] === open) depth++;
    else if (s[j] === close) {
      depth--;
      if (depth === 0) return j + 1;
    }
  }
  return j; // unbalanced; consume to end
}

const OPERATOR = /[+\-*/=<>|^_,.:;!?]/;
const ALNUM = /[0-9A-Za-z]/;

/**
 * From a command start at `i`, expand to a maximal math run and return
 * [start, end) plus whether it spans multiple lines (contains a \begin..\end).
 */
function findRun(s: string, i: number): [number, number, boolean] {
  let j = i;
  let spansLines = false;

  const consumeOne = (): boolean => {
    // skip spaces/tabs (but NOT newlines unless inside an environment)
    while (j < s.length && (s[j] === " " || s[j] === "\t")) j++;
    if (j >= s.length) return false;
    const c = s[j];
    if (c === "\n") {
      // A newline ends the run. A \begin{...}...\end{...} environment is
      // consumed atomically (j jumps from \begin to past \end{...}), so its
      // internal newlines are never visited here; spansLines only marks the
      // run as a display block, it must NOT keep the loop alive without
      // advancing j (that was an infinite loop that froze the page whenever
      // a matrix was followed by a line break).
      return false;
    }
    if (c === "\\") {
      if (!isCommandChar(s, j)) return false;
      // \begin{...} ... \end{...} may cross lines.
      if (s.startsWith("\\begin", j)) {
        const envEnd = s.indexOf("\\end", j);
        if (envEnd !== -1) {
          // consume up through the closing brace of \end{...}
          let k = consumeCommand(s, envEnd);
          if (s[k] === "{") k = consumeBalanced(s, k, "{", "}");
          j = k;
          spansLines = true;
          return true;
        }
      }
      j = consumeCommand(s, j);
      // consume a following brace/bracket argument group
      if (s[j] === "{") j = consumeBalanced(s, j, "{", "}");
      if (s[j] === "[") j = consumeBalanced(s, j, "[", "]");
      return true;
    }
    if (c === "{") {
      j = consumeBalanced(s, j, "{", "}");
      return true;
    }
    if (c === "[") {
      j = consumeBalanced(s, j, "[", "]");
      return true;
    }
    if (c === "(") {
      j = consumeBalanced(s, j, "(", ")");
      return true;
    }
    if (ALNUM.test(c)) {
      while (j < s.length && ALNUM.test(s[j])) j++;
      return true;
    }
    if (OPERATOR.test(c)) {
      j++;
      return true;
    }
    return false;
  };

  // Defense in depth: every successful consume must advance j; if it doesn't
  // (a bug), bail rather than spin forever and freeze the UI thread.
  while (j < s.length) {
    const before = j;
    if (!consumeOne()) break;
    if (j <= before) break;
  }

  // Expand backward over math glue/parens/groups/digits attached to the run.
  let start = i;
  while (start > 0) {
    const c = s[start - 1];
    if (c === " " || c === "\t") {
      start--;
      continue;
    }
    if (c === ")" || c === "]" || c === "}") {
      // Consume back to the matching opener so coefficients like `(-1)` stay
      // together with the math they attach to.
      const open = c === ")" ? "(" : c === "]" ? "[" : "{";
      const close = c;
      let depth = 0;
      let k = start - 1;
      for (; k >= 0; k--) {
        if (s[k] === close) depth++;
        else if (s[k] === open) {
          depth--;
          if (depth === 0) break;
        }
      }
      if (depth === 0) {
        start = k;
        continue;
      }
      start--; // unmatched; just consume the closer
      continue;
    }
    if (ALNUM.test(c) || OPERATOR.test(c)) {
      start--;
      continue;
    }
    break;
  }
  // Trim leading/trailing spaces we absorbed.
  while (start < j && (s[start] === " " || s[start] === "\t")) start++;
  while (j > start && (s[j - 1] === " " || s[j - 1] === "\t")) j--;

  return [start, j, spansLines];
}

function wrapRuns(text: string): string {
  let out = "";
  let i = 0;
  while (i < text.length) {
    // A $$ belongs to either a paired display block (handled by the mask) or
    // an unclosed opener the model is still streaming. An unclosed opener
    // would swallow everything to end-of-text as literal TeX (because
    // markdown-it-katex's math_block keeps scanning until it sees the next
    // $$ at a line end, often several paragraphs away). Drop the unclosed
    // opener so downstream bare LaTeX commands can still be wrapped
    // normally.
    if (text[i] === "$" && text[i + 1] === "$") {
      i += 2;
      continue;
    }
    if (isCommandChar(text, i)) {
      const [start, end, spansLines] = findRun(text, i);
      const run = text.slice(start, end);
      // Display block if the run is an environment, or if it occupies the
      // whole line (only whitespace around it).
      const lineStart = text.lastIndexOf("\n", start) + 1;
      const lineEnd = (() => {
        const nx = text.indexOf("\n", end);
        return nx === -1 ? text.length : nx;
      })();
      const before = text.slice(lineStart, start).trim();
      const after = text.slice(end, lineEnd).trim();
      const isBlock = spansLines || (before === "" && after === "");

      // findRun may have expanded `start` backward past `i` to include a
      // leading coefficient (e.g. `(-1)`); those characters were already
      // appended to `out`, so pull them back out before emitting the wrap.
      if (start < i) out = out.slice(0, out.length - (i - start));
      out += isBlock ? `$$\n${run}\n$$` : `$${run}$`;
      // A run must always advance past i; if it doesn't (e.g. an empty or
      // pathological run), step forward one char to avoid an infinite loop.
      i = Math.max(end, i + 1);
    } else {
      out += text[i];
      i++;
    }
  }
  return out;
}

export function autoWrapMath(src: string): string {
  if (!src) return src;
  const { text, masks } = maskProtected(src);
  const wrapped = wrapRuns(text);
  return restoreMasks(wrapped, masks);
}
