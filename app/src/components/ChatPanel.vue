<script setup lang="ts">
// Bottom chat panel. Sends questions to the LLM with an auto-attached ±2-minute
// transcript window (managed by the chat store) and streams the assistant reply
// into a bubble. The store is connected to backend events on mount.

import { ref, computed, onMounted, onUnmounted, nextTick, watch } from "vue";
import { useChatStore } from "../stores/chat";
import { useIndexStore } from "../stores/index";
import { renderMarkdown, renderMathText, hideImageMarkers } from "../lib/renderMarkdown";
import { saveGeneratedImage } from "../api";
import { splitFollowups } from "../lib/followupQuestions";
import { formatClock } from "../lib/formatClock";
import { saveChatNote } from "../api";
import type { Citation } from "../api";
import { pasteImagesInto } from "../lib/imagePaste";

const chat = useChatStore();
const indexStore = useIndexStore();
// Cited passages are jumped to by the parent (it owns video/PDF loading).
const props = defineProps<{
  fullscreen?: boolean;
  canInsertNote?: boolean;
  paper?: boolean;
  spec?: boolean;
  courseId?: string;
  courseTitle?: string;
}>();
defineEmits<{
  (e: "jump", citation: Citation): void;
  (e: "toggle-fullscreen"): void;
  (e: "insert-note", question: string, answer: string, citations: Citation[], truncated: boolean): void;
}>();

// Composer text lives in the store so other panes can prefill a question
// (e.g. "追问" on a derivation card); the input below is just a binding.
const draft = computed({
  get: () => chat.draft,
  set: (value: string) => {
    chat.draft = value;
  },
});
const listRef = ref<HTMLElement | null>(null);
const inputRef = ref<HTMLTextAreaElement | null>(null);
/** Enlarged composer (a taller textarea for long multi-line questions). */
const inputExpanded = ref(false);

// Prefilled questions (from a derivation card) should land ready to type in.
watch(
  () => chat.draft,
  async (value) => {
    if (!value) return;
    await nextTick();
    inputRef.value?.focus();
  },
);

onMounted(() => {
  void chat.connect();
  void chat.restore();
});

// Guided stage of the paper close-reading, derived from the stage triggers
// the user typed (mirrors the backend's paper_stage_from_messages).
const paperStage = computed(() => {
  if (!props.paper) return 0;
  let stage = 1;
  for (const m of chat.messages) {
    if (m.role !== "user") continue;
    if (m.text.includes("进入阶段三") || m.text.includes("继续阶段三")) stage = 3;
    else if (m.text.includes("进入阶段二") || m.text.includes("继续阶段二")) stage = 2;
  }
  return stage;
});

// Follow-up questions suggested by the model: shown as chips under the
// latest answer only (the block is stripped from every bubble body).
const followups = computed(() => {
  if (chat.streaming) return [];
  const msgs = chat.messages;
  const last = msgs[msgs.length - 1];
  if (!last || last.role !== "assistant") return [];
  return splitFollowups(last.text).questions;
});

function displayText(m: { role: string; text: string }): string {
  if (m.role !== "assistant") return m.text;
  return splitFollowups(m.text).body;
}

function askFollowup(q: string) {
  if (chat.streaming) return;
  void chat.send(q);
}

