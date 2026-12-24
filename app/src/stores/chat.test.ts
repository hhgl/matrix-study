import { describe, it, expect, beforeEach, vi } from "vitest";
import { setActivePinia, createPinia } from "pinia";
import { useChatStore } from "./chat";
import type { ChatEvent } from "../api";

// Captured event handler so tests can drive the stream.
let emitEvent: ((e: ChatEvent) => void) | null = null;

const chatMock = vi.fn();
const windowMock = vi.fn();
const loadSessionMock = vi.fn();
const onChatEventMock = vi.fn((handler: (e: ChatEvent) => void) => {
  emitEvent = handler;
  return Promise.resolve(() => {
    emitEvent = null;
  });
});

beforeEach(() => {
  setActivePinia(createPinia());
  chatMock.mockReset();
  windowMock.mockReset();
  loadSessionMock.mockReset();
  onChatEventMock.mockClear();
  emitEvent = null;
  // Default: transcript window returns some context.
  windowMock.mockResolvedValue("附近的转写文本");
});

function makeStore(opts?: { autoContext?: boolean }) {
  const store = useChatStore();
  store.bindBackend({
    chat: chatMock,
    getTranscriptWindow: windowMock,
    onChatEvent: onChatEventMock,
    loadLatestSession: loadSessionMock,
  });
  store.setPlayback(() => ({ episodeId: "p03", currentTime: 120 }));
  if (opts?.autoContext === false) store.autoContext = false;
  // Subscribe to the event stream so emitEvent is wired before assertions.
  void store.connect();
  return store;
}

