<script setup lang="ts">
// Renders a 3GPP spec (pandoc HTML) as a readable document and scrolls to a
// clause on demand. pandoc gives every heading an `id` derived from its text,
// so the tree's clause number ("5.2.2") is matched against headings whose text
// starts with that number — no extra mapping file needed. The spec's own
// printed page numbers are shown in the toolbar because a docx has no pages.
import { nextTick, onBeforeUnmount, ref, watch } from "vue";
import { onTranslatedLine, specHtml, translateDocument } from "../api";
import { trace } from "../lib/frontendLog";
import { resolveSpecMedia } from "../lib/specMedia";
import { stripDocumentChrome } from "../lib/sanitizeHtml";
import { structureSpec } from "../lib/specLayout";

const props = defineProps<{
  /** Active course id; the document is re-read whenever it changes. */
  courseId: string;
  /** Clause number (or chapter title) to scroll to. */
  anchor: string | null;
  /** The section's printed page, when the tree knows it. */
  page: number | null;
}>();
const emit = defineEmits<{ (event: "loaded", headings: number): void }>();

const root = ref<HTMLElement | null>(null);
const html = ref("");
const error = ref("");
const loading = ref(false);

/**
 * Line-by-line translation: the prose blocks the reader can see are sent in
 * slices, and each finished line is dropped under its paragraph as soon as
 * the model writes it (streamed, not waited for). Lines are cached in the
 * backend by source text, so reopening the same document shows them at once
 * and only never-seen paragraphs are requested again.
 */
const TRANSLATE_KEY = "matrixstudy.spec.translate";
const SLICE_CHARS = 1800;
const translate = ref(localStorage.getItem(TRANSLATE_KEY) === "1");
const translating = ref(false);
const translatedCount = ref(0);
/** Chinese per prose index, written straight into the DOM so `html` stays the pandoc source. */
const shown = new Map<number, string>();
let stopLines: (() => void) | null = null;
let translateRun = 0;

function setTranslate(next: boolean) {
  translate.value = next;
  localStorage.setItem(TRANSLATE_KEY, next ? "1" : "0");
  if (next) {
    void translateVisible();
  } else {
    translateRun++;
    stopLines?.();
    stopLines = null;
    translating.value = false;
    root.value?.querySelectorAll<HTMLElement>("[data-prose] .zh-line").forEach((el) => el.remove());
  }
}

/** Puts a Chinese line under its paragraph (or replaces the one already there). */
function showLine(index: number, text: string) {
  shown.set(index, text);
  const host = root.value?.querySelector<HTMLElement>(`[data-prose="${index}"]`);
  if (!host) return;
  let line = host.querySelector<HTMLElement>(":scope > .zh-line");
  if (!line) {
    line = document.createElement("span");
    line.className = "zh-line";
    line.dataset.role = "zh-line";
    host.appendChild(line);
  }
  line.textContent = text;
}