// Saving an assistant answer as a note: it lands in the per-course notebook
// (「论文导读 · …」 / 「课程问答 · …」) managed by paper_notebooks, next to the
// research notes. Re-saving the same message is a no-op (backend dedupes by
// message id); the button flips to a disabled 「已保存到笔记」 locally.
const savedNoteIds = ref<string[]>([]);
const saveNoteError = ref<{ id: string; message: string } | null>(null);
const notebookId = computed(() => (props.courseId ? `chat-${props.courseId}` : ""));
const notebookTitle = computed(() => {
  if (!props.courseTitle) return "";
  const prefix = props.paper ? "论文导读" : props.spec ? "规范阅读" : "课程问答";
  return `${prefix} · ${props.courseTitle}`;
});
function noteMessageId(i: number): string {
  return `${chat.sessionId ?? "local"}-${i}`;
}
function isNoteSaved(i: number): boolean {
  return savedNoteIds.value.includes(noteMessageId(i));
}
async function saveAsNote(i: number) {
  const message = chat.messages[i];
  if (!message || !notebookId.value || !notebookTitle.value) return;
  const question = chat.messages[i - 1]?.role === "user" ? chat.messages[i - 1].text : "";
  const title = question.trim().slice(0, 60) || props.courseTitle || "笔记";
  saveNoteError.value = null;
  try {
    await saveChatNote({
      notebookId: notebookId.value,
      notebookTitle: notebookTitle.value,
      messageId: noteMessageId(i),
      title,
      text: displayText(message),
    });
    savedNoteIds.value.push(noteMessageId(i));
  } catch (err) {
    saveNoteError.value = { id: noteMessageId(i), message: String(err) };
  }
}

// Color of bold text in assistant answers, user-configurable (persisted).
// A CSS custom property on the panel root keeps the choice out of JS-heavy
// rendering; KaTeX, tables and citations inherit nothing from it.
const STRONG_COLOR_KEY = "matrixstudy.md-strong-color";
const strongColor = ref(localStorage.getItem(STRONG_COLOR_KEY) ?? "#1a6fd4");
function onStrongColor(e: Event) {
  strongColor.value = (e.target as HTMLInputElement).value;
  localStorage.setItem(STRONG_COLOR_KEY, strongColor.value);
}

const canSend = computed(
  () => draft.value.trim().length > 0 && !chat.streaming,
);

async function send() {
  const text = draft.value;
  if (!text.trim() || chat.streaming) return;
  draft.value = "";
  await chat.send(text);
}

// Memoized per-message: markdown -> HTML. Re-derives whenever the underlying
// text changes (so streaming chunks re-render progressively).
const mdCache = new WeakMap<object, { text: string; html: string }>();
function htmlFor(text: string, key: object): string {
  const cached = mdCache.get(key);
  if (cached && cached.text === text) return cached.html;
  const html = renderMarkdown(hideImageMarkers(text));
  mdCache.set(key, { text, html });
  return html;
}

/// A pasted screenshot attaches to the next message like a PDF box-select
/// capture; text pastes keep their native behaviour.
async function onInputPaste(event: ClipboardEvent): Promise<void> {
  await pasteImagesInto(event, (image) => chat.addPendingImage(image));
}

function onKeydown(e: KeyboardEvent) {
  // Enter sends; Shift/Ctrl/Cmd+Enter inserts a newline (handled natively).
  if (e.key === "Enter" && !e.shiftKey && !e.metaKey && !e.ctrlKey) {
    e.preventDefault();
    void send();
  }
}

// ── Generated-image lightbox ──────────────────────────────────────────────
// Generated images render small in the bubble; clicking opens the original
// full size, with a save action that shells to the native save dialog.
// The asset URL percent-encodes the absolute path, so decoding it recovers
// the local file for the backend command.
const lightbox = ref<{ src: string; path: string } | null>(null);
const savingImage = ref(false);
const imageTip = ref("");

function onMdClick(e: MouseEvent) {
  const target = e.target as HTMLElement;
  if (target.tagName !== "IMG") return;
  const src = target.getAttribute("src") ?? "";
  const prefix = "asset://localhost/";
  if (!src.startsWith(prefix)) return;
  try {
    lightbox.value = { src, path: decodeURIComponent(src.slice(prefix.length)) };
    imageTip.value = "";
  } catch {
    // Malformed percent-encoding: ignore the click rather than crash.
  }
}

/** In-session attachments carry base64; restored ones carry a path/asset URL. */
function sentImageSrc(img: { mediaType: string; dataBase64?: string; assetUrl?: string }): string {
  if (img.dataBase64) return `data:${img.mediaType};base64,${img.dataBase64}`;
  return img.assetUrl ?? "";
}

