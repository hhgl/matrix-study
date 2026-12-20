// Chat panel store. Owns the message list, streaming state, and the rule that
// each question is sent with the ±2-minute transcript window around the
// current playhead (when autoContext is on and an episode is playing).
//
// The backend adapter is injected so the store is fully unit-testable without
// Tauri; production wiring passes the real api functions in App.vue.

import { defineStore } from "pinia";
import {
  chat as apiChat,
  getTranscriptWindow as apiGetTranscriptWindow,
  onChatEvent as apiOnChatEvent,
  loadLatestSession as apiLoadLatestSession,
  type ChatEvent,
  type ChatRequest,
  type ChatImage,
  type Citation,
  type SessionView,
} from "../api";

/** An image on a chat turn: in-session base64 or a restored file path. */
export interface ChatAttachment {
  mediaType: string;
  dataBase64?: string;
  path?: string;
  assetUrl?: string;
}

export interface ChatMessage {
  role: "user" | "assistant";
  text: string;
  /** True when the model hit its output-token limit mid-answer. */
  truncated?: boolean;
  /** Course passages quoted for this answer (rendered as jump chips). */
  citations?: Citation[];
  /** Screenshots attached to this user turn (base64 in-session, file paths restored). */
  images?: ChatAttachment[];
}

interface PlaybackSnapshot {
  episodeId: string;
  currentTime: number;
}

/** Backend surface the store needs. In production this wraps the api module;
 *  tests pass fakes. */
export interface ChatBackend {
  chat: (req: ChatRequest) => Promise<void>;
  getTranscriptWindow: (
    episodeId: string,
    centerSec: number,
    beforeSec: number,
    afterSec: number,
  ) => Promise<string>;
  onChatEvent: (handler: (e: ChatEvent) => void) => Promise<() => void>;
  loadLatestSession: (sessionId?: string | null) => Promise<SessionView>;
}

interface State {
  /** Conversation this panel is continuing; null until the backend announces one. */
  sessionId: string | null;
  /** True once restore() ran, so repeated mounts don't reload mid-conversation. */
  restored: boolean;
  messages: ChatMessage[];
  streaming: boolean;
  error: string;
  /** When true (default), questions auto-include a ±2 min transcript window. */
  autoContext: boolean;
  /** Composer text. Lives in the store so other panes (e.g. a derivation card)
   *  can prefill a follow-up question. */
  draft: string;
  /** Images captured from PDF box-select, attached to the next send(). */
  pendingImages: ChatImage[];
  backend: ChatBackend;
  /** Returns the current playback position, supplied by App.vue. */
  playback: () => PlaybackSnapshot;
  unlisten: (() => void) | null;
  switchNotice: string | null;
}

const CONTEXT_WINDOW_SEC = 120;

function defaultBackend(): ChatBackend {
  return {
    chat: apiChat,
    getTranscriptWindow: apiGetTranscriptWindow,
    onChatEvent: apiOnChatEvent,
    loadLatestSession: apiLoadLatestSession,
  };
}

let switchTimer: ReturnType<typeof setTimeout> | null = null;

/** An unanswered [[GEN_IMAGE: ...]] marker (or its streaming prefix). */
export const PENDING_IMAGE_MARKER = /\[\[GEN_IMAGE:[\s\S]*?(?:\]\]|$)/;