/** Slices the visible prose blocks by character budget, skipping ones already shown. */
/** Address blocks, version lines, reference numbers and trademarks: translating them is noise. */
const NOT_PROSE =
  /^\s*(\d+(\.\d+)*\s*$|\d+\s+3GPP|3GPP|ETSI|GSM|UMTS|LTE|\(Release|Tel\.|Fax|http|www\.|Post address|support office)/i;
/** A line is prose when it has a verb-sized run of words, not a label or an address. */
function isProse(text: string): boolean {
  const t = text.replace(/\s+/g, " ").trim();
  if (t.length < 25) return false;
  if (NOT_PROSE.test(t)) return false;
  const letters = t.replace(/[^A-Za-z]/g, "");
  return letters.length >= 20;
}

/** One paragraph to translate: its prose index (where the Chinese goes) and its English source. */
interface PendingProse {
  index: number;
  source: string;
}

function pendingSlices(): PendingProse[][] {
  const blocks = Array.from(root.value?.querySelectorAll<HTMLElement>("[data-prose]") ?? []);
  const slices: PendingProse[][] = [];
  let current: PendingProse[] = [];
  let chars = 0;
  for (const block of blocks) {
    const source = block.dataset.source ?? "";
    const index = Number(block.dataset.prose);
    if (!isProse(source) || shown.has(index) || !nearViewport(block)) continue;
    if (current.length && chars + source.length > SLICE_CHARS) {
      slices.push(current);
      current = [];
      chars = 0;
    }
    current.push({ index, source });
    chars += source.length;
  }
  if (current.length) slices.push(current);
  return slices;
}

/** Only what is on screen (plus a screen of margin) is translated; scrolling brings the next batch. */
function nearViewport(el: HTMLElement): boolean {
  const host = root.value?.getBoundingClientRect();
  if (!host) return true;
  const rect = el.getBoundingClientRect();
  // jsdom (tests) has no layout at all: treat everything as visible there
  if (typeof host.height !== "number" || (host.width === 0 && host.height === 0 && rect.width === 0 && rect.height === 0)) return true;
  // one screen of margin on each side, never less than 600px (a short reader still sees a whole screenful ahead)
  const margin = Math.max(host.height, 600);
  return rect.bottom >= host.top - margin && rect.top <= host.bottom + margin;
}

let scrollTimer: ReturnType<typeof setTimeout> | null = null;
function onScroll() {
  if (!translate.value || translating.value) return;
  if (scrollTimer) clearTimeout(scrollTimer);
  scrollTimer = setTimeout(() => void translateVisible(), 300);
}

async function translateVisible() {
  if (!translate.value || translating.value) return;
  const run = ++translateRun;
  translating.value = true;
  try {
    let slices = pendingSlices();
    let guard = 0;
    while (slices.length && guard++ < 2000) {
      for (const slice of slices) {
        if (run !== translateRun) return;
        // the stream reports `index` into THIS request: the slice knows which prose block each line belongs to
        const indices = slice.map((item) => item.index);
        const texts = slice.map((item) => item.source);
        stopLines?.();
        const unlisten = await onTranslatedLine((line) => {
          const prose = indices[line.index];
          if (prose !== undefined) showLine(prose, line.text);
        });
        stopLines = unlisten;
        try {
          const result = await translateDocument(texts);
          if (run !== translateRun) return;
          // lines that were served from the cache arrive only in the result
          result.forEach((text, i) => {
            if (text && !shown.has(indices[i])) showLine(indices[i], text);
          });
          translatedCount.value = root.value?.querySelectorAll('[data-role="zh-line"]').length ?? shown.size;
        } finally {
          unlisten();
          if (stopLines === unlisten) stopLines = null;
        }
      }
      // stop after this screen: the backend already served the cached lines and streamed the new ones.
      // A paragraph that still has no line was refused by the model (or cut off): do not ask again this pass.
      slices = [];
    }
  } catch (e) {
    trace(`spec translate failed: ${e instanceof Error ? e.message : String(e)}`);
  } finally {
    if (run === translateRun) translating.value = false;
  }
}

async function load() {
  if (!props.courseId) return;
  loading.value = true;
  error.value = "";
  html.value = "";
  try {
    // Defence in depth: imports already strip this, but a package produced
    // before that (or by hand) must never restyle the whole app.
    html.value = structureSpec(await resolveSpecMedia(stripDocumentChrome(await specHtml())));
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
    loading.value = false;
    return;
  }
  loading.value = false;
  // the article only mounts once `loading` is false: give it a tick
  await nextTick();
  root.value?.querySelectorAll("img").forEach((img) => {
    img.addEventListener("click", () => img.classList.toggle("zoomed"));
  });
  root.value?.querySelector<HTMLElement>(".toc")?.addEventListener("click", (event) => {
    const toc = event.currentTarget as HTMLElement;
    // clicking anywhere on the collapsed strip expands it; a line then navigates
    if (!toc.classList.contains("expanded")) {
      toc.classList.add("expanded");
      event.preventDefault();
    }
  });
  emit("loaded", root.value?.querySelectorAll(".clause-heading").length ?? 0);
  if (props.anchor) await scrollTo(props.anchor);
  shown.clear();
  translatedCount.value = 0;
  if (translate.value) {
    // the document opens on the cover page: move to the first real clause so there is something to translate
    if (!props.anchor && !props.page) {
      const firstClause = root.value?.querySelector<HTMLElement>(".clause-heading, .front-heading");
      if (firstClause) firstClause.scrollIntoView({ block: "start" });
    }
    void translateVisible();
  }
}

/** Finds the heading element for a clause number or exact title. */
function headingFor(anchor: string): HTMLElement | null {
  const doc = root.value;
  if (!doc) return null;
  const wanted = anchor.trim();
  if (!wanted) return null;
  const headings = Array.from(
    doc.querySelectorAll<HTMLElement>(".clause-heading,.front-heading,h1,h2,h3,h4,h5,h6,p.heading"),
  );
  const norm = (s: string) => s.replace(/\s+/g, " ").trim();
  // The structured heading splits "Annex A (informative): Guidelines" into
  // number + title spans, so the colon disappears from textContent: compare
  // on letters and digits only for the exact-title fallback.
  const loose = (s: string) => norm(s).toLowerCase().replace(/[^a-z0-9\u00c0-\uffff]+/g, " ");
  const text = (el: HTMLElement) => norm(el.textContent ?? "");
  // 1. clause number prefix: "5.2.2" matches "5.2.2 System information…"
  const byPrefix = headings.find((h) => {
    const t = text(h);
    return t === wanted || t.startsWith(`${wanted} `) || t.startsWith(wanted);
  });
  if (byPrefix) return byPrefix;
  // 2. exact title (Annex / 前言 sections), ignoring punctuation
  const lower = loose(wanted);
  return headings.find((h) => loose(text(h)) === lower) ?? null;
}

async function scrollTo(anchor: string) {
  await nextTick();
  const el = headingFor(anchor);
  if (!el || !root.value) return;
  el.scrollIntoView({ block: "start", behavior: "smooth" });
  el.classList.remove("flash");
  // restart the flash animation
  void el.offsetWidth;
  el.classList.add("flash");
}

onBeforeUnmount(() => {
  translateRun++;
  stopLines?.();
});
watch(() => props.courseId, load, { immediate: true });
watch(
  () => props.anchor,
  (anchor) => {
    if (anchor) void scrollTo(anchor);
  },
);

defineExpose({ load, scrollTo, headingFor, translate, translating, translatedCount, setTranslate });
</script>

<template>
  <div ref="root" class="spec-reader" data-role="spec-reader" @scroll.passive="onScroll">
    <p v-if="loading" class="state" data-role="spec-loading">正在打开规范…</p>
    <p v-else-if="error" class="state error" data-role="spec-error">{{ error }}</p>
    <!-- eslint-disable-next-line vue/no-v-html -- the HTML is produced locally by pandoc from the spec docx -->
    <article v-else class="doc" data-role="spec-doc" v-html="html" />
    <button
      v-if="!loading && !error"
      type="button"
      class="translate-toggle"
      :class="{ on: translate }"
      data-action="toggle-spec-translate"
      :aria-pressed="translate"
      :title="translate ? '关闭逐段翻译' : '逐段翻译成中文（译过的会保存）'"
      @click="setTranslate(!translate)"
    >{{ translate ? (translating ? `翻译中 ${translatedCount}` : `已译 ${translatedCount}`) : "译" }}</button>
  </div>
</template>

<style scoped>
.spec-reader {
  flex: 1;
  min-height: 0;
  overflow: auto;
  container-type: inline-size;
  container-name: reader;
  padding: 24px 32px 64px;
  background: var(--panel);
  color: var(--fg);
  font-family: "Iowan Old Style", "Palatino Linotype", Palatino, "Charter", "Source Serif Pro", Georgia, "Songti SC", "Noto Serif CJK SC", serif;
  font-size: 14px;
  line-height: 1.45;
  scroll-behavior: smooth;
}
.translate-toggle {
  position: sticky;
  bottom: 16px;
  margin-left: calc(100% - 56px);
  margin-bottom: -40px;
  z-index: 4;
  height: 28px;
  padding: 0 12px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg-dim);
  font-size: 13px;
  cursor: pointer;
}
.translate-toggle.on {
  border-color: var(--accent);
  color: var(--accent);
}
.doc :deep([data-prose] > .zh-line) {
  display: block;
  margin-top: 3px;
  color: var(--fg-dim);
  font-family: "PingFang SC", "Hiragino Sans GB", "Songti SC", "Noto Serif CJK SC", serif;
  font-size: 13.5px;
  line-height: 1.5;
}
.doc :deep([data-prose] > .zh-line::before) {
  content: "译 ";
  opacity: 0.6;
}
.state {
  margin: 40px auto;
  text-align: center;
  color: var(--fg-dim);
}
.state.error {
  color: var(--danger);
}
.doc {
  max-width: 860px;
  margin: 0 auto;
}
.doc :deep(h1),
.doc :deep(h2),
.doc :deep(h3),
.doc :deep(h4),
.doc :deep(h5),
.doc :deep(h6) {
  font-family: inherit;
  font-weight: 600;
  line-height: 1.3;
  scroll-margin-top: 16px;
}
.doc :deep(h1) {
  font-size: 17px;
  margin: 1.6em 0 0.5em;
}
.doc :deep(h2) {
  font-size: 14px;
  margin: 1.4em 0 0.4em;
}
.doc :deep(h3),
.doc :deep(h4),
.doc :deep(h5),
.doc :deep(h6) {
  font-size: 14px;
  margin: 1.2em 0 0.3em;
}

