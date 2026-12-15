<script setup lang="ts">
// Margin note for the 划词 annotation. Collapsible parts — 原文 / 翻译 /
// AI 理解 / 精读 / 我的批注 — collapsed by default so the card stays small.
// 精读 (close reading) only appears for a paper sentence once it was asked
// for: it takes the sentence apart and explains how to write like it.
import { computed, reactive, ref, watch } from "vue";
import type { CloseReading } from "../api";

const props = withDefaults(
  defineProps<{
    status: "idle" | "loading" | "ready" | "error";
    translation: string;
    explanation: string;
    text?: string;
    pinned?: boolean;
    note?: string;
    /** 精读 state; `idle` hides the section entirely. */
    readingStatus?: "idle" | "loading" | "ready" | "error";
    closeReading?: CloseReading | null;
    readingError?: string;
    /** Fold to open when the card is asked for from the selection bar. */
    reveal?: Fold | null;
  }>(),
  {
    pinned: false,
    note: "",
    text: "",
    readingStatus: "idle",
    closeReading: null,
    readingError: "",
    reveal: null,
  },
);

const emit = defineEmits<{
  (e: "close"): void;
  (e: "pin"): void;
  (e: "unpin"): void;
  (e: "save", payload: { note: string }): void;
  (e: "retryReading"): void;
}>();

type Fold = "original" | "translation" | "understanding" | "reading" | "readingWords" | "readingTranslation" | "writing" | "note";

const open = reactive({
  original: false,
  // 翻译 is what the reader picked the sentence to see: it starts open.
  translation: true,
  understanding: false,
  // 结构拆解 and 写法学习 are what the reader asked for, so they start open.
  reading: true,
  readingWords: false,
  readingTranslation: false,
  writing: true,
  note: false,
});

// 翻译 / 解释 on the selection bar mean "show me this in the card": the card
// opens on that fold. Immediate, because the card is mounted already open.
watch(
  () => props.reveal,
  (fold) => {
    if (fold) open[fold] = true;
  },
  { immediate: true },
);

const reading = computed(() => props.closeReading);
// The 精读 section exists as soon as a reading was requested.
const hasReading = computed(() => props.readingStatus !== "idle" || !!props.closeReading);

// A new sentence resets the folds that the previous reading left open.
watch(
  () => props.text,
  () => {
    open.reading = true;
    open.readingWords = false;
    open.readingTranslation = false;
    open.writing = true;
  },
);

const noteDraft = ref(props.note);
const saved = ref(false);
watch(
  () => props.note,
  (value) => (noteDraft.value = value),
);
const dirty = computed(() => noteDraft.value.trim() !== (props.note ?? "").trim());

function toggle(part: keyof typeof open) {
  open[part] = !open[part];
}

function save() {
  if (!dirty.value) return;
  emit("save", { note: noteDraft.value.trim() });
  saved.value = true;
  window.setTimeout(() => (saved.value = false), 1200);
}

function preview(value: string | undefined, limit = 34) {
  const text = (value ?? "").replace(/\s+/g, " ").trim();
  if (!text) return "（空）";
  return text.length > limit ? `${text.slice(0, limit)}…` : text;
}

const copied = ref(false);

function togglePin() {
  if (props.pinned) emit("unpin");
  else emit("pin");
}

async function copy() {
  const text = [props.translation, props.explanation].filter(Boolean).join("\n\n");
  if (!text) return;
  try {
    await navigator.clipboard.writeText(text);
    copied.value = true;
    window.setTimeout(() => (copied.value = false), 1200);
  } catch {
    /* clipboard unavailable in some webviews */
  }
}
</script>