/** Compact "12.3k" style number for the budget chip. */
function formatTokens(n: number): string {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10000 ? 0 : 1)}k` : String(n);
}

function openSentImage(img: { dataBase64?: string; path?: string; assetUrl?: string }) {
  if (!img.path) return; // in-session base64 thumbnails stay static
  lightbox.value = {
    src: img.assetUrl ?? `asset://localhost/${img.path}`,
    path: img.path,
  };
  imageTip.value = "";
}

function closeLightbox() {
  lightbox.value = null;
  imageTip.value = "";
}

async function saveOriginal() {
  if (!lightbox.value || savingImage.value) return;
  savingImage.value = true;
  imageTip.value = "";
  try {
    const dest = await saveGeneratedImage(lightbox.value.path);
    imageTip.value = `已保存：${dest}`;
  } catch (err) {
    const msg = String(err);
    imageTip.value = msg.includes("已取消") ? "已取消保存" : `保存失败：${msg}`;
  } finally {
    savingImage.value = false;
  }
}

function onWindowKeydown(e: KeyboardEvent) {
  if (e.key === "Escape" && lightbox.value) closeLightbox();
}
onMounted(() => window.addEventListener("keydown", onWindowKeydown));
onUnmounted(() => window.removeEventListener("keydown", onWindowKeydown));

// Keep the latest message in view as chunks stream in.
watch(
  () => chat.messages.map((m) => m.text).join("|"),
  async () => {
    await nextTick();
    if (listRef.value) listRef.value.scrollTop = listRef.value.scrollHeight;
  },
);

// The follow-up chips are inserted only after streaming ends, so the stream
// watcher above has already pinned the scroll; watch them separately or the
// container leaves them clipped below the fold.
watch(followups, async () => {
  if (!followups.value.length) return;
  await nextTick();
  if (listRef.value) listRef.value.scrollTop = listRef.value.scrollHeight;
});
</script>

