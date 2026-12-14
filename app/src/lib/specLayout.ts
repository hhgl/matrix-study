// Turns the flat pandoc HTML of a 3GPP spec into a structured document a
// stylesheet can lay out properly. pandoc flattens Word's numbered headings
// into `<h1>…<h6>` (one level per clause depth) and loses lists, captions,
// notes and the procedural "1> …" steps: everything becomes `<p>`. This module
// adds structure back, as pure string rewriting, before the HTML is shown.

/** Matches "4.2.1a Title" / "5.7.8.1 General" at the start of a heading. */
const CLAUSE_NUMBER = /^(\d+(?:\.\d+)*[a-z]?)\s+(.*)$/;

/** Matches "A.2.3 Title" annex clause numbers. */
const ANNEX_NUMBER = /^([A-Z](?:\.\d+)+[a-z]?)\s+(.*)$/;

/** A procedural step: "1> if the …", "2> …" (pandoc escapes ">" as "&gt;"). */
const STEP = /^(\d+)&gt;\s*(.*)$/;

/** Figure / table captions pandoc leaves as plain paragraphs. */
const CAPTION = /^(Figure|Table)\s([\dA-Za-z]+(?:[.\-][\dA-Za-z]+)*)([:.])\s*(.*)$/;

/** "NOTE 1: …" / "NOTE:" paragraphs. */
const NOTE = /^NOTE(?:\s\d+)?:\s*(.*)$/;

/**
 * Runs of the 3GPP front matter: the title page, the printed table of
 * contents, the Foreword and the copyright block. They come before clause 1.
 */
const FRONT_MATTER_TITLES = new Set(["contents", "foreword", "copyright notification"]);

/** Older spec indexes can give several entries the same clause number. */
export function specSectionAnchor(section: { number: string; title: string }): string {
  return `${section.number} ${section.title}`.trim();
}

/** Collapses whitespace and strips tags; `&gt;` is kept so STEP can see it. */
/** Prose block counter: gives every translatable block a stable index within the document. */
let proseCounter = 0;

/**
 * Marks a prose element as translatable: `data-prose="<index>"` plus the
 * plain text in `data-source`, so the reader can batch the sources without
 * scraping the DOM and later drop the Chinese into the element.
 */
function markProse(tag: string, attrs: string, inner: string, source?: string): string {
  if (!proseMarking) return `<${tag}${attrs}>${inner}</${tag}>`;
  const index = proseCounter++;
  const text = source ?? plain(inner);
  return `<${tag}${attrs} data-prose="${index}" data-source="${escapeAttr(text)}">${inner}</${tag}>`;
}


function escapeAttr(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
}

/** Resets the prose counter (one document at a time). */
export function resetProseCounter(): void {
  proseCounter = 0;
}