/* ── title page ─────────────────────────────────────────────────────────── */
.doc :deep(.titlepage) {
  margin: 0 0 28px;
  padding: 32px 40px 22px;
  border: 1px solid var(--line);
  border-radius: 14px;
  background: var(--bg-elev);
}
.doc :deep(.titlepage > header) {
  margin: 0 0 12px;
}
.doc :deep(header h1.title) {
  margin: 0 0 4px;
  font-size: 26px;
  border: none;
  letter-spacing: -0.01em;
}
.doc :deep(.titlepage > p) {
  margin: 0 0 2px;
  color: var(--fg-dim);
  font-size: 13.5px;
}
/* the lines that make up the cover: version, kind, body, title, release */
.doc :deep(.titlepage > p:nth-of-type(1)) {
  color: var(--fg);
  font-weight: 600;
}
.doc :deep(.titlepage > p:nth-of-type(2)),
.doc :deep(.titlepage > p:nth-of-type(3)),
.doc :deep(.titlepage > p:nth-of-type(4)),
.doc :deep(.titlepage > p:nth-of-type(5)) {
  text-transform: uppercase;
  letter-spacing: 0.06em;
  font-size: 12px;
}
.doc :deep(.titlepage > p:nth-of-type(6)) {
  margin-top: 14px;
  color: var(--fg);
  font-size: 19px;
  font-weight: 600;
  text-transform: none;
  letter-spacing: 0;
}
.doc :deep(.titlepage > p:nth-of-type(7)) {
  color: var(--fg-dim);
  text-transform: none;
  letter-spacing: 0;
  font-size: 13.5px;
}
.doc :deep(.titlepage > p img) {
  display: inline-block;
  margin: 18px 6px 4px 0;
  background: #fff;
}
.doc :deep(.titlepage > p:last-of-type) {
  margin-top: 18px;
  font-size: 12px;
  line-height: 1.5;
}
.doc :deep(.titlepage > blockquote) {
  margin: 10px 0;
  padding: 0 0 0 12px;
  border-left: 2px solid var(--line);
  color: var(--fg-dim);
  font-size: 12.5px;
}
.doc :deep(.titlepage > blockquote p) {
  margin: 0;
}
.doc :deep(.titlepage > hr) {
  display: none;
}
.doc :deep(.titlepage > p em strong) {
  display: block;
  margin-top: 18px;
  font-size: 13px;
  font-style: normal;
  letter-spacing: 0.04em;
  text-transform: uppercase;
  color: var(--fg-dim);
}
.doc :deep(.titlepage > p:not([class]):not(:nth-of-type(-n+7)):not(:last-of-type)) {
  font-size: 12.5px;
}

