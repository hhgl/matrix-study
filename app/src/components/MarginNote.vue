<script setup lang="ts">
// Margin note for the 划词 annotation, the way Word shows a comment in the
// margin. Collapsible parts — 原文 / 翻译 / AI 理解 / 提问 / 我的批注 —
// collapsed by default so the card stays small (翻译 starts open). 精读 (the
// grammar / terminology study of the sentence) is not here: it has its own
// tab, ReadingPanel.
import { computed, reactive, ref, watch } from "vue";
import type { HighlightColor } from "../lib/highlightColors";
import HighlightColorPicker from "./HighlightColorPicker.vue";
import { renderMathText } from "../lib/renderMarkdown";

const props = withDefaults(
  defineProps<{
    status: "idle" | "loading" | "ready" | "error";
    translation: string;
    explanation: string;
    text?: string;
    pinned?: boolean;
    note?: string;
    /** What the reader asked about this passage (空 = 没问过). */
    question?: string;
    /** The AI's answer to it, filed on the highlight (may be partial while answering). */
    answer?: string;
    /** The answer is still streaming. */
    answering?: boolean;
    /** The colour the passage is filed under; null for a passage not filed yet. */
    color?: HighlightColor | null;
  }>(),
  {
    pinned: false,
    note: "",
    text: "",
    question: "",
    answer: "",
    answering: false,
    color: null,
  },
);

const emit = defineEmits<{
  (e: "close"): void;
  (e: "pin"): void;
  (e: "unpin"): void;
  (e: "save", payload: { note: string }): void;
  (e: "color", color: HighlightColor): void;
}>();

const open = reactive({
  original: false,
  // 翻译 is what the reader picked the sentence to see: it starts open.
  translation: true,
  understanding: false,
  qa: false,
  note: false,
});

/** A card with a question opens on it: that is what the reader came back for. */
const hasQuestion = computed(() => props.question.trim().length > 0);
watch(
  () => props.question,
  (value) => {
    if (value.trim()) open.qa = true;
  },
  { immediate: true },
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

    <div v-if="color" class="card-colors" data-role="margin-colors">
      <span class="colors-label">颜色</span>
      <HighlightColorPicker :color="color" label="批注颜色" size="sm" @pick="emit('color', $event)" />
    </div>

    <section class="fold" :class="{ open: open.original }" data-role="fold-original">
      <button type="button" class="fold-head" data-action="toggle-original" @mousedown.prevent @click="toggle('original')">
        <span class="chev">▸</span><span class="name">原文</span><span class="hint">{{ preview(text) }}</span>
      </button>
      <p v-if="open.original" class="body original" data-role="original-text" v-html="renderMathText(text)" />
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
        <p v-else class="translation" data-role="annotation-translation" v-html="renderMathText(translation)" />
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
          <p v-if="explanation" class="explanation" data-role="annotation-explanation" v-html="renderMathText(explanation)" />
          <button type="button" class="copy" data-action="copy-annotation" @mousedown.prevent @click="copy">
            {{ copied ? "已复制" : "复制译文与解释" }}
          </button>
        </template>
      </div>
    </section>

    <section v-if="hasQuestion" class="fold" :class="{ open: open.qa }" data-role="fold-qa">
      <button type="button" class="fold-head" data-action="toggle-qa" @mousedown.prevent @click="toggle('qa')">
        <span class="chev">▸</span><span class="name">提问</span><span class="hint">{{ preview(question) }}</span>
      </button>
      <div v-if="open.qa" class="body">
        <p class="qa-question" data-role="annotation-question" v-html="renderMathText(question)" />
        <p v-if="answering" class="state" data-role="annotation-answering">AI 正在回答…</p>
        <p v-if="answer" class="qa-answer" data-role="annotation-answer" v-html="renderMathText(answer)" />
        <p v-else-if="!answering" class="state" data-role="annotation-no-answer">回答还没有记在这条批注上</p>
      </div>
    </section>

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
.card-colors {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 2px 0 4px;
  border-bottom: 1px solid var(--line);
}
.colors-label {
  font-size: 11px;
  color: var(--fg-dim);
}
.qa-question {
  margin: 0 0 4px;
  font-weight: 600;
  white-space: pre-wrap;
}
.qa-answer {
  margin: 0;
  white-space: pre-wrap;
}
</style>