<template>
  <aside class="margin-note" data-role="margin-note">
    <header>
      <span class="tag">{{ status === "loading" ? "标注中…" : status === "error" ? "标注失败" : "划词批注" }}</span>
      <span class="actions">
        <button
          type="button"
          class="pin"
          :class="{ on: pinned }"
          data-action="pin-note"
          :aria-pressed="pinned ? 'true' : 'false'"
          @pointerdown.stop
          @mousedown.prevent
          @click.stop="togglePin"
        >{{ pinned ? "已钉住" : "钉住" }}</button>
        <button
          type="button"
          class="close"
          data-action="close-note"
          @pointerdown.stop
          @mousedown.prevent
          @click.stop="emit('close')"
        >✕</button>
      </span>
    </header>

    <section class="fold" :class="{ open: open.original }" data-role="fold-original">
      <button type="button" class="fold-head" data-action="toggle-original" @mousedown.prevent @click="toggle('original')">
        <span class="chev">▸</span><span class="name">原文</span><span class="hint">{{ preview(text) }}</span>
      </button>
      <p v-if="open.original" class="body original" data-role="original-text">{{ text }}</p>
    </section>

    <section class="fold" :class="{ open: open.translation }" data-role="fold-translation">
      <button type="button" class="fold-head" data-action="toggle-translation" @mousedown.prevent @click="toggle('translation')">
        <span class="chev">▸</span><span class="name">翻译</span>
        <span class="hint">{{ status === "loading" ? "生成中…" : status === "error" ? "生成失败" : preview(translation) }}</span>
      </button>
      <div v-if="open.translation" class="body">
        <p v-if="status === 'loading'" class="state" data-role="annotation-loading">正在生成译文…</p>
        <p v-else-if="status === 'error'" class="state error" data-role="annotation-error">
          {{ translation || "标注失败" }}
        </p>
        <p v-else class="translation" data-role="annotation-translation">{{ translation }}</p>
      </div>
    </section>

    <section class="fold" :class="{ open: open.understanding }" data-role="fold-understanding">
      <button type="button" class="fold-head" data-action="toggle-understanding" @mousedown.prevent @click="toggle('understanding')">
        <span class="chev">▸</span><span class="name">AI 理解</span>
        <span class="hint">{{ status === "loading" ? "生成中…" : status === "error" ? "生成失败" : preview(explanation) }}</span>
      </button>
      <div v-if="open.understanding" class="body">
        <p v-if="status === 'loading'" class="state" data-role="annotation-loading">正在生成解释…</p>
        <p v-else-if="status === 'error'" class="state error" data-role="annotation-error">
          {{ explanation || translation || "标注失败" }}
        </p>
        <template v-else>
          <p v-if="explanation" class="explanation" data-role="annotation-explanation">{{ explanation }}</p>
          <button type="button" class="copy" data-action="copy-annotation" @mousedown.prevent @click="copy">
            {{ copied ? "已复制" : "复制译文与解释" }}
          </button>
        </template>
      </div>
    </section>

    <template v-if="hasReading">
      <section class="fold" :class="{ open: open.reading }" data-role="fold-reading">
        <button type="button" class="fold-head" data-action="toggle-reading" @mousedown.prevent @click="toggle('reading')">
          <span class="chev">▸</span><span class="name">精读 · 结构拆解</span>
          <span class="hint">{{
            readingStatus === "loading"
              ? "拆解中…"
              : readingStatus === "error"
                ? "拆解失败"
                : preview(reading?.structure?.[0])
          }}</span>
        </button>
        <div v-if="open.reading" class="body">
          <p v-if="readingStatus === 'loading'" class="state" data-role="reading-loading">正在拆解句子结构…</p>
          <p v-else-if="readingStatus === 'error' && !reading" class="state error" data-role="reading-error">
            {{ readingError || "精读失败" }}
            <button type="button" class="copy" data-action="retry-reading" @mousedown.prevent @click="emit('retryReading')">重试</button>
          </p>
          <ol v-else class="steps" data-role="reading-steps">
            <li v-for="(step, i) in reading?.structure ?? []" :key="i" class="step" data-role="reading-step">{{ step }}</li>
          </ol>
        </div>
      </section>

      <section class="fold" :class="{ open: open.readingWords }" data-role="fold-reading-words">
        <button type="button" class="fold-head" data-action="toggle-reading-words" @mousedown.prevent @click="toggle('readingWords')">
          <span class="chev">▸</span><span class="name">难点</span>
          <span class="hint">{{ readingStatus === "loading" ? "生成中…" : reading?.words?.length ? `${reading.words.length} 个词` : "（无）" }}</span>
        </button>
        <ul v-if="open.readingWords && reading?.words?.length" class="words" data-role="reading-words">
          <li v-for="word in reading.words" :key="word.w" class="word" data-role="reading-word">
            <strong>{{ word.w }}</strong><span v-if="word.pos" class="pos">{{ word.pos }}</span>
            <span class="meaning">{{ word.meaning }}</span>
          </li>
        </ul>
      </section>

      <section class="fold" :class="{ open: open.readingTranslation }" data-role="fold-reading-translation">
        <button type="button" class="fold-head" data-action="toggle-reading-translation" @mousedown.prevent @click="toggle('readingTranslation')">
          <span class="chev">▸</span><span class="name">精读 · 译文</span>
          <span class="hint">{{ readingStatus === "loading" ? "生成中…" : preview(reading?.translation) }}</span>
        </button>
        <p v-if="open.readingTranslation && reading?.translation" class="body translation" data-role="reading-translation">{{ reading.translation }}</p>
      </section>

      <section class="fold" :class="{ open: open.writing }" data-role="fold-writing">
        <button type="button" class="fold-head" data-action="toggle-writing" @mousedown.prevent @click="toggle('writing')">
          <span class="chev">▸</span><span class="name">写法学习</span>
          <span class="hint">{{ readingStatus === "loading" ? "生成中…" : preview(reading?.writing?.pattern) }}</span>
        </button>
        <div v-if="open.writing && reading?.writing" class="body writing" data-role="reading-writing">
          <p v-if="reading.writing.technique" class="explanation"><span class="k">手法</span>{{ reading.writing.technique }}</p>
          <p v-if="reading.writing.pattern" class="pattern"><span class="k">句型</span><code>{{ reading.writing.pattern }}</code></p>
          <p v-if="reading.writing.rewrite" class="rewrite"><span class="k">仿写</span>{{ reading.writing.rewrite }}</p>
          <p v-if="reading.writing.tip" class="explanation"><span class="k">何时用</span>{{ reading.writing.tip }}</p>
        </div>
      </section>
    </template>

    <section class="fold" :class="{ open: open.note }" data-role="fold-note">
      <button type="button" class="fold-head" data-action="toggle-note" @mousedown.prevent @click="toggle('note')">
        <span class="chev">▸</span><span class="name">我的批注</span><span class="hint">{{ preview(noteDraft) }}</span>
      </button>
      <textarea
        v-if="open.note"
        v-model="noteDraft"
        data-role="personal-note"
        rows="3"
        placeholder="写下你自己的理解、疑问或联想…"
        @keydown.ctrl.enter.prevent="save"
        @keydown.meta.enter.prevent="save"
      />
    </section>

    <footer>
      <button
        type="button"
        class="save-note"
        data-action="save-note"
        :disabled="!dirty"
        @mousedown.prevent
        @click="save"
      >{{ saved ? "已保存" : "保存" }}</button>
      <span v-if="saved" class="saved" data-role="note-saved">已保存</span>
    </footer>
  </aside>