export const useChatStore = defineStore("chat", {
  state: (): State => ({
    sessionId: null,
    restored: false,
    messages: [],
    streaming: false,
    error: "",
    autoContext: true,
    draft: "",
    pendingImages: [],
    backend: defaultBackend(),
    playback: () => ({ episodeId: "", currentTime: 0 }),
    unlisten: null,
    switchNotice: null,
  }),
  actions: {
    /** Replaces the backend adapter (tests call this; production leaves it). */
    bindBackend(backend: ChatBackend) {
      this.backend = backend;
    },
    /** Supplies a getter for the current episode/time from the linkage store. */
    setPlayback(fn: () => PlaybackSnapshot) {
      this.playback = fn;
    },
    /** Prefills the composer (used by "ask about this derivation"). */
    setDraft(text: string) {
      this.draft = text;
    },
    /** Adds an image to the queue that will attach to the next send(). */
    addPendingImage(image: ChatImage) {
      this.pendingImages.push(image);
    },
    /** Removes the pending image at `index` (no-op if out of range). */
    removePendingImage(index: number) {
      if (index < 0 || index >= this.pendingImages.length) return;
      this.pendingImages.splice(index, 1);
    },
    /** Drops every pending image without sending. */
    clearPendingImages() {
      this.pendingImages = [];
    },
    /** Subscribes to streaming events. Idempotent; safe to call on mount. */
    async connect() {
      if (this.unlisten) return;
      this.unlisten = await this.backend.onChatEvent((e) => this.handleEvent(e));
    },
    /** Loads the stored conversation so a restart continues where it stopped. */
    async restore() {
      if (this.restored) return;
      this.restored = true;
      try {
        const view = await this.backend.loadLatestSession(null);
        this.sessionId = view.sessionId;
        this.messages = view.messages
          .filter((m) => m.role === "user" || m.role === "assistant")
          .map((m) => {
            const images = (m.images ?? [])
              .filter((img) => img.path || img.assetUrl)
              .map((img) => ({
                mediaType: img.mediaType,
                path: img.path ?? undefined,
                assetUrl: img.assetUrl ?? undefined,
              }));
            return {
              role: m.role,
              text: m.content,
              images: images.length ? images : undefined,
            };
          });
      } catch (e) {
        // Restoring is best-effort: a broken store must not block asking.
        this.error = `历史对话恢复失败: ${e instanceof Error ? e.message : String(e)}`;
      }
    },
    handleEvent(event: ChatEvent) {
      if (event.type === "sessionStarted") {
        this.sessionId = event.sessionId;
      } else if (event.type === "citations") {
        const last = this.messages[this.messages.length - 1];
        if (last && last.role === "assistant") last.citations = event.citations;
      } else if (event.type === "chunk") {
        const last = this.messages[this.messages.length - 1];
        if (last && last.role === "assistant") last.text += event.text;
      } else if (event.type === "image") {
        // The backend finished one generated image; splice its markdown
        // over the first still-pending marker. Order matches emission.
        const last = this.messages[this.messages.length - 1];
        if (last && last.role === "assistant") {
          last.text = last.text.replace(PENDING_IMAGE_MARKER, event.markdown);
        }
      } else if (event.type === "truncated") {
        // The answer hit the output cap; flag the last assistant bubble but
        // keep streaming until the following `done` event.
        const last = this.messages[this.messages.length - 1];
        if (last && last.role === "assistant") last.truncated = true;
      } else if (event.type === "error") {
        this.error = event.message;
        this.streaming = false;
      } else if (event.type === "done") {
        this.streaming = false;
      } else if (event.type === "switched") {
        this.switchNotice = `已切换至 ${event.providerName}（${event.model}）`;
        if (switchTimer !== null) clearTimeout(switchTimer);
        switchTimer = setTimeout(() => {
          this.switchNotice = null;
          switchTimer = null;
        }, 3000);
      }
    },
    async send(question: string) {
      const q = question.trim();
      if (!q || this.streaming) return;
      this.error = "";

      // Snapshot and clear pending images so the same attachment isn't reused;
      // the snapshot rides on the local user bubble and the backend request.
      const images = this.pendingImages.slice();
      this.pendingImages = [];

      // Show the user's turn and an empty assistant bubble immediately so the
      // UI feels responsive while we resolve transcript context.
      this.messages.push({
        role: "user",
        text: q,
        images: images.length ? images : undefined,
      });
      this.messages.push({ role: "assistant", text: "" });
      this.streaming = true;

      // Resolve transcript context around the playhead, if enabled/available.
      let transcriptContext: string | null = null;
      const { episodeId, currentTime } = this.playback();
      if (this.autoContext && episodeId) {
        try {
          transcriptContext = await this.backend.getTranscriptWindow(
            episodeId,
            currentTime,
            CONTEXT_WINDOW_SEC,
            CONTEXT_WINDOW_SEC,
          );
        } catch (e) {
          // Context is best-effort; a transcript failure shouldn't block asking.
          this.error = `转写获取失败(将不附带上下文): ${
            e instanceof Error ? e.message : String(e)
          }`;
        }
      }

      try {
        await this.backend.chat({
          question: q,
          sessionId: this.sessionId,
          transcriptContext,
          images,
        });
      } catch (e) {
        this.error = e instanceof Error ? e.message : String(e);
        this.streaming = false;
      }
    },
    clear() {
      this.messages = [];
      this.sessionId = null;
      this.error = "";
      // Forgetting the flag lets the next course restore its own last session.
      this.restored = false;
    },
  },
});
