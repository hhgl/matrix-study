<script setup lang="ts">
// Renders a 3GPP spec (pandoc HTML) as a readable document and scrolls to a
// clause on demand. pandoc gives every heading an `id` derived from its text,
// so the tree's clause number ("5.2.2") is matched against headings whose text
// starts with that number — no extra mapping file needed. The spec's own
// printed page numbers are shown in the toolbar because a docx has no pages.
import { nextTick, ref, watch } from "vue";
import { specHtml } from "../api";
import { resolveSpecMedia } from "../lib/specMedia";
import { stripDocumentChrome } from "../lib/sanitizeHtml";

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

async function load() {
  if (!props.courseId) return;
  loading.value = true;
  error.value = "";
  html.value = "";
  try {
    // Defence in depth: imports already strip this, but a package produced
    // before that (or by hand) must never restyle the whole app.
    html.value = await resolveSpecMedia(stripDocumentChrome(await specHtml()));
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
  emit("loaded", root.value?.querySelectorAll("h1,h2,h3,h4,h5,h6,p.heading").length ?? 0);
  if (props.anchor) await scrollTo(props.anchor);
}

/** Finds the heading element for a clause number or exact title. */
function headingFor(anchor: string): HTMLElement | null {
  const doc = root.value;
  if (!doc) return null;
  const wanted = anchor.trim();
  if (!wanted) return null;
  const headings = Array.from(
    doc.querySelectorAll<HTMLElement>("h1,h2,h3,h4,h5,h6,p.heading"),
  );
  const norm = (s: string) => s.replace(/\s+/g, " ").trim();
  const text = (el: HTMLElement) => norm(el.textContent ?? "");
  // 1. clause number prefix: "5.2.2" matches "5.2.2 System information…"
  const byPrefix = headings.find((h) => {
    const t = text(h);
    return t === wanted || t.startsWith(`${wanted} `) || t.startsWith(wanted);
  });
  if (byPrefix) return byPrefix;
  // 2. exact title (Annex / 前言 sections)
  const lower = wanted.toLowerCase();
  return headings.find((h) => text(h).toLowerCase() === lower) ?? null;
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

watch(() => props.courseId, load, { immediate: true });
watch(
  () => props.anchor,
  (anchor) => {
    if (anchor) void scrollTo(anchor);
  },
);

defineExpose({ load, scrollTo, headingFor });
</script>

<template>
  <div ref="root" class="spec-reader" data-role="spec-reader">
    <p v-if="loading" class="state" data-role="spec-loading">正在打开规范…</p>
    <p v-else-if="error" class="state error" data-role="spec-error">{{ error }}</p>
    <!-- eslint-disable-next-line vue/no-v-html -- the HTML is produced locally by pandoc from the spec docx -->
    <article v-else class="doc" data-role="spec-doc" v-html="html" />
  </div>
</template>

<style scoped>
.spec-reader {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 0 16px 32px;
  background: var(--panel);
  color: var(--fg);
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
  max-width: 880px;
  margin: 0 auto;
  font-size: 14px;
  line-height: 1.6;
}
/* Word's drawings are rendered at their pixel size (a state machine is
   ~1600 px wide): keep them inside the column and let them be enlarged. */
.doc :deep(img) {
  display: block;
  max-width: 100%;
  height: auto;
  margin: 12px auto;
  background: #fff;
  border-radius: 4px;
  cursor: zoom-in;
}
.doc :deep(img.zoomed) {
  max-width: none;
  cursor: zoom-out;
}
.doc :deep(h1),
.doc :deep(h2),
.doc :deep(h3),
.doc :deep(h4),
.doc :deep(h5),
.doc :deep(h6) {
  margin: 1.4em 0 0.5em;
  font-weight: 600;
  line-height: 1.3;
  scroll-margin-top: 12px;
}
.doc :deep(h1) {
  font-size: 20px;
  border-bottom: 1px solid var(--line);
  padding-bottom: 4px;
}
.doc :deep(h2) {
  font-size: 17px;
}
.doc :deep(h3) {
  font-size: 15px;
}
.doc :deep(h4),
.doc :deep(h5),
.doc :deep(h6) {
  font-size: 14px;
}
.doc :deep(p.heading) {
  margin: 1.4em 0 0.5em;
  font-size: 17px;
  font-weight: 600;
  scroll-margin-top: 12px;
}
.doc :deep(h1.flash),
.doc :deep(h2.flash),
.doc :deep(h3.flash),
.doc :deep(h4.flash),
.doc :deep(h5.flash),
.doc :deep(h6.flash),
.doc :deep(p.heading.flash) {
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
/* tables are the bulk of a spec; let them scroll sideways instead of squeezing */
.doc :deep(table) {
  display: block;
  max-width: 100%;
  overflow-x: auto;
  margin: 10px 0 16px;
  border-collapse: collapse;
  font-size: 12.5px;
}
.doc :deep(th),
.doc :deep(td) {
  padding: 4px 8px;
  border: 1px solid var(--line);
  vertical-align: top;
  text-align: left;
}
.doc :deep(th) {
  background: var(--bg-elev);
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
.doc :deep(img) {
  max-width: 100%;
}
.doc :deep(a) {
  color: var(--accent);
}
/* the table of contents pandoc copied over is a long run of "Title page" lines */
.doc :deep(h1#contents) + p,
.doc :deep(h1#contents) ~ p:not(.heading) {
  /* leave it; it is a useful jump list */
}
</style>