<template>
  <div class="chat-panel" :style="{ '--md-strong-color': strongColor }">
    <div class="chat-head">
      <span class="chat-title">{{ props.paper ? "论文导读" : props.spec ? "规范问答" : "课程问答" }}</span>
      <span
        v-if="paperStage"
        class="stage-chip"
        :data-stage="paperStage"
        data-role="paper-stage"
      >阶段{{ paperStage }}</span>
      <span
        v-if="chat.budget"
        class="budget-chip"
        data-role="budget"
        :data-near="chat.budget.used > chat.budget.inputCap * 0.8"
        :title="`本次请求约 ${chat.budget.used} tokens（上限 ${chat.budget.inputCap}，回答上限 ${chat.budget.outputCap}）。为本地估算，供参考。`"
      >上下文 ~{{ formatTokens(chat.budget.used) }} / {{ formatTokens(chat.budget.inputCap) }}</span>
      <label
        v-if="!props.paper && !props.spec"
        class="ctx-toggle"
        title="提问时自动附带当前播放位置前后 2 分钟转写"
      >
        <input type="checkbox" v-model="chat.autoContext" />
        附带 ±2 分钟转写
      </label>
      <button
        v-if="chat.messages.length"
        class="clear-btn"
        data-action="clear"
        @click="chat.clear()"
      >
        清空
      </button>
      <span class="head-spacer" />
      <input
        type="color"
        class="strong-color"
        data-role="strong-color"
        title="粗体文字颜色"
        :value="strongColor"
        @input="onStrongColor"
      >
      <slot name="header-actions" />
      <button
        type="button"
        class="fullscreen-btn"
        data-action="toggle-chat-fullscreen"
        :title="props.fullscreen ? '退出全屏（Esc）' : '问答区全屏'"
        :aria-pressed="props.fullscreen ? 'true' : 'false'"
        @click="$emit('toggle-fullscreen')"
      >
        {{ props.fullscreen ? "⇲ 退出全屏" : "⛶ 全屏" }}
      </button>
    </div>

    <div
      v-if="chat.switchNotice"
      class="switch-notice"
      data-role="switch-notice"
    >
      {{ chat.switchNotice }}
    </div>

    <div ref="listRef" class="chat-messages" data-role="messages">
      <div v-if="!chat.messages.length" class="chat-hint">
        <template v-if="props.paper">
          论文导读分三阶段：先发任意问题会得到宏观解读（阶段一）；回复「进入阶段二」深入机制、公式与实验，「进入阶段三」进入费曼自测、批判审视与复现路线。阶段之间的追问随时可以，回答会标注出处；可以在 PDF 上「框选截图」把公式或段落附在问题里。
        </template>
        <template v-else-if="props.spec">
          规范阅读问答：以无线通信（4G/5G/6G）专家视角，依据规范原文回答，结论标注条款/章节与页码；规范未规定的内容会明确说明，并区分原文与专业解释。可以在 PDF 上「框选截图」把条款或图附在问题里。
        </template>
        <template v-else-if="(indexStore.index?.episodes.length ?? 0) > 0 || !indexStore.loaded">
          暂停视频后在这里提问。问题会自动附带当前播放位置前后约 2 分钟的讲课转写作为上下文。可以直接把截图粘贴进输入框，或在 PDF 上「框选截图」把题图附在问题里。
        </template>
        <template v-else>
          在这里提问。这一课程没有视频，问题不会附带视频转写；可以把截图粘贴进输入框，或在 PDF 上「框选截图」把题目或段落附在问题里。
        </template>
      </div>
      <div
        v-for="(m, i) in chat.messages"
        :key="i"
        class="bubble"
        :class="m.role"
        :data-role="m.role"
      >
        <span v-if="m.role === 'user'" class="who">我</span>
        <span v-else class="who">助教</span>
        <span
          v-if="m.role === 'user'"
          class="text"
          data-role="user-text"
          v-html="renderMathText(m.text)"
        ></span>
        <div
          v-else
          class="text md"
          data-role="md-text"
          @click="onMdClick"
          v-html="htmlFor(displayText(m), m)"
        ></div>
        <!-- Screenshots the user attached to this turn: shown under the
             bubble text so the sender can see what was actually sent. -->
        <div
          v-if="m.role === 'user' && m.images?.length"
          class="sent-images"
          data-role="sent-images"
        >
          <div v-for="(img, si) in m.images" :key="si" class="sent-image-item">
            <img
              :src="sentImageSrc(img)"
              :alt="`附件 ${si + 1}`"
              :class="{ clickable: !!img.path }"
              @click="openSentImage(img)"
            />
            <button v-if="m.seq !== undefined" type="button" :disabled="chat.streaming"
              @click="chat.referenceImage(m, si)">引用此图</button>
          </div>
        </div>
        <div
          v-if="m.role === 'assistant' && m.citations?.length"
          class="citations"
          data-role="citations"
        >
          <button
            v-for="(c, ci) in m.citations"
            :key="ci"
            type="button"
            class="citation"
            :title="c.snippet"
            :data-citation="ci"
            @click="$emit('jump', c)"
          >
            [{{ ci + 1 }}] {{ c.section ? `§${c.section}` : c.episodeId }} ·
            {{ formatClock(c.tStart) }}<span v-if="c.pdfPage"> · p.{{ c.pdfPage }}</span>
          </button>
        </div>
        <div
          v-if="m.role === 'assistant' && m.truncated"
          class="truncated-note"
          data-role="truncated"
        >
          ⚠ 回答因达到输出长度上限被截断，可能不完整。
        </div>
        <button
          v-if="props.canInsertNote && m.role === 'assistant' && m.text.trim() && !(chat.streaming && i === chat.messages.length - 1)"
          type="button"
          class="insert-note"
          @click="$emit('insert-note', chat.messages[i - 1]?.role === 'user' ? chat.messages[i - 1].text : '', m.text, m.citations ?? [], !!m.truncated)"
        >插入笔记</button>
        <button
          v-if="m.role === 'assistant' && m.text.trim() && !(chat.streaming && i === chat.messages.length - 1)"
          type="button"
          class="insert-note save-note"
          data-role="save-note"
          :disabled="isNoteSaved(i)"
          @click="saveAsNote(i)"
        >{{ isNoteSaved(i) ? "已保存到笔记" : "保存为笔记" }}</button>
        <span
          v-if="saveNoteError && saveNoteError.id === noteMessageId(i)"
          class="save-note-error"
          data-role="save-note-error"
        >{{ saveNoteError.message }}</span>
        <span
          v-if="chat.streaming && i === chat.messages.length - 1 && m.role === 'assistant'"
          class="caret"
        >▍</span>
      </div>
      <div v-if="chat.error" class="bubble error" data-role="error">
        {{ chat.error }}
      </div>
      <div
        v-if="followups.length"
        class="followups"
        data-role="followups"
      >
        <button
          v-for="(q, qi) in followups"
          :key="qi"
          type="button"
          class="followup"
          data-role="followup"
          @click="askFollowup(q)"
        >
          <span class="followup-text" v-html="renderMathText(q)" />
          <span class="followup-icon" aria-hidden="true">↵</span>
        </button>
      </div>
    </div>

    <div v-if="chat.pendingReference" class="pending-images" role="status">
      下条提问将附带所选历史截图
      <button type="button" @click="chat.pendingReference = null">取消引用</button>
    </div>
    <div
      v-if="chat.pendingImages.length"
      class="pending-images"
      data-test="pending-images"
    >
      <div
        v-for="(img, i) in chat.pendingImages"
        :key="i"
        class="pending-image"
        data-test="pending-image"
      >
        <img
          :src="`data:${img.mediaType};base64,${img.dataBase64}`"
          :alt="`附件 ${i + 1}`"
        />
        <button
          type="button"
          data-action="remove-pending-image"
          :title="`删除附件 ${i + 1}`"
          @click="chat.removePendingImage(i)"
        >×</button>
      </div>
      <span class="pending-images-hint">随下一条消息发送</span>
    </div>

    <div class="chat-input">
      <textarea
        ref="inputRef"
        v-model="draft"
        :class="{ expanded: inputExpanded }"
        rows="2"
        placeholder="向助教提问…(Enter 发送,Shift+Enter 换行)"
        @keydown="onKeydown"
        @paste="onInputPaste"
      />
      <button
        type="button"
        class="expand"
        data-action="toggle-input-expand"
        :title="inputExpanded ? '还原输入框' : '放大输入框'"
        :aria-label="inputExpanded ? '还原输入框' : '放大输入框'"
        @click="inputExpanded = !inputExpanded"
      >{{ inputExpanded ? "⤡" : "⤢" }}</button>
      <button
        data-action="send"
        :disabled="!canSend"
        @click="send"
      >
        {{ chat.streaming ? "回答中…" : "发送" }}
      </button>
    </div>

    <!-- Generated-image lightbox: click a bubble image to view the original
         full size and save it anywhere via the native dialog. -->
    <div
      v-if="lightbox"
      class="img-lightbox"
      data-role="img-lightbox"
      @click.self="closeLightbox"
    >
      <img :src="lightbox.src" alt="生成图片原图" />
      <div class="lightbox-bar">
        <button
          type="button"
          data-action="save-original"
          :disabled="savingImage"
          @click="saveOriginal"
        >
          {{ savingImage ? "保存中…" : "保存原图" }}
        </button>
        <button type="button" data-action="close-lightbox" @click="closeLightbox">关闭</button>
        <span v-if="imageTip" class="save-tip" data-role="save-tip">{{ imageTip }}</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.chat-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--panel);
  border-top: 1px solid var(--border);
}
.head-spacer {
  flex: 1;
}