function decodeEntities(text: string): string {
  // the source text is compared with what the reader shows and sent to the model: it must be the characters,
  // not pandoc's `&gt;`/`&amp;`/`&#x2115;` spellings of them
  return text
    .replace(/&#x([0-9a-f]+);/gi, (_, hex: string) => String.fromCodePoint(parseInt(hex, 16)))
    .replace(/&#(\d+);/g, (_, dec: string) => String.fromCodePoint(Number(dec)))
    .replace(/&gt;/g, ">")
    .replace(/&lt;/g, "<")
    .replace(/&quot;/g, '"')
    .replace(/&#39;|&apos;/g, "'")
    .replace(/&nbsp;/g, " ")
    .replace(/&amp;/g, "&");
}

function plain(html: string): string {
  return decodeEntities(
    html
      .replace(/<br\s*\/?>/gi, " ")
      .replace(/<[^>]+>/g, "")
      .replace(/\s+/g, " ")
      .trim(),
  );
}

/** While set, `markProse` leaves paragraphs unmarked: the title page is never translated. */
let proseMarking = true;

/** Body HTML with the same formatting as `structureBody` but without prose indices: used for the title page. */
function plainBody(html: string): string {
  proseMarking = false;
  try {
    return structureBody(html);
  } finally {
    proseMarking = true;
  }
}

/** Splits the document into top-level blocks: a heading and everything up to the next heading of any level. */
interface Block {
  level: number; // 1..6, 7 for p.heading (annex)
  id: string;
  attrs: string; // raw attributes of the heading tag
  inner: string; // heading inner HTML
  body: string; // HTML between this heading and the next one
}

const BLOCK_RE =
  /<(h[1-6]|p)([^>]*)>((?:(?!<\/?(?:h[1-6]|p)[\s>])[^])*?)<\/\1>/g;

function parseBlocks(html: string): { before: string; blocks: Block[] } {
  const blocks: Block[] = [];
  let before = "";
  let last = 0;
  for (const m of html.matchAll(BLOCK_RE)) {
    const tag = m[1];
    const attrs = m[2] ?? "";
    if (tag === "p" && !/\bclass="[^"]*\bheading\b/.test(attrs)) {
      // a plain paragraph: not a heading, but it may belong to the previous block's body
      continue;
    }
    if (!blocks.length) before = html.slice(0, m.index);
    else blocks[blocks.length - 1].body += html.slice(last, m.index);
    const id = /\bid="([^"]*)"/.exec(attrs)?.[1] ?? "";
    blocks.push({
      level: tag === "p" ? 7 : Number(tag[1]),
      id,
      attrs,
      inner: m[3] ?? "",
      body: "",
    });
    last = m.index! + m[0].length;
  }
  if (blocks.length) blocks[blocks.length - 1].body += html.slice(last);
  else before = html;
  return { before, blocks };
}

/** A heading's clause number ("4.2.1a") when it has one. */
function clauseNumber(block: Block): string | null {
  const text = plain(block.inner);
  return CLAUSE_NUMBER.exec(text)?.[1] ?? ANNEX_NUMBER.exec(text)?.[1] ?? null;
}

/**
 * Rewrites the paragraphs of one clause body:
 * - "1> …" steps become an ordered list with the step number kept;
 * - "- …" dash bullets become a list;
 * - "Figure x: …" captions attach to the picture right before them;
 * - "NOTE" paragraphs become a note block;
 * - "where:" / "x the first digit:" definition runs become a definition list.
 */