describe("useChatStore", () => {
  it("starts with no messages and not streaming", () => {
    const store = makeStore();
    expect(store.messages).toEqual([]);
    expect(store.streaming).toBe(false);
    expect(store.error).toBe("");
  });

  it("appends a user message and an empty assistant message when sending", async () => {
    const store = makeStore();
    chatMock.mockResolvedValue(undefined);
    const p = store.send("什么是秩?");
    expect(store.messages[0]).toEqual({ role: "user", text: "什么是秩?" });
    expect(store.messages[1]).toEqual({ role: "assistant", text: "" });
    expect(store.streaming).toBe(true);
    await p;
  });

  it("fetches a ±2-minute transcript window around the playhead and passes it to chat", async () => {
    const store = makeStore();
    chatMock.mockResolvedValue(undefined);
    await store.send("讲一下?");
    expect(windowMock).toHaveBeenCalledWith("p03", 120, 120, 120);
    expect(chatMock).toHaveBeenCalledWith({
      question: "讲一下?",
      sessionId: null,
      transcriptContext: "附近的转写文本",
      playback: { episodeId: "p03", positionSec: 120 },
      paper: null,
      images: [],
    });
  });

  it("omits transcript context when autoContext is off", async () => {
    const store = makeStore({ autoContext: false });
    chatMock.mockResolvedValue(undefined);
    await store.send("讲一下?");
    expect(windowMock).not.toHaveBeenCalled();
    expect(chatMock).toHaveBeenCalledWith({
      question: "讲一下?",
      sessionId: null,
      transcriptContext: null,
      playback: null,
      paper: null,
      images: [],
    });
  });

  it("attaches the current paper page when no episode is playing", async () => {
    const store = makeStore();
    store.setPlayback(() => ({ episodeId: "", currentTime: 0, pdfPage: 4 }));
    chatMock.mockResolvedValue(undefined);
    await store.send("这一节的符号是什么意思");
    expect(chatMock).toHaveBeenCalledWith({
      question: "这一节的符号是什么意思",
      sessionId: null,
      transcriptContext: null,
      playback: null,
      paper: { page: 4 },
      images: [],
    });
  });

  it("sends without context when there is no active episode", async () => {
    const store = makeStore();
    store.setPlayback(() => ({ episodeId: "", currentTime: 0 }));
    chatMock.mockResolvedValue(undefined);
    await store.send("hello");
    expect(windowMock).not.toHaveBeenCalled();
    expect(chatMock).toHaveBeenCalledWith({
      question: "hello",
      sessionId: null,
      transcriptContext: null,
      playback: null,
      paper: null,
      images: [],
    });
  });

  it("accumulates streaming chunks into the assistant message", async () => {
    const store = makeStore();
    chatMock.mockResolvedValue(undefined);
    const p = store.send("问题");
    emitEvent!({ type: "chunk", text: "秩是" });
    emitEvent!({ type: "chunk", text: "矩阵非零子式的最高阶数。" });
    emitEvent!({ type: "done" });
    await p;
    expect(store.streaming).toBe(false);
    expect(store.messages[1].text).toBe("秩是矩阵非零子式的最高阶数。");
  });

  it("marks the assistant message truncated when the output cap is hit", async () => {
    const store = makeStore();
    chatMock.mockResolvedValue(undefined);
    const p = store.send("推导");
    emitEvent!({ type: "chunk", text: "于是 " });
    emitEvent!({ type: "truncated" });
    // truncated arrives before done; streaming continues until done.
    expect(store.streaming).toBe(true);
    expect(store.messages[1].truncated).toBe(true);
    emitEvent!({ type: "done" });
    await p;
    expect(store.streaming).toBe(false);
    expect(store.messages[1].text).toBe("于是 ");
  });

  it("surfaces an error event and stops streaming", async () => {
    const store = makeStore();
    chatMock.mockResolvedValue(undefined);
    const p = store.send("问题");
    emitEvent!({ type: "error", message: "HTTP 401" });
    await p;
    expect(store.streaming).toBe(false);
    expect(store.error).toBe("HTTP 401");
  });

  it("does not send an empty question", async () => {
    const store = makeStore();
    await store.send("   ");
    expect(chatMock).not.toHaveBeenCalled();
    expect(store.messages).toEqual([]);
  });

  it("clear() empties messages and error", async () => {
    const store = makeStore();
    chatMock.mockResolvedValue(undefined);
    const p = store.send("q");
    emitEvent!({ type: "error", message: "x" });
    await p;
    store.clear();
    expect(store.messages).toEqual([]);
    expect(store.error).toBe("");
  });

  describe("pending images (PDF box-select attachments)", () => {
    it("starts with no pending images", () => {
      const store = makeStore();
      expect(store.pendingImages).toEqual([]);
    });

    it("adds and removes pending images in order", () => {
      const store = makeStore();
      store.addPendingImage({ mediaType: "image/png", dataBase64: "AAA" });
      store.addPendingImage({ mediaType: "image/png", dataBase64: "BBB" });
      expect(store.pendingImages.map((i) => i.dataBase64)).toEqual(["AAA", "BBB"]);
      store.removePendingImage(0);
      expect(store.pendingImages.map((i) => i.dataBase64)).toEqual(["BBB"]);
    });

    it("ignores out-of-range removal indices", () => {
      const store = makeStore();
      store.addPendingImage({ mediaType: "image/png", dataBase64: "X" });
      store.removePendingImage(5);
      expect(store.pendingImages.length).toBe(1);
    });

    it("attaches pending images to the next send and clears them", async () => {
      const store = makeStore();
      store.addPendingImage({ mediaType: "image/png", dataBase64: "shot1" });
      chatMock.mockResolvedValue(undefined);
      await store.send("解释下这个公式");
      expect(chatMock).toHaveBeenCalledWith({
        question: "解释下这个公式",
        sessionId: null,
        transcriptContext: "附近的转写文本",
        playback: { episodeId: "p03", positionSec: 120 },
      paper: null,
        images: [{ mediaType: "image/png", dataBase64: "shot1" }],
      });
      expect(store.pendingImages).toEqual([]);
    });

    it("sends even when there are no pending images", async () => {
      const store = makeStore();
      chatMock.mockResolvedValue(undefined);
      await store.send("纯文本问题");
      expect(chatMock).toHaveBeenCalledWith({
        question: "纯文本问题",
        sessionId: null,
        transcriptContext: "附近的转写文本",
        playback: { episodeId: "p03", positionSec: 120 },
      paper: null,
        images: [],
      });
    });
  });
});

