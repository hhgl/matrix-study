<script setup lang="ts">
// Margin note for the 划词 annotation: translation + a short explanation, with
// the leader line drawn by PdfViewer so the note can float in the blank margin.
import { computed, ref, watch } from "vue";

const props = withDefaults(
  defineProps<{
    status: "idle" | "loading" | "ready" | "error";
    translation: string;
    explanation: string;
    pinned?: boolean;
    note?: string;
  }>(),
  { pinned: false, note: "" },
);

const emit = defineEmits<{
  (e: "close"): void;
  (e: "pin"): void;
  (e: "unpin"): void;
  (e: "note", note: string): void;
}>();

const noteDraft = ref(props.note);
const noteSaved = ref(false);
const noteDirty = computed(() => noteDraft.value.trim() !== (props.note ?? "").trim());
watch(
  () => props.note,
  (value) => {
    noteDraft.value = value;
  },
);

function saveNote() {
  const note = noteDraft.value.trim();
  if (note === (props.note ?? "").trim()) return;
  emit("note", note);
  noteSaved.value = true;
  window.setTimeout(() => (noteSaved.value = false), 1200);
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
      <span class="tag">{{ status === "loading" ? "标注中…" : status === "error" ? "标注失败" : "划词标注" }}</span>
      <span class="actions">
        <button
          type="button"
          class="pin"
          :class="{ on: pinned }"
          data-action="pin-note"
          :aria-pressed="pinned ? 'true' : 'false'"
          @mousedown.prevent
          @click="togglePin"
        >{{ pinned ? "已钉住" : "钉住" }}</button>
        <button type="button" class="close" data-action="close-note" @mousedown.prevent @click="emit('close')">✕</button>
      </span>
    </header>

    <p v-if="status === 'loading'" class="state" data-role="annotation-loading">正在生成译文与解释…</p>
    <p v-else-if="status === 'error'" class="state error" data-role="annotation-error">
      {{ translation || "标注失败" }}
    </p>
    <template v-else-if="status === 'ready'">
      <section class="part">
        <h4>译文</h4>
        <p class="translation" data-role="annotation-translation">{{ translation }}</p>
      </section>
      <section v-if="explanation" class="part">
        <h4>解释</h4>
        <p class="explanation" data-role="annotation-explanation">{{ explanation }}</p>
      </section>
      <button type="button" class="copy" data-action="copy-annotation" @mousedown.prevent @click="copy">
        {{ copied ? "已复制" : "复制" }}
      </button>
    </template>
    <section class="personal" data-role="personal-note-block">
      <div class="personal-head">
        <label class="label" for="personal-note">我的理解</label>
        <button
          type="button"
          class="save-note"
          data-action="save-note"
          :disabled="!noteDirty"
          @click="saveNote"
        >{{ noteSaved ? "已保存" : "保存笔记" }}</button>
      </div>
      <textarea
        id="personal-note"
        v-model="noteDraft"
        data-role="personal-note"
        rows="3"
        placeholder="写下你自己的理解、疑问或联想…"
        @keydown.ctrl.enter.prevent="saveNote"
        @keydown.meta.enter.prevent="saveNote"
      />
      <span v-if="noteSaved" class="saved" data-role="note-saved">已保存</span>
    </section>
  </aside>
</template>

<style scoped>
.personal {
  display: flex;
  flex-direction: column;
  gap: 4px;
  border-top: 1px solid var(--line);
  padding-top: 6px;
}
.personal-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.save-note {
  padding: 2px 8px;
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
.personal .label {
  font-size: 11px;
  font-weight: 600;
  color: var(--fg-dim);
}
.personal textarea {
  width: 100%;
  resize: vertical;
  min-height: 48px;
  padding: 6px 8px;
  border-radius: 5px;
  border: 1px solid var(--line);
  background: var(--bg);
  color: var(--fg);
  font: inherit;
  line-height: 1.5;
}
.personal textarea:focus {
  outline: none;
  border-color: var(--accent);
}
.saved {
  align-self: flex-end;
  font-size: 11px;
  color: var(--accent);
}
.margin-note {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 60vh;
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
  display: flex;
  align-items: center;
  justify-content: space-between;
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
.part h4 {
  margin: 0 0 2px;
  font-size: 11px;
  font-weight: 600;
  color: var(--fg-dim);
}
.part p {
  margin: 0;
  white-space: pre-wrap;
}
.translation {
  color: var(--fg);
}
.explanation {
  color: var(--fg-dim);
}
.state {
  margin: 0;
  color: var(--fg-dim);
}
.state.error {
  color: var(--danger);
}
.copy {
  align-self: flex-start;
  background: transparent;
  border: 1px solid var(--line);
  border-radius: 4px;
  color: var(--fg-dim);
  font-size: 11px;
  padding: 1px 6px;
  cursor: pointer;
}
</style>