export function structureBody(body: string): string {
  // the counter is reset per document (structureSpec), not per clause: structureSpec calls
  // this once per clause section and a reset here would restart every clause at index 0
  const out: string[] = [];
  const paragraphs = body.split(/(?=<p[\s>])/);
  let list: { kind: "steps" | "bullets"; items: string[] } | null = null;
  let definitions: { term: string; text: string }[] | null = null;
  let definitionsOpen = false;
  let pendingFigure = false;

  const flushList = () => {
    if (!list) return;
    const tag = list.kind === "steps" ? "ol" : "ul";
    out.push(`<${tag} class="clause-list ${list.kind}">${list.items.join("")}</${tag}>`);
    list = null;
  };
  const flushDefinitions = () => {
    if (!definitions || definitionsOpen) return;
    if (definitions.length) {
      out.push(
        `<dl class="clause-defs">${definitions.map((d) => `<dt>${d.term}</dt><dd>${d.text}</dd>`).join("")}</dl>`,
      );
    }
    definitions = null;
  };
  const flushAll = () => {
    flushList();
    flushDefinitions();
  };

  for (const raw of paragraphs) {
    if (!raw.trim()) {
      continue;
    }
    const open = /^<p([^>]*)>/.exec(raw);
    if (!open) {
      // tables, images outside paragraphs, block quotes: pass through
      flushAll();
      pendingFigure = /<img\b/.test(raw);
      out.push(raw);
      continue;
    }
    const inner = raw.slice(open[0].length).replace(/<\/p>\s*$/, "");
    const text = plain(inner);

    // procedural step
    const step = STEP.exec(inner);
    if (step && !/<(em|strong)>/.test(inner.slice(0, 4))) {
      flushDefinitions();
      if (!list || list.kind !== "steps") flushList();
      // the step marker ("1>") is layout, not text: the source is the step itself
      (list ??= { kind: "steps", items: [] }).items.push(
        markProse("li", ` class="step" data-step="${step[1]}"`, `<span class="step-n">${step[1]}&gt;</span> ${step[2]}`, plain(step[2])),
      );
      continue;
    }
    // dash bullet ("- the radio related information …")
    if (/^[-–]\s+\S/.test(inner) && !/^[-–]\s*\d/.test(inner)) {
      flushDefinitions();
      if (!list || list.kind !== "bullets") flushList();
      (list ??= { kind: "bullets", items: [] }).items.push(markProse("li", "", inner.replace(/^[-–]\s+/, "")));
      continue;
    }
    flushList();

    // caption right after a picture: wrap the two into a figure
    const caption = CAPTION.exec(text);
    if (caption) {
      flushDefinitions();
      const label = `${caption[1]} <span class="caption-no">${caption[2]}</span>:`;
      const rest = caption[4] ?? "";
      if (pendingFigure && out.length) {
        const previous = out[out.length - 1];
        if (/^<p[^>]*>\s*<img\b[^>]*>\s*<\/p>$/.test(previous.trim())) {
          out[out.length - 1] = `<figure class="spec-figure">${previous.trim()}<figcaption>${label} ${rest}</figcaption></figure>`;
          pendingFigure = false;
          continue;
        }
      }
      out.push(`<p class="caption">${label} ${rest}</p>`);
      pendingFigure = false;
      continue;
    }
    pendingFigure = /^\s*<img\b/.test(inner);

    // NOTE paragraph
    const note = NOTE.exec(text);
    if (note) {
      flushDefinitions();
      out.push(`<p class="note"><span class="note-label">${text.slice(0, text.indexOf(":") + 1)}</span>${inner.replace(/^NOTE[^:]*:/, "")}</p>`);
      continue;
    }

    if (/^Version [\d.x.yz]+$/.test(text)) {
      out.push(`<p class="version-line">${inner}</p>`);
      continue;
    }
    // definition run in the Foreword: "where:" followed by "x the first digit:" lines
    if (/^where:$/.test(text)) {
      flushDefinitions();
      definitions = [];
      out.push(`<p class="lead-in">${inner}</p>`);
      continue;
    }
    if (definitions) {
      // a term: "x the first digit:", "y the second digit is incremented …", "z the third digit …"
      const term = /^([xyz])\s+(the\s+[\s\S]*)$/.exec(inner);
      if (term) {
        definitions.push({ term: term[1], text: term[2] });
        continue;
      }
      // sub-items of the previous term ("1 presented to TSG for information;", "or greater …")
      if (definitions.length && (/^[\d(]/.test(text) || /^or\b/.test(text))) {
        const current = definitions[definitions.length - 1];
        current.text += ` <br />${inner}`;
        continue;
      }
      flushDefinitions();
    }

    // term definitions ("**BH RLC channel:** An RLC channel …")
    const term = /^<strong>([^<]+?):<\/strong>\s*([\s\S]*)$/.exec(inner);
    if (term) {
      flushList();
      if (!definitionsOpen) {
        out.push(`<dl class="clause-defs terms">`);
        definitionsOpen = true;
        definitions = [];
      }
      out.push(`<dt>${term[1]}</dt><dd>${term[2]}</dd>`);
      continue;
    }
    if (definitionsOpen) {
      out.push(`</dl>`);
      definitionsOpen = false;
      definitions = null;
    }
    out.push(markProse("p", open[1], inner));
  }
  if (definitionsOpen) out.push(`</dl>`);
  flushAll();
  return out.join("");
}

/**
 * Wraps every clause (heading + body) in `<section class="clause" data-level>`
 * with the number split out as `<span class="no">`, groups the front matter,
 * and drops the leading `<br />` pandoc keeps in some headings.
 */
export function structureSpec(html: string): string {
  if (!html) return html;
  resetProseCounter();
  const { before, blocks } = parseBlocks(html);
  if (!blocks.length) return html;
  // Everything before clause 1 is front matter: the title page (pandoc's
  // <header> + the cover paragraphs + copyright + the printed table of
  // contents), then the Foreword.  Each gets its own <section> so the
  // stylesheet can give the cover a page-like card and hide the TOC by default.
  const contentsIndex = blocks.findIndex((b) => plain(b.inner).toLowerCase() === "contents");
  const contents = contentsIndex >= 0 ? blocks[contentsIndex] : null;
  const cover = contents ? blocks.slice(0, contentsIndex) : [];
  const coverHtml =
    before +
    cover
      .map((b) => {
        const tag = b.level === 7 ? "p" : `h${b.level}`;
        const own = b.level === 7 ? markProse(tag, b.attrs, b.inner) : `<${tag}${b.attrs}>${b.inner}</${tag}>`;
        return `${own}${plainBody(b.body)}`;
      })
      .join("");
  const toc = contents
    ? contents.body.replace(
        /<p>([\s\S]*?)\s*<a href="([^"]*)">(\d+)<\/a><\/p>/g,
        '<p class="toc-line"><a href="$2"><span class="toc-title">$1</span><span class="toc-page">$3</span></a></p>',
      )
    : "";
  const titlePage = `${coverHtml}<section class="toc" data-role="spec-toc"><h2 class="toc-heading">Contents</h2>${toc}</section>`;
  const out: string[] = [`<section class="titlepage">${titlePage}</section>`];

  let frontOpen = false;
  const closeFront = () => {
    if (frontOpen) {
      out.push("</section>");
      frontOpen = false;
    }
  };

  blocks.forEach((block, index) => {
    if (contents && index <= contentsIndex) return; // cover + printed TOC live in the title page
    const text = plain(block.inner);
    const number = clauseNumber(block);
    const isFront = !number && FRONT_MATTER_TITLES.has(text.toLowerCase());
    const isAnnex = block.level === 7 || /^Annex\s[A-Z]/.test(text);

    if (isFront) {
      closeFront();
      out.push(`<section class="front-matter ${text.toLowerCase().replace(/\s+/g, "-")}">`);
      out.push(`<h1${block.id ? ` id="${block.id}"` : ""} class="front-heading">${block.inner.replace(/^<br\s*\/?>\s*/i, "").trim()}</h1>`);
      out.push(structureBody(block.body));
      out.push("</section>");
      frontOpen = false;
      return;
    }

    const inner = block.inner
      .replace(/^<br\s*\/?>\s*/i, "")
      .replace(/\s+/g, " ")
      .trim();
    let headingInner = inner;
    let cls = "clause";
    let dataLevel = block.level;
    if (number) {
      const rest = inner.replace(new RegExp(`^\\s*${number.replace(/\./g, "\\.")}\\s*`), "");
      headingInner = `<span class="no">${number}</span> <span class="title">${rest}</span>`;
    } else if (isAnnex) {
      const m = /^(Annex\s+[A-Z](?:\s*\([^)]*\))?)\s*[::]?\s*(.*)$/i.exec(inner);
      if (m) {
        headingInner = `<span class="no">${m[1]}</span> <span class="title">${m[2] ?? ""}</span>`;
        dataLevel = 1;
        cls = "clause annex";
      }
    }

    closeFront();
    const tag = block.level === 7 ? "p" : `h${block.level}`;
    const idAttr = block.id ? ` id="${block.id}"` : "";
    out.push(
      `<section class="${cls}" data-level="${dataLevel}"${number ? ` data-clause="${number}"` : ""}>` +
        `<${tag}${idAttr} class="clause-heading">${headingInner}</${tag}>` +
        structureBody(block.body),
      "</section>",
    );
  });
  closeFront();
  return out.join("");
}