describe("chat store - failover switch", () => {
  beforeEach(() => vi.useFakeTimers());

  it("sets switchNotice on a switched event and auto-clears after 3s", () => {
    const store = useChatStore();
    store.bindBackend({
      chat: vi.fn(),
      getTranscriptWindow: vi.fn(),
      onChatEvent: vi.fn(),
      loadLatestSession: vi.fn().mockResolvedValue({ sessionId: null, title: "", messages: [] }),
    });
    store.handleEvent({
      type: "switched",
      providerName: "doubao-seed-2.0-lite",
      model: "doubao-seed-2.0-lite",
    });
    expect(store.switchNotice).toContain("doubao-seed-2.0-lite");
    vi.advanceTimersByTime(2999);
    expect(store.switchNotice).not.toBeNull();
    vi.advanceTimersByTime(2);
    expect(store.switchNotice).toBeNull();
  });

  it("overwrites the notice when a second switched event arrives", () => {
    const store = useChatStore();
    store.bindBackend({
      chat: vi.fn(),
      getTranscriptWindow: vi.fn(),
      onChatEvent: vi.fn(),
      loadLatestSession: vi.fn().mockResolvedValue({ sessionId: null, title: "", messages: [] }),
    });
    store.handleEvent({
      type: "switched",
      providerName: "doubao-seed-2.0-lite",
      model: "doubao-seed-2.0-lite",
    });
    store.handleEvent({
      type: "switched",
      providerName: "minimax-m3",
      model: "minimax-m3",
    });
    expect(store.switchNotice).toContain("minimax-m3");
    expect(store.switchNotice).not.toContain("doubao-seed-2.0-lite");
  });
});

describe("conversation persistence (P1)", () => {
  it("restores the latest conversation on startup", async () => {
    const store = makeStore();
    loadSessionMock.mockResolvedValue({
      sessionId: "s-1",
      title: "讲讲若当标准形",
      messages: [
        { seq: 0, role: "user", content: "什么是若当标准形？" },
        { seq: 1, role: "assistant", content: "一种相似标准形。" },
      ],
    });
    await store.restore();
    expect(store.sessionId).toBe("s-1");
    expect(store.messages).toEqual([
      { role: "user", text: "什么是若当标准形？", seq: 0 },
      { role: "assistant", text: "一种相似标准形。", seq: 1 },
    ]);
  });

  it("leaves the panel empty when there is no stored conversation", async () => {
    const store = makeStore();
    loadSessionMock.mockResolvedValue({ sessionId: null, title: "", messages: [] });
    await store.restore();
    expect(store.sessionId).toBeNull();
    expect(store.messages).toEqual([]);
  });

  it("sends the current session id so the backend continues the same conversation", async () => {
    const store = makeStore();
    store.sessionId = "s-7";
    chatMock.mockResolvedValue(undefined);
    await store.send("接着讲");
    expect(chatMock).toHaveBeenCalledWith(
      expect.objectContaining({ question: "接着讲", sessionId: "s-7" }),
    );
  });

  it("sends an explicitly selected historical screenshot once by message sequence and index", async () => {
    const store = makeStore();
    loadSessionMock.mockResolvedValue({ sessionId: "s-7", title: "截图", messages: [{
      seq: 12, role: "user", content: "旧截图", images: [{ mediaType: "image/png", path: "/saved/image.png" }],
    }] });
    await store.restore();
    store.referenceImage(store.messages[0], 0);
    await store.send("解释第二行");
    expect(chatMock).toHaveBeenLastCalledWith(expect.objectContaining({ attachmentRef: { seq: 12, index: 0 } }));
    store.handleEvent({ type: "done" });
    await store.send("换个问题");
    expect(chatMock.mock.lastCall?.[0]).not.toHaveProperty("attachmentRef");
  });

  it("adopts the session id announced by the backend", () => {
    const store = makeStore();
    store.handleEvent({ type: "sessionStarted", sessionId: "s-9" });
    expect(store.sessionId).toBe("s-9");
  });

  it("records the last budget estimate and clears it with the conversation", () => {
    const store = makeStore();
    store.handleEvent({ type: "budget", used: 1500, inputCap: 24576, outputCap: 8192 });
    expect(store.budget).toEqual({ used: 1500, inputCap: 24576, outputCap: 8192 });
    store.handleEvent({ type: "budget", used: 900, inputCap: 24576, outputCap: 8192 });
    // Latest attempt wins (overflow retries re-announce smaller budgets).
    expect(store.budget?.used).toBe(900);
    store.clear();
    expect(store.budget).toBeNull();
  });

  it("clearing the conversation forgets the session id", async () => {
    const store = makeStore();
    store.sessionId = "s-3";
    store.messages = [{ role: "user", text: "q" }];
    store.clear();
    expect(store.messages).toEqual([]);
    expect(store.sessionId).toBeNull();
  });

  it("restores again after clear so a switched course gets its own conversation", async () => {
    const store = makeStore();
    loadSessionMock.mockResolvedValue({
      sessionId: "s-course-b",
      title: "另一门课",
      messages: [{ seq: 0, role: "user", content: "这门课的问题" }],
    });
    await store.restore();
    store.clear();
    await store.restore();
    expect(loadSessionMock).toHaveBeenCalledTimes(2);
    expect(store.sessionId).toBe("s-course-b");
    expect(store.messages).toEqual([{ role: "user", text: "这门课的问题", seq: 0 }]);
  });
});