</template>

<style scoped>
.margin-note {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 70vh;
  overflow-y: auto;
  padding: 8px 10px;
  border-radius: 6px;
  border: 1px solid var(--accent);
  border-left: 3px solid var(--accent);
  background: var(--bg-elev);
  box-shadow: 0 8px 22px rgba(0, 0, 0, 0.45);
  color: var(--fg);
  font-size: 12.5px;
  line-height: 1.6;
}
header {
  position: sticky;
  top: -8px;
  z-index: 2;
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin: -8px -10px 0;
  padding: 8px 10px 4px;
  background: var(--bg-elev);
  border-bottom: 1px solid var(--line);
}
.tag {
  font-size: 11px;
  letter-spacing: 0.04em;
  color: var(--accent);
}
.close {
  background: transparent;
  border: none;
  color: var(--fg-dim);
  cursor: pointer;
  font-size: 12px;
}
.pin {
  margin-right: 6px;
  padding: 1px 6px;
  font-size: 11px;
  border-radius: 4px;
  border: 1px solid var(--line);
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.pin.on {
  border-color: var(--accent);
  color: var(--accent);
  background: var(--accent-soft);
}
.fold {
  border-top: 1px solid var(--line);
}
.fold-head {
  width: 100%;
  display: flex;
  align-items: baseline;
  gap: 6px;
  padding: 5px 0;
  background: transparent;
  border: none;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.chev {
  color: var(--fg-dim);
  font-size: 10px;
  transform: rotate(0deg);
  transition: transform 0.12s ease;
}
.fold.open .chev {
  transform: rotate(90deg);
}
.name {
  font-size: 11px;
  font-weight: 600;
  color: var(--fg);
  white-space: nowrap;
}
.hint {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--fg-dim);
  font-size: 11px;
}
.body {
  margin: 0 0 6px;
  white-space: pre-wrap;
}
.original {
  color: var(--fg);
  border-left: 2px solid var(--line);
  padding-left: 8px;
}
.translation {
  margin: 0 0 4px;
  color: var(--fg);
}
.explanation {
  margin: 0 0 4px;
  color: var(--fg-dim);
}
.state {
  margin: 0 0 6px;
  color: var(--fg-dim);
}
.state.error {
  color: var(--danger);
}
.steps {
  margin: 0 0 6px;
  padding-left: 18px;
}
.step {
  margin: 0 0 2px;
  color: var(--fg);
  font-size: 12px;
  line-height: 1.5;
}
.words {
  margin: 0 0 6px;
  padding: 0;
  list-style: none;
}
.word {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 6px;
  margin: 0 0 3px;
  font-size: 12px;
}
.word strong {
  color: var(--accent);
}
.pos {
  color: var(--fg-dim);
  font-size: 11px;
}
.meaning {
  color: var(--fg);
}
.writing p {
  margin: 0 0 5px;
  font-size: 12px;
  line-height: 1.5;
}
.writing .k {
  display: inline-block;
  min-width: 3.5em;
  color: var(--fg-dim);
  font-size: 11px;
}
.writing .pattern code {
  color: var(--accent);
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 12px;
}
.writing .rewrite {
  color: var(--fg);
  border-left: 2px solid var(--accent);
  padding-left: 8px;
}
.copy {
  background: transparent;
  border: 1px solid var(--line);
  border-radius: 4px;
  color: var(--fg-dim);
  font-size: 11px;
  padding: 1px 6px;
  cursor: pointer;
}
textarea {
  width: 100%;
  margin-bottom: 6px;
  resize: vertical;
  min-height: 44px;
  padding: 6px 8px;
  border-radius: 5px;
  border: 1px solid var(--line);
  background: var(--bg);
  color: var(--fg);
  font: inherit;
  line-height: 1.5;
}
textarea:focus {
  outline: none;
  border-color: var(--accent);
}
footer {
  display: flex;
  align-items: center;
  gap: 8px;
  border-top: 1px solid var(--line);
  padding-top: 6px;
}
.save-note {
  padding: 2px 10px;
  font-size: 11px;
  border-radius: 4px;
  border: 1px solid var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
  cursor: pointer;
}
.save-note:disabled {
  opacity: 0.45;
  cursor: default;
  border-color: var(--line);
  color: var(--fg-dim);
  background: transparent;
}
.saved {
  font-size: 11px;
  color: var(--accent);
}
</style>
