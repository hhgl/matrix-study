import { describe, it, expect, vi, beforeEach } from "vitest";

// Mock the Tauri APIs so the api module is testable under happy-dom.
const invokeMock = vi.fn();
const listenMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  convertFileSrc: (p: string) => `asset://localhost/${encodeURI(p)}`,
  Channel: class {
    constructor(readonly onmessage: (message: unknown) => void) {}
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

import {
  loadIndex,
  resolveAsset,
  getTranscriptWindow,
  getLlmConfig,
  reloadLlmConfig,
  saveManualOverride,
  chat,
  onChatEvent,
  toAssetUrl,
  translateDocument,
  type LlmConfig,
  type ChatRequest,
} from "./index";

const SAMPLE_INDEX = {
  textbook: {
    title: "工程矩阵理论",
    author: "张明淳",
    pdfFile: "book.pdf",
    pageOffset: 10,
  },
  chapters: [],
  episodes: [],
};

beforeEach(() => {
  invokeMock.mockReset();
  listenMock.mockReset();
});

describe("typed invoke wrappers", () => {
  it("routes streamed translations to the callback for their own request", async () => {
    invokeMock.mockResolvedValue([null]);
    const first = vi.fn();
    const second = vi.fn();
    await Promise.all([translateDocument(["first"], first), translateDocument(["second"], second)]);

    const [requestA, requestB] = invokeMock.mock.calls;
    expect(requestA[0]).toBe("translate_document");
    expect(requestB[0]).toBe("translate_document");
    const lineA = { index: 0, text: "甲" };
    const lineB = { index: 0, text: "乙" };
    requestB[1].onLine.onmessage(lineB);
    requestA[1].onLine.onmessage(lineA);
    expect(first.mock.calls).toEqual([[lineA]]);
    expect(second.mock.calls).toEqual([[lineB]]);
  });

  it("loadIndex calls load_index and returns the index", async () => {
    invokeMock.mockResolvedValue(SAMPLE_INDEX);
    const idx = await loadIndex();
    expect(invokeMock).toHaveBeenCalledWith("load_index");
    expect(idx.textbook.pageOffset).toBe(10);
  });

  it("resolveAsset wraps a filesystem path in a Tauri asset URL", async () => {
    invokeMock.mockResolvedValue("/media/book.pdf");
    const url = await resolveAsset("pdf", "book.pdf");
    expect(invokeMock).toHaveBeenCalledWith("resolve_asset", {
      kind: "pdf",
      filename: "book.pdf",
    });
    expect(url).toContain("asset://localhost");
    expect(url).toContain("book.pdf");
  });

  it("resolveAsset returns an http(s) URL verbatim (videos use the loopback server)", async () => {
    invokeMock.mockResolvedValue("http://127.0.0.1:54321/p01.mp4");
    const url = await resolveAsset("video", "p01.mp4");
    expect(invokeMock).toHaveBeenCalledWith("resolve_asset", {
      kind: "video",
      filename: "p01.mp4",
    });
    expect(url).toBe("http://127.0.0.1:54321/p01.mp4");
    expect(url).not.toContain("asset://localhost");
  });

  it("passes a course's public HTTPS video to the player", async () => {
    const url = "https://see.stanford.edu/videos/courses/see/EE261/EE261-lecture01.mp4";
    expect(await resolveAsset("video", url)).toBe(url);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("getTranscriptWindow forwards all four args", async () => {
    invokeMock.mockResolvedValue("alpha beta");
    const text = await getTranscriptWindow("p01", 15, 120, 120);
    expect(invokeMock).toHaveBeenCalledWith("get_transcript_window", {
      episodeId: "p01",
      centerSec: 15,
      beforeSec: 120,
      afterSec: 120,
    });
    expect(text).toBe("alpha beta");
  });

  it("getLlmConfig and reloadLlmConfig call their commands", async () => {
    const cfg: LlmConfig = {
      providerName: "p",
      baseUrl: "u",
      model: "m",
      hasToken: true,
      vision: false,
    };
    invokeMock.mockResolvedValue(cfg);
    expect(await getLlmConfig()).toEqual(cfg);
    expect(invokeMock).toHaveBeenCalledWith("get_llm_config");
    expect(await reloadLlmConfig()).toEqual(cfg);
    expect(invokeMock).toHaveBeenCalledWith("reload_llm_config");
  });

  it("saveManualOverride sends camelCase config", async () => {
    const cfg = {
      enabled: true,
      baseUrl: "u",
      model: "m",
      token: "t",
      vision: true,
      providerName: "Manual",
    };
    invokeMock.mockResolvedValue({ ...cfg, hasToken: true });
    await saveManualOverride(cfg);
    expect(invokeMock).toHaveBeenCalledWith("save_manual_override", {
      overrideCfg: cfg,
    });
  });

  it("chat serializes the request as camelCase", async () => {
    invokeMock.mockResolvedValue(undefined);
    const req: ChatRequest = {
      question: "什么是秩?",
      transcriptContext: "片段",
      images: [{ mediaType: "image/png", dataBase64: "AAA=" }],
    };
    await chat(req);
    expect(invokeMock).toHaveBeenCalledWith("chat", { request: req });
  });
});

describe("toAssetUrl", () => {
  it("converts an absolute path into a Tauri asset URL", () => {
    const url = toAssetUrl("/Users/me/book.pdf");
    expect(url).toContain("asset://localhost");
    expect(url).toContain(encodeURI("/Users/me/book.pdf"));
  });
});

describe("onChatEvent", () => {
  it("subscribes to chat://event and normalizes the payload", async () => {
    // listen(event, handler) -> Promise<UnlistenFn>
    let captured: ((e: { payload: unknown }) => void) | null = null;
    listenMock.mockImplementation((_event: string, handler: typeof captured) => {
      captured = handler;
      return Promise.resolve(() => {});
    });

    const received: unknown[] = [];
    await onChatEvent((ev) => received.push(ev));

    expect(listenMock).toHaveBeenCalledWith(
      "chat://event",
      expect.any(Function),
    );

    captured!({ payload: { type: "chunk", text: "矩阵" } });
    captured!({ payload: { type: "done" } });
    captured!({ payload: { type: "error", message: "boom" } });

    expect(received).toEqual([
      { type: "chunk", text: "矩阵" },
      { type: "done" },
      { type: "error", message: "boom" },
    ]);
  });
});