describe("generated images (paper chat)", () => {
  it("splices image markdown over the first pending marker", () => {
    const store = makeStore();
    store.messages = [
      { role: "user", text: "画一张 CNN 示意图" },
      { role: "assistant", text: "好的。[[GEN_IMAGE: a CNN diagram]] 见下图。" },
    ];
    store.handleEvent({ type: "image", markdown: "![生成图片](https://x/1.png)" });
    expect(store.messages[1].text).toBe("好的。![生成图片](https://x/1.png) 见下图。");
  });

  it("routes successive image events to successive markers", () => {
    const store = makeStore();
    store.messages = [
      { role: "user", text: "画两张" },
      { role: "assistant", text: "[[GEN_IMAGE:a]] 和 [[GEN_IMAGE:b]]" },
    ];
    store.handleEvent({ type: "image", markdown: "![甲](https://x/a.png)" });
    store.handleEvent({ type: "image", markdown: "![乙](https://x/b.png)" });
    expect(store.messages[1].text).toBe("![甲](https://x/a.png) 和 ![乙](https://x/b.png)");
  });

  it("ignores image events with no assistant bubble", () => {
    const store = makeStore();
    store.messages = [{ role: "user", text: "q" }];
    store.handleEvent({ type: "image", markdown: "![生成图片](https://x/1.png)" });
    expect(store.messages[0].text).toBe("q");
  });
});

describe("course citations (P2)", () => {
  const CITATION = {
    episodeId: "p03",
    tStart: 1234,
    section: "1.2",
    pdfPage: 31,
    snippet: "…基、维数和坐标…",
  };

  it("attaches citations announced for the current answer", () => {
    const store = makeStore();
    store.messages = [
      { role: "user", text: "讲讲基" },
      { role: "assistant", text: "" },
    ];
    store.handleEvent({ type: "citations", citations: [CITATION] });
    expect(store.messages[1].citations).toEqual([CITATION]);
  });

  it("ignores citations when no assistant bubble is open", () => {
    const store = makeStore();
    store.messages = [{ role: "user", text: "q" }];
    store.handleEvent({ type: "citations", citations: [CITATION] });
    expect(store.messages[0].citations).toBeUndefined();
  });
});