/* the printed table of contents is long (400 lines): show the first screen, expand on demand */
.doc :deep(.toc) {
  margin-top: 28px;
  border-top: 1px solid var(--line);
  padding-top: 14px;
}
.doc :deep(.toc-heading) {
  margin: 0 0 8px;
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--fg-dim);
}
.doc :deep(.toc) {
  max-height: 220px;
  overflow: hidden;
  position: relative;
  columns: 2;
  column-gap: 28px;
  font-size: 12.5px;
  transition: max-height 0.25s ease;
}
.doc :deep(.toc::after) {
  content: "展开目录";
  position: absolute;
  inset: auto 0 0 0;
  padding: 28px 0 6px;
  text-align: center;
  color: var(--accent);
  font-size: 12px;
  background: linear-gradient(transparent, var(--bg-elev) 60%);
  cursor: pointer;
}
.doc :deep(.toc.expanded) {
  max-height: none;
}
.doc :deep(.toc.expanded::after) {
  display: none;
}
.doc :deep(.toc-line) {
  margin: 0 0 1px;
  break-inside: avoid;
}
.doc :deep(.toc-line a) {
  display: flex;
  justify-content: space-between;
  gap: 10px;
  padding: 1px 4px;
  border-radius: 4px;
  color: var(--fg-dim);
  text-decoration: none;
}
.doc :deep(.toc-line a:hover) {
  background: var(--bg-hover);
  color: var(--fg);
}
.doc :deep(.toc-title) {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.doc :deep(.toc-page) {
  flex: 0 0 auto;
  font-variant-numeric: tabular-nums;
  color: var(--fg-dim);
  opacity: 0.7;
}

/* ── front matter (Foreword) ────────────────────────────────────────────── */
.doc :deep(.front-matter) {
  margin: 0 0 28px;
  padding: 8px 0 0;
  border-top: 1px solid var(--line);
}
.doc :deep(.front-heading) {
  margin: 0 0 8px;
  font-size: 17px;
  font-weight: 700;
}
.doc :deep(.front-matter p) {
  margin: 0 0 0.45em;
}
.doc :deep(.version-line) {
  margin: 0.6em 0 0.2em !important;
  font-weight: 600;
}
.doc :deep(.lead-in) {
  margin: 0.2em 0 0.4em !important;
  color: var(--fg-dim);
  font-style: italic;
}
.doc :deep(.clause-defs) {
  display: grid;
  grid-template-columns: max-content 1fr;
  gap: 2px 14px;
  margin: 4px 0 8px;
}
.doc :deep(.clause-defs dt) {
  font-weight: 700;
  white-space: nowrap;
}
.doc :deep(.clause-defs dd) {
  margin: 0;
}

/* ── clauses ────────────────────────────────────────────────────────────── */
/* a clause is a section whose heading carries the number in the left margin */
.doc :deep(section.clause) {
  position: relative;
  padding-left: 64px;
  margin: 0 0 8px;
}
/* nesting: each deeper level indents a little, like the printed spec */
.doc :deep(section.clause section.clause) {
  padding-left: 0;
  margin-left: 0;
}
.doc :deep(.clause-heading) {
  display: flex;
  align-items: baseline;
  gap: 10px;
}
.doc :deep(.clause-heading .no) {
  position: absolute;
  left: 0;
  width: 56px;
  text-align: right;
  font-weight: inherit;
  font-variant-numeric: tabular-nums;
  color: var(--accent);
  font-size: inherit;
}
.doc :deep(.clause-heading .title) {
  flex: 1;
}
/* 3GPP prints all clause headings at the body size: level 1 is bold over a
   rule, level 2 bold, level 3 bold but with the number in a lighter tone,
   deeper levels plain text so they don't compete with the body. */
.doc :deep(section.clause[data-level="1"] > .clause-heading) {
  font-size: 14px;
  font-weight: 700;
  border-top: 1px solid var(--line);
  padding-top: 10px;
  margin: 20px 0 6px;
}
.doc :deep(section.clause[data-level="2"] > .clause-heading) {
  font-size: 14px;
  font-weight: 700;
  margin: 14px 0 4px;
}
.doc :deep(section.clause[data-level="3"] > .clause-heading) {
  font-size: 14px;
  font-weight: 700;
  margin: 11px 0 3px;
}
.doc :deep(section.clause[data-level="3"] > .clause-heading .no) {
  color: var(--fg);
}
.doc :deep(section.clause[data-level="4"] > .clause-heading),
.doc :deep(section.clause[data-level="5"] > .clause-heading),
.doc :deep(section.clause[data-level="6"] > .clause-heading) {
  font-size: 14px;
  font-weight: 400;
  margin: 9px 0 2px;
}
.doc :deep(section.clause[data-level="4"] > .clause-heading .no),
.doc :deep(section.clause[data-level="5"] > .clause-heading .no),
.doc :deep(section.clause[data-level="6"] > .clause-heading .no) {
  color: var(--fg);
}
.doc :deep(.clause-heading em),
.doc :deep(.clause-heading .title em) {
  font-style: normal;
  font-weight: 600;
}
.doc :deep(section.clause > p) {
  margin: 0 0 0.45em;
}
/* the annex banner */
.doc :deep(section.clause.annex) {
  margin-top: 36px;
  padding-top: 0;
}
.doc :deep(section.clause.annex > .clause-heading) {
  display: block;
  font-size: 14px;
  font-weight: 700;
}
.doc :deep(section.clause.annex > .clause-heading .no) {
  position: static;
  display: block;
  width: auto;
  text-align: left;
  color: var(--accent);
  font-size: 12px;
  letter-spacing: 0.06em;
  text-transform: uppercase;
}
.doc :deep(section.clause.annex > .clause-heading .title) {
  display: block;
  margin-top: 1px;
}

/* ── lists, steps, notes ────────────────────────────────────────────────── */
.doc :deep(.clause-list) {
  margin: 0.1em 0 0.5em;
  padding: 0;
  list-style: none;
}
.doc :deep(.clause-list li) {
  position: relative;
  margin: 0 0 0.12em;
  padding-left: 34px;
}
.doc :deep(.clause-list.bullets li)::before {
  content: "–";
  position: absolute;
  left: 14px;
  color: var(--fg-dim);
}
.doc :deep(.clause-list.steps .step-n) {
  position: absolute;
  left: 8px;
  width: 24px;
  text-align: right;
  font-weight: 600;
  color: var(--accent);
  font-variant-numeric: tabular-nums;
}
.doc :deep(.note) {
  margin: 0.5em 0 0.6em;
  padding: 6px 10px;
  border-left: 3px solid var(--accent);
  border-radius: 0 6px 6px 0;
  background: var(--accent-soft);
  font-size: 13px;
  line-height: 1.4;
}
.doc :deep(.note-label) {
  font-weight: 600;
  letter-spacing: 0.02em;
}
.doc :deep(.clause-defs.terms) {
  display: block;
  margin: 0.2em 0 0.9em;
}
.doc :deep(.clause-defs.terms dt) {
  margin-top: 0.45em;
  font-weight: 700;
}
.doc :deep(.clause-defs.terms dt::after) {
  content: ":";
}
.doc :deep(.clause-defs.terms dd) {
  margin: 0.1em 0 0 0;
}

/* ── figures, tables, code ──────────────────────────────────────────────── */
.doc :deep(figure.spec-figure) {
  margin: 10px 0 12px;
  padding: 10px 10px 6px;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--bg-elev);
  text-align: center;
}
.doc :deep(figure.spec-figure p) {
  margin: 0;
}
.doc :deep(figure.spec-figure img) {
  display: inline-block;
  max-height: 520px;
  width: auto;
  max-width: 100%;
  margin: 0 auto;
  background: #fff;
  border-radius: 4px;
  cursor: zoom-in;
}
.doc :deep(figure.spec-figure img.zoomed) {
  max-height: none;
  max-width: none;
  cursor: zoom-out;
}
.doc :deep(figcaption),
.doc :deep(p.caption) {
  margin-top: 6px;
  font-size: 12px;
  color: var(--fg-dim);
  text-align: center;
}
.doc :deep(p.caption) {
  margin: 4px 0 14px;
}
.doc :deep(.caption-no) {
  font-weight: 600;
  color: var(--fg);
}
.doc :deep(img) {
  max-width: 100%;
  height: auto;
  background: #fff;
  border-radius: 4px;
}
.doc :deep(img.zoomed) {
  max-width: none;
}
/* tables are the bulk of a spec: let them scroll sideways instead of squeezing */
.doc :deep(table) {
  display: block;
  max-width: 100%;
  overflow-x: auto;
  margin: 8px 0 12px;
  border: 1px solid var(--line);
  border-radius: 6px;
  border-collapse: separate;
  border-spacing: 0;
  font-size: 12px;
  font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Helvetica Neue", sans-serif;
  line-height: 1.45;
}
.doc :deep(th),
.doc :deep(td) {
  padding: 4px 8px;
  border-bottom: 1px solid var(--line);
  vertical-align: top;
  text-align: left;
}
.doc :deep(th) {
  background: var(--bg-elev);
  font-weight: 600;
  position: sticky;
  top: 0;
}
.doc :deep(td p) {
  margin: 0;
}
.doc :deep(tr:last-child td) {
  border-bottom: none;
}
.doc :deep(pre) {
  padding: 10px 12px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-elev);
  overflow-x: auto;
  font-size: 12.5px;
}
.doc :deep(code) {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
.doc :deep(a) {
  color: var(--accent);
  text-decoration: none;
}
.doc :deep(a:hover) {
  text-decoration: underline;
}
.doc :deep(hr) {
  border: none;
  border-top: 1px solid var(--line);
  margin: 24px 0;
}
.doc :deep(blockquote) {
  margin: 0.8em 0;
  padding: 0 0 0 12px;
  border-left: 2px solid var(--line);
  color: var(--fg-dim);
}
.doc :deep(.clause-heading.flash),
.doc :deep(.front-heading.flash),
.doc :deep(h1.flash),
.doc :deep(h2.flash),
.doc :deep(h3.flash),
.doc :deep(h4.flash),
.doc :deep(h5.flash),
.doc :deep(h6.flash) {
  animation: flash 1.6s ease-out;
}
@keyframes flash {
  0% {
    background: var(--accent-soft);
  }
  100% {
    background: transparent;
  }
}

/* ── narrow panes ───────────────────────────────────────────────────────── */
/* The reader is a side pane the user resizes: react to its own width, not the window's. */
@container reader (max-width: 560px) {
  .doc :deep(section.clause) {
    padding-left: 44px;
  }
  .doc :deep(.clause-heading .no) {
    width: 36px;
    font-size: 0.85em;
  }
  .doc :deep(.clause-list li) {
    padding-left: 28px;
  }
  .doc :deep(.clause-list.steps .step-n) {
    left: 4px;
    width: 20px;
  }
  .doc :deep(.toc) {
    columns: 1;
  }
  .doc :deep(.titlepage) {
    padding: 28px 24px 22px;
  }
  .spec-reader {
    padding: 16px 14px 48px;
  }
}
@container reader (max-width: 380px) {
  .doc :deep(section.clause) {
    padding-left: 0;
  }
  .doc :deep(.clause-heading) {
    display: block;
  }
  .doc :deep(.clause-heading .no) {
    position: static;
    display: block;
    width: auto;
    text-align: left;
    margin-bottom: 2px;
  }
}
</style>