.fullscreen-btn {
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 5px;
  border: 1px solid var(--border);
  background: transparent;
  color: var(--muted);
  cursor: pointer;
  white-space: nowrap;
}

.fullscreen-btn:hover {
  color: var(--fg);
  border-color: var(--line);
}

.chat-head {
  flex-wrap: wrap;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 6px 12px;
  border-bottom: 1px solid var(--border);
  font-size: 12px;
  color: var(--muted);
}
.chat-title {
  font-weight: 600;
  color: var(--text);
}
.stage-chip {
  padding: 1px 8px;
  border-radius: 999px;
  border: 1px solid var(--border);
  font-size: 11px;
  color: var(--muted);
}
.stage-chip[data-stage="3"] {
  color: #8a6d1a;
  border-color: #d8c37a;
}
.budget-chip {
  padding: 1px 8px;
  border-radius: 999px;
  border: 1px solid var(--border);
  font-size: 11px;
  color: var(--muted);
  white-space: nowrap;
}
.budget-chip[data-near="true"] {
  color: #8a6d1a;
  border-color: #d8c37a;
}
.followups {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
  gap: 10px;
  margin: 10px 2px 4px;
}
.followup {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  padding: 12px 14px;
  border: none;
  border-radius: 14px;
  background: var(--bg-elev);
  color: var(--text);
  font-size: 12.5px;
  line-height: 1.5;
  text-align: left;
  cursor: pointer;
}
.followup:hover {
  background: var(--bg-hover);
}
.followup-icon {
  font-size: 13px;
  color: var(--muted);
}
.ctx-toggle {
  display: flex;
  align-items: center;
  gap: 5px;
  cursor: pointer;
}
.clear-btn {
  margin-left: auto;
  background: transparent;
  border: 1px solid var(--border);
  color: var(--muted);
  border-radius: 4px;
  padding: 2px 8px;
  font-size: 11px;
  cursor: pointer;
}
.clear-btn:hover {
  color: var(--text);
}
.chat-messages {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.chat-hint {
  color: var(--muted);
  font-size: 12px;
  line-height: 1.5;
}
.bubble {
  max-width: 85%;
  padding: 7px 10px;
  border-radius: 8px;
  font-size: 13px;
  line-height: 1.5;
  word-break: break-word;
}
.bubble.user {
  white-space: pre-wrap; /* keep user-typed newlines verbatim */
}
.bubble.user {
  align-self: flex-end;
  background: var(--accent-soft);
  color: var(--text);
}
.bubble.assistant,
.bubble.error {
  max-width: none;
  align-self: stretch;
}
.bubble.assistant {
  background: var(--bg-elev);
  color: var(--text);
}
.bubble.error {
  background: var(--danger-soft);
  color: var(--danger);
}
.insert-note { margin-top: 8px; }
.insert-note:disabled { opacity: 0.55; cursor: default; }
.save-note-error { color: #b42318; font-size: 11px; margin-top: 4px; }
.truncated-note {
  margin-top: 6px;
  font-size: 11px;
  color: var(--warning);
  opacity: 0.9;
}
.who {
  display: block;
  font-size: 10px;
  opacity: 0.6;
  margin-bottom: 2px;
}
.bubble.assistant .text.md {
  /* Inline-rendered HTML from Markdown; preserve newlines from <pre> and KaTeX. */
  font-size: 13px;
  line-height: 1.55;
  word-break: break-word;
}
.bubble.assistant .text.md :deep(p) {
  margin: 0 0 6px;
}
/* Generated images: fit the bubble instead of printing at natural width
   (some renders are 1700px+). Click opens the lightbox for the original. */
.bubble.assistant .text.md :deep(img) {
  display: block;
  max-width: min(100%, 420px);
  max-height: 320px;
  margin: 8px auto;
  border-radius: 8px;
  border: 1px solid var(--border, #ddd);
  cursor: zoom-in;
}
.img-lightbox {
  position: fixed;
  inset: 0;
  z-index: 300;
  background: rgba(0, 0, 0, 0.72);
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
}
.img-lightbox img {
  max-width: 92vw;
  max-height: 80vh;
  object-fit: contain;
  background: #fff;
  border-radius: 8px;
}
.lightbox-bar {
  display: flex;
  align-items: center;
  gap: 8px;
}
.lightbox-bar button {
  padding: 4px 12px;
  border-radius: 6px;
  border: 1px solid rgba(255, 255, 255, 0.4);
  background: rgba(255, 255, 255, 0.12);
  color: #fff;
  cursor: pointer;
}
.lightbox-bar button:disabled {
  opacity: 0.6;
  cursor: default;
}
.save-tip {
  color: #fff;
  font-size: 12px;
  opacity: 0.9;
}
.bubble.assistant .text.md :deep(p:last-child) {
  margin-bottom: 0;
}
.bubble.assistant .text.md :deep(ul),
.bubble.assistant .text.md :deep(ol) {
  margin: 4px 0 6px;
  padding-left: 1.4em;
}
.bubble.assistant .text.md :deep(li) {
  margin: 2px 0;
}
.bubble.assistant .text.md :deep(a) {
  color: var(--accent);
  text-decoration: underline;
}
.bubble.assistant .text.md :deep(strong) {
  color: var(--md-strong-color, #1a6fd4);
}
.strong-color {
  width: 22px;
  height: 18px;
  padding: 0;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: transparent;
  cursor: pointer;
}
.bubble.assistant .text.md :deep(code) {
  font-family: ui-monospace, SFMono-Regular, "SF Mono", Menlo, monospace;
  font-size: 12px;
  background: var(--bg-hover);
  padding: 1px 5px;
  border-radius: 4px;
}
.bubble.assistant .text.md :deep(pre) {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 8px 10px;
  overflow-x: auto;
  margin: 6px 0;
}
.bubble.assistant .text.md :deep(pre code) {
  background: transparent;
  padding: 0;
  border-radius: 0;
  font-size: 12px;
}
/* KaTeX on the dark theme: nudge color so it doesn't look washed out. */
.bubble.assistant .text.md :deep(.katex) {
  color: var(--text);
  font-size: 0.95em;
}
.bubble.assistant .text.md :deep(.katex-display) {
  margin: 8px 0;
  overflow-x: auto;
  overflow-y: hidden;
}
.caret {
  animation: blink 1s steps(2) infinite;
}
@keyframes blink {
  50% {
    opacity: 0;
  }
}
.chat-input {
  display: flex;
  gap: 8px;
  padding: 8px 12px;
  border-top: 1px solid var(--border);
}
.sent-images {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 6px;
}
.sent-images img {
  max-width: 220px;
  max-height: 140px;
  display: block;
  border-radius: 6px;
  border: 1px solid var(--border);
}
.sent-images img.clickable {
  cursor: pointer;
}
textarea {
  flex: 1;
  resize: none;
  background: var(--panel);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 7px 9px;
  font-family: inherit;
  font-size: 13px;
  line-height: 1.4;
}
textarea:focus {
  outline: none;
  border-color: var(--accent);
}
.chat-input textarea.expanded {
  height: 40vh;
  min-height: 240px;
}
.chat-input button.expand {
  align-self: stretch;
  background: var(--panel);
  color: var(--muted);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 0 10px;
  font-size: 14px;
}
.chat-input button.expand:hover {
  color: var(--text);
  border-color: var(--accent);
}
.chat-input button {
  align-self: stretch;
  background: var(--accent);
  color: var(--on-accent);
  border: none;
  border-radius: 6px;
  padding: 0 16px;
  font-weight: 600;
  cursor: pointer;
}
.chat-input button:disabled {
  opacity: 0.4;
  cursor: default;
}
.pending-images {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  border-top: 1px solid var(--border);
  background: var(--panel);
}
.pending-image {
  position: relative;
  width: 56px;
  height: 56px;
  border: 1px solid var(--border);
  border-radius: 4px;
  overflow: hidden;
  background: #000;
}
.pending-image img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}
.pending-image button {
  position: absolute;
  top: 1px;
  right: 1px;
  width: 18px;
  height: 18px;
  border-radius: 9px;
  border: none;
  background: rgba(0, 0, 0, 0.7);
  color: #fff;
  font-size: 13px;
  line-height: 1;
  cursor: pointer;
  padding: 0;
}
.pending-images-hint {
  font-size: 11px;
  color: var(--muted);
}
.switch-notice {
  padding: 6px 12px;
  background: rgba(255, 215, 106, 0.18);
  color: var(--warning);
  font-size: 12px;
  border-bottom: 1px solid var(--border);
  animation: fadeout 3s ease-out forwards;
}
@keyframes fadeout {
  0%, 80% { opacity: 1; }
  100% { opacity: 0; }
}
</style>
