import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import type { TranslatedLine } from "../api";

/** The viewer waits two animation frames before its first render (layout
 * stability); walk jsdom's frame timers so tests observe the same sequence. */
async function settleFrames(frames = 3) {
  for (let i = 0; i < frames; i++) await new Promise((r) => requestAnimationFrame(() => r(null)));
  await flushPromises();
}
import PdfViewer from "./PdfViewer.vue";
import type { AnnotationState } from "./PdfViewer.vue";
import { resetHighlightColor } from "../lib/highlightColors";

// A fake pdf.js document: 3 pages, each render() records its call.
function makeFakeDoc(numPages: number, items: unknown[] = []) {
  const renders: { pageNum: number; viewport: { width: number; height: number } }[] = [];
  const pages = Array.from({ length: numPages }, (_, i) => {
    const pageNum = i + 1;
    return {
      pageNumber: pageNum,
      getViewport: ({ scale = 1 }: { scale?: number } = {}) => ({ width: 100 * pageNum * scale, height: 200 * pageNum * scale }),
      render: (opts: { viewport: { width: number; height: number }; canvasContext: unknown }) => {
        renders.push({ pageNum, viewport: opts.viewport });
        return { promise: Promise.resolve() };
      },
      getTextContent: async () => ({ items: items.map((it) => ({ ...(it as object) })), styles: {} }),
      // @see https://github.com/mozilla/pdf.js/issues/8305 for cleanup
      cleanup: () => {},
    };
  });
  return {
    numPages,
    getPage: vi.fn(async (n: number) => pages[n - 1]),
    _renders: renders,
    _pages: pages,
  };
}

const mockGetDocument = vi.fn();
const translateDocument = vi.fn();
vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    translateDocument: (...a: unknown[]) => translateDocument(...a),
  };
});
vi.mock("pdfjs-dist", () => ({
  getDocument: (...args: unknown[]) => mockGetDocument(...args),
  GlobalWorkerOptions: { workerSrc: "" },
  // The component paints a selectable text layer on top of the canvas; the
  // real implementation is DOM-heavy, so the test only needs it to resolve.
  TextLayer: class {
    async render() {
      return undefined;
    }
  },
}));

/** Two paragraphs of text items, as pdf.js reports them (transform: [a,b,c,d,e,f]; (e,f) = baseline). */
// Real PDFs set body text at ~1.1-1.2x the font box; paragraph breaks land at
// ~1.5x+. Line pitch here: 14px on a 12px box; the paragraph gap: 40px.
// transforms are real pdf.js items: y is the baseline in PDF user space
// (origin bottom-left), so the visual top-down order has DESCENDING tx[5]
// (page height 200: title baseline 182 = 18px from the top)
const PARAGRAPHS = [
  { str: "Attention Is All", transform: [12, 0, 0, 12, 10, 182], width: 90, hasEOL: true },
  { str: "The dominant sequence transduction models", transform: [12, 0, 0, 12, 10, 168], width: 300, hasEOL: true },
  { str: "are based on complex recurrent or convolutional", transform: [12, 0, 0, 12, 10, 154], width: 320, hasEOL: true },
  { str: "networks.", transform: [12, 0, 0, 12, 10, 140], width: 70, hasEOL: true },
  { str: "We propose a new simple architecture,", transform: [12, 0, 0, 12, 10, 100], width: 280, hasEOL: true },
  { str: "the Transformer, based solely on attention.", transform: [12, 0, 0, 12, 10, 86], width: 300, hasEOL: true },
];

function setDoc(doc: ReturnType<typeof makeFakeDoc>) {
  mockGetDocument.mockReturnValue({ promise: Promise.resolve(doc) });
}

beforeEach(() => {
  resetHighlightColor();
  mockGetDocument.mockReset();
  translateDocument.mockReset();
  // happy-dom returns null for getContext("2d"); provide a minimal stub so the
  // component's render path runs.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    // enough surface for pdf.js page.render and the reflow painter — all no-ops
    fillRect: () => {},
    drawImage: () => {},
    fillText: () => {},
    measureText: (text: string) => ({ width: String(text).length * 12 }),
    save: () => {},
    restore: () => {},
  } as unknown as CanvasRenderingContext2D);
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("PdfViewer", () => {
  it("loads the document and renders the requested page", async () => {
    const doc = makeFakeDoc(222);
    setDoc(doc);
    mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 27 },
    });
    await settleFrames();
    expect(doc.getPage).toHaveBeenCalledWith(27);
    expect(doc._renders.some((r) => r.pageNum === 27)).toBe(true);
  });

  it("passes a wasmUrl so pdf.js can decode JBIG2/OpenJPEG scanned pages", async () => {
    const doc = makeFakeDoc(222);
    setDoc(doc);
    mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 1 },
    });
    await flushPromises();
    expect(mockGetDocument).toHaveBeenCalledTimes(1);
    const arg = mockGetDocument.mock.calls[0][0] as { wasmUrl?: string; url: string };
    expect(arg.url).toBe("asset://book.pdf");
    // Must point at the directory served by the vite plugin (literal filename
    // fetch), and end with a slash.
    expect(arg.wasmUrl).toMatch(/pdfjs-wasm\/$/);
  });

  it("renders a new page when the page prop changes", async () => {
    const doc = makeFakeDoc(222);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 27 },
    });
    await flushPromises();
    await wrapper.setProps({ page: 45 });
    await flushPromises();
    expect(doc.getPage).toHaveBeenCalledWith(45);
    expect(doc._renders.some((r) => r.pageNum === 45)).toBe(true);
  });

  it("emits update:page when goPrev/goNext are invoked via the exposed API", async () => {
    const doc = makeFakeDoc(222);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 3 },
    });
    await flushPromises();
    wrapper.vm.goPrev();
    expect(wrapper.emitted("update:page")?.[0]).toEqual([2]);
    wrapper.vm.goNext();
    expect(wrapper.emitted("update:page")?.[1]).toEqual([4]);
  });

  it("does not paginate past the first or last page", async () => {
    const doc = makeFakeDoc(3);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 1 },
    });
    await flushPromises();
    // at page 1, prev is a no-op
    wrapper.vm.goPrev();
    expect(wrapper.emitted("update:page")).toBeUndefined();
    // go to last page
    await wrapper.setProps({ page: 3 });
    wrapper.vm.goNext();
    expect(wrapper.emitted("update:page")).toBeUndefined();
  });

  it("scrolls to different section headings on the same page and highlights both reading views", async () => {
    const doc = makeFakeDoc(1, [
      { str: "II. M ETHOD", transform: [12, 0, 0, 12, 10, 156], width: 85 },
      { str: "A. Noise model", transform: [12, 0, 0, 12, 10, 80], width: 85 },
    ]);
    setDoc(doc);
    const w = mount(PdfViewer, { props: {
      src: "asset://paper.pdf", page: 1, scale: 1, translated: true,
      sectionTarget: { number: "", title: "II Method", bookPage: 1, pdfPage: 1 },
    } });
    await settleFrames();
    const wrap = w.get<HTMLElement>(".canvas-wrap").element;
    expect(wrap.scrollTop).toBe(20);
    expect(w.get(".mix-block.selected-heading").text()).toContain("II. M ETHOD");
    await w.setProps({ sectionTarget: { number: "", title: "II-A Noise model", bookPage: 1, pdfPage: 1 } });
    await flushPromises();
    expect(wrap.scrollTop).toBe(96);
    expect(w.find(".paper-heading-mark").exists()).toBe(true);
    expect(w.get(".mix-block.selected-heading").text()).toContain("A. Noise model");
    expect(doc._renders).toHaveLength(1);
    w.unmount();
  });

  it("asks for the real heading page when an imported section is indexed one page early", async () => {
    const doc = makeFakeDoc(2);
    doc._pages[1].getTextContent = async () => ({
      items: [{ str: "C. Training", transform: [12, 0, 0, 12, 10, 280], width: 70 }],
      styles: {},
    });
    setDoc(doc);
    const w = mount(PdfViewer, { props: {
      src: "asset://paper.pdf", page: 1,
      sectionTarget: { number: "", title: "II-C Training", bookPage: 1, pdfPage: 1 },
    } });
    await settleFrames();
    expect(w.emitted("section-page")).toEqual([[2]]);
    await w.setProps({ page: 2 });
    await flushPromises();
    expect(w.find(".paper-heading-mark").exists()).toBe(true);
    expect(w.emitted("section-page")).toHaveLength(1);
    w.unmount();
  });
});

/** Drives a selection inside the text layer the way a mouse drag leaves it. */
function fakeSelectionFor(textLayer: Element, text: string) {
  const rect = { left: 40, top: 60, right: 120, bottom: 74, width: 80, height: 14, x: 40, y: 60 };
  const range = {
    commonAncestorContainer: textLayer,
    getBoundingClientRect: () => rect,
  };
  vi.spyOn(textLayer, "getBoundingClientRect").mockReturnValue({ ...rect, left: 0, top: 0, width: 800, height: 1000, right: 800, bottom: 1000 } as DOMRect);
  Object.defineProperty(window, "getSelection", {
    configurable: true,
    value: () => ({ isCollapsed: false, rangeCount: 1, getRangeAt: () => range, toString: () => text, removeAllRanges: () => {} }),
  });
}

describe("PdfViewer 精读 toolbar", () => {
  it("offers 精读 in the selection bar for a paper and asks the parent to read it", async () => {
    const doc = makeFakeDoc(1, PARAGRAPHS);
    setDoc(doc);
    const w = mount(PdfViewer, {
      props: {
        src: "asset://paper.pdf",
        page: 1,
        paper: true,
        annotation: { status: "ready", translation: "译文", explanation: "" },
      },
    });
    await settleFrames();
    const layer = w.find('[data-test="text-layer"]').element;
    fakeSelectionFor(layer, "We propose a new simple architecture,");
    await w.find('[data-test="text-layer"]').trigger("mouseup");
    await flushPromises();

    const bar = w.find('[data-test="text-actions"]');
    expect(bar.exists()).toBe(true);
    const reading = bar.find('[data-action="text-reading"]');
    expect(reading.exists()).toBe(true);
    await reading.trigger("click");
    // a partial-line selection is widened to the sentence before it is annotated
    expect(w.emitted("reading")?.[0]).toEqual([
      { text: "We propose a new simple architecture, the Transformer, based solely on attention." },
    ]);
    // the reading is answered in the 精读 tab, so the margin never opens for it;
    // the anchor stays so the strip still marks the sentence when the reader returns
    expect(w.find('[data-role="margin-note"]').exists()).toBe(false);
    expect(w.find('[data-role="note-strip"]').exists()).toBe(true);
    expect(w.find('[data-test="text-actions"]').exists()).toBe(false);
  });

  it("hides 精读 for a textbook", async () => {
    const doc = makeFakeDoc(1, PARAGRAPHS);
    setDoc(doc);
    const w = mount(PdfViewer, { props: { src: "asset://book.pdf", page: 1 } });
    await settleFrames();
    const layer = w.find('[data-test="text-layer"]').element;
    fakeSelectionFor(layer, "We propose a new simple architecture,");
    await w.find('[data-test="text-layer"]').trigger("mouseup");
    await flushPromises();
    expect(w.find('[data-action="text-reading"]').exists()).toBe(false);
  });

  it("exposes the paragraph around a sentence for the reading prompt", async () => {
    const doc = makeFakeDoc(1, PARAGRAPHS);
    setDoc(doc);
    const w = mount(PdfViewer, { props: { src: "asset://paper.pdf", page: 1, paper: true } });
    await settleFrames();
    const ctx = (w.vm as unknown as { contextAround: (s: string) => string }).contextAround("We propose a new simple architecture,");
    expect(ctx).toContain("We propose a new simple architecture,");
    expect(ctx).toContain("the Transformer, based solely on attention.");
  });
});

describe("PdfViewer margin note strip", () => {
  const ANNOTATION: AnnotationState = { status: "ready", translation: "滑动窗口注意力减小缓存", explanation: "解释" };

  /** Mounts with a sentence already picked, the way the reader leaves it. */
  async function mountWithSelection(props: Record<string, unknown> = {}) {
    const doc = makeFakeDoc(1, PARAGRAPHS);
    setDoc(doc);
    const w = mount(PdfViewer, {
      props: { src: "asset://paper.pdf", page: 1, paper: true, annotation: ANNOTATION, ...props },
    });
    await settleFrames();
    fakeSelectionFor(w.find('[data-test="text-layer"]').element, "We propose a new simple architecture,");
    await w.find('[data-test="text-layer"]').trigger("mouseup");
    await settleFrames();
    return w;
  }

  it("starts as a narrow strip on the right edge and opens the card on click", async () => {
    const w = await mountWithSelection();

    const strip = w.find('[data-role="note-strip"]');
    expect(strip.exists()).toBe(true);
    expect(strip.text()).toContain("译");
    // the full card is not in the DOM until the strip is opened
    expect(w.find('[data-role="margin-note"]').exists()).toBe(false);
    expect(w.find('[data-role="annotation-leader"]').exists()).toBe(false);

    await strip.trigger("click");
    expect(w.find('[data-role="margin-note"]').exists()).toBe(true);
    // the translation is the thing the reader picked the sentence for: open
    expect(w.find('[data-role="annotation-translation"]').text()).toBe("滑动窗口注意力减小缓存");
    expect(w.find('[data-role="annotation-explanation"]').exists()).toBe(false);
    await w.find('[data-action="close-note"]').trigger("click");
    // closing the comment says nothing about the 精读 tab: it is not the card's
    expect(w.find('[data-role="margin-note"]').exists()).toBe(false);
    expect(w.find('[data-role="note-strip"]').exists()).toBe(false);
  });

  it("docks the card in a rail beside the page — never over the text", async () => {
    const w = await mountWithSelection();
    // Word's 标记区: a column next to the scroller, so opening it makes the page
    // narrower instead of covering it. The card is not part of the scroller.
    const rail = w.find(".pdf-body > [data-role='note-rail']");
    expect(rail.exists()).toBe(true);
    expect(w.find(".canvas-wrap [data-role='note-rail']").exists()).toBe(false);
    expect(w.find(".pdf-body > [data-role='annotation-layer']").exists()).toBe(false);
    expect(rail.classes()).not.toContain("open");

    await w.find('[data-role="note-strip"]').trigger("click");
    const open = w.find(".pdf-body > [data-role='note-rail']");
    expect(open.classes()).toContain("open");
    expect(w.find(".pdf-body > [data-role='annotation-layer']").exists()).toBe(true);
    expect(w.find(".pdf-body > [data-role='annotation-layer'] [data-role='annotation-leader']").exists()).toBe(true);

    // folding the card back to the strip keeps the sentence and the note
    await w.find('[data-action="collapse-note"]').trigger("click");
    expect(w.find('[data-role="margin-note"]').exists()).toBe(false);
    expect(w.find(".pdf-body > [data-role='note-rail']").classes()).not.toContain("open");
    expect(w.find('[data-role="note-strip"]').exists()).toBe(true);
    // The picked passage stays painted, in the colour it will be filed under.
    expect(w.find('[data-role="pending-highlight"]').exists()).toBe(true);
    expect(w.find('[data-role="selection-mark"]').exists()).toBe(false);
  });

  it("asks the chat about the picked passage in the chosen colour, then lets the selection go", async () => {
    const w = await mountWithSelection();
    const popover = w.find('[data-test="text-actions"]');
    expect(popover.find('[data-role="popover-input"]').exists()).toBe(true);
    // the old button row is gone: a question is typed, never drafted as a button
    expect(w.findAll('[data-action^="text-"]').map((b) => b.attributes("data-action")).sort())
      .toEqual(["text-clear", "text-reading"]);

    await popover.find('[data-color="green"]').trigger("click");
    await popover.find('[data-role="popover-input"]').setValue("why solely attention?");
    await popover.find('[data-action="popover-send"]').trigger("click");

    expect(w.emitted("ask")?.[0]).toEqual([
      {
        text: "We propose a new simple architecture, the Transformer, based solely on attention.",
        question: "why solely attention?",
        color: "green",
        rect: { x: expect.any(Number), y: expect.any(Number), width: expect.any(Number), height: expect.any(Number) },
      },
    ]);
    expect(w.emitted("note")).toBeUndefined();
    // filed: the popover and the selection mark are gone
    expect(w.find('[data-test="text-actions"]').exists()).toBe(false);
    expect(w.find('[data-role="selection-mark"]').exists()).toBe(false);
  });

  it("keeps a note on the picked passage (an empty one is a plain highlight)", async () => {
    const w = await mountWithSelection();
    await w.find('[data-action="mode-note"]').trigger("click");
    await w.find('[data-role="popover-input"]').setValue("compare with §3");
    await w.find('[data-action="popover-send"]').trigger("click");
    expect(w.emitted("note")?.[0]).toEqual([
      {
        text: "We propose a new simple architecture, the Transformer, based solely on attention.",
        note: "compare with §3",
        color: "yellow",
        rect: { x: expect.any(Number), y: expect.any(Number), width: expect.any(Number), height: expect.any(Number) },
      },
    ]);
    expect(w.emitted("ask")).toBeUndefined();
    expect(w.find('[data-test="text-actions"]').exists()).toBe(false);
  });

  it("paints the picked passage in the colour being tried, and the next one starts in it", async () => {
    const w = await mountWithSelection();
    const pending = () => w.find('[data-role="pending-highlight"]');
    // While the popover is up the passage itself shows the colour it will be
    // filed under; nothing blue is left to hide it.
    expect(pending().classes()).toContain("hl-yellow");
    expect(w.find(".page").classes()).toContain("picking");
    expect(w.find('[data-role="selection-mark"]').exists()).toBe(false);
    await w.find('[data-test="text-actions"] [data-color="pink"]').trigger("click");
    expect(pending().classes()).toContain("hl-pink");
    await w.find('[data-action="mode-note"]').trigger("click");
    await w.find('[data-action="popover-send"]').trigger("click");
    expect(w.emitted("note")?.[0]?.[0]).toMatchObject({ color: "pink" });
    expect(pending().exists()).toBe(false);
    expect(w.find(".page").classes()).not.toContain("picking");
    // The next passage starts in the colour just used, like a real highlighter.
    fakeSelectionFor(w.find('[data-test="text-layer"]').element, "the Transformer, based solely on attention.");
    await w.find('[data-test="text-layer"]').trigger("mouseup");
    await settleFrames();
    expect(pending().classes()).toContain("hl-pink");
  });

  it("a click on a filed highlight opens its card: question, answer and colour", async () => {
    const doc = makeFakeDoc(1, PARAGRAPHS);
    setDoc(doc);
    const highlight = {
      id: "h-1",
      courseId: "paper",
      pdfPage: 1,
      text: "We propose a new simple architecture,",
      note: "我的笔记",
      question: "为何只用注意力？",
      answer: "因为序列可以并行。",
      color: "blue",
      rect: { x: 0.05, y: 0.06, width: 0.1, height: 0.014 },
      createdAt: 1,
    };
    const w = mount(PdfViewer, {
      props: {
        src: "asset://paper.pdf",
        page: 1,
        paper: true,
        highlights: [highlight],
        annotation: ANNOTATION,
        question: highlight.question,
        answer: highlight.answer,
        highlightColor: "blue",
      },
    });
    await settleFrames();
    Object.defineProperty(window, "getSelection", {
      configurable: true,
      value: () => ({ isCollapsed: true, rangeCount: 0, getRangeAt: () => { throw new Error("none"); }, toString: () => "", removeAllRanges: () => {} }),
    });
    const layer = w.find('[data-test="text-layer"]');
    vi.spyOn(layer.element, "getBoundingClientRect").mockReturnValue({
      left: 0, top: 0, width: 800, height: 1000, right: 800, bottom: 1000,
    } as DOMRect);
    await layer.trigger("mouseup", { clientX: 60, clientY: 66 });
    await settleFrames();
    expect(w.emitted("highlightOpen")?.[0]).toEqual([highlight]);
    // The card opens by itself: the reader clicked the passage to see it.
    const card = w.find('[data-role="margin-note"]');
    expect(card.exists()).toBe(true);
    // A filed highlight is not painted over in blue: it keeps its own colour.
    expect(w.find('[data-role="pending-highlight"]').exists()).toBe(false);
    expect(w.find('[data-role="selection-mark"]').exists()).toBe(false);
    expect(w.find('[data-role="annotation-question"]').text()).toBe("为何只用注意力？");
    expect(w.find('[data-role="annotation-answer"]').text()).toContain("因为序列可以并行。");
    await card.find('[data-color="red"]').trigger("click");
    expect(w.emitted("color")?.[0]).toEqual(["red"]);
    // A click away from every highlight folds the card back.
    await layer.trigger("mouseup", { clientX: 400, clientY: 900 });
    await settleFrames();
    expect(w.find('[data-role="margin-note"]').exists()).toBe(false);
  });

  it("shows the strip while the translation is loading", async () => {
    const w = await mountWithSelection({ annotation: { status: "loading", translation: "", explanation: "" } });
    const strip = w.find('[data-role="note-strip"]');
    expect(strip.exists()).toBe(true);
    expect(strip.find(".strip-status.busy").exists()).toBe(true);
  });

  it("collapses to a pinned strip when the selection goes away, and reopens", async () => {
    const w = await mountWithSelection();
    await w.find('[data-role="note-strip"]').trigger("click");
    await w.find('[data-action="pin-note"]').trigger("click");
    // the reader clicks elsewhere on the page: the selection is gone
    Object.defineProperty(window, "getSelection", {
      configurable: true,
      value: () => ({ isCollapsed: true, rangeCount: 0, getRangeAt: () => { throw new Error("none"); }, toString: () => "", removeAllRanges: () => {} }),
    });
    await w.find('[data-test="text-layer"]').trigger("mouseup");
    await settleFrames();
    expect(w.find('[data-role="margin-note"]').exists()).toBe(false);
    const strip = w.find('[data-role="note-strip"]');
    expect(strip.exists()).toBe(true);
    expect(strip.text()).toContain("钉");
    await strip.trigger("click");
    expect(w.find('[data-role="margin-note"]').exists()).toBe(true);
  });
});

describe("PdfViewer box-select", () => {
  it("renders the selection overlay layer when selectionMode is true", async () => {
    const doc = makeFakeDoc(10);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 1, selectionMode: true },
    });
    await flushPromises();
    expect(wrapper.find("[data-test='select-layer']").exists()).toBe(true);
  });

  it("does not render the selection overlay when selectionMode is false", async () => {
    const doc = makeFakeDoc(10);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 1 },
    });
    await flushPromises();
    expect(wrapper.find("[data-test='select-layer']").exists()).toBe(false);
  });

  function firePointer(
  target: Element,
  type: string,
  init: { clientX: number; clientY: number },
) {
  const ev = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: init.clientX,
    clientY: init.clientY,
  });
  // happy-dom doesn't expose pointerId on MouseEvent; add it for the
  // setPointerCapture?.(pointerId) call in the component.
  Object.defineProperty(ev, "pointerId", { value: 1 });
  target.dispatchEvent(ev);
}

// happy-dom returns a 0-sized rect; production code reads it to convert
// clientX/Y to CSS coordinates relative to the overlay. Patch it.
function stubLayerRect(el: Element) {
  el.getBoundingClientRect = () => ({
    x: 0, y: 0, top: 0, left: 0, right: 1000, bottom: 1000,
    width: 1000, height: 1000, toJSON: () => ({}),
  });
}

it("emits select(cssRect) when the user drags and confirms a region", async () => {
    const doc = makeFakeDoc(10);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 5, selectionMode: true },
    });
    await flushPromises();
    const layerEl = wrapper.find("[data-test='select-layer']").element;
    stubLayerRect(layerEl);
    firePointer(layerEl, "pointerdown", { clientX: 100, clientY: 50 });
    firePointer(layerEl, "pointermove", { clientX: 250, clientY: 130 });
    await wrapper.vm.$nextTick();
    firePointer(layerEl, "pointerup", { clientX: 250, clientY: 130 });
    await wrapper.vm.$nextTick();
    const confirm = wrapper.find("[data-action='confirm-select']");
    expect(confirm.exists()).toBe(true);
    await confirm.trigger("click");
    const events = wrapper.emitted("select");
    expect(events).toBeDefined();
    expect(events!.length).toBe(1);
    expect(events![0]).toEqual([
      { left: 100, top: 50, width: 150, height: 80 },
    ]);
  });

  it("emits selectCancel when the user cancels a pending selection", async () => {
    const doc = makeFakeDoc(10);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 5, selectionMode: true },
    });
    await flushPromises();
    const layerEl = wrapper.find("[data-test='select-layer']").element;
    stubLayerRect(layerEl);
    firePointer(layerEl, "pointerdown", { clientX: 10, clientY: 10 });
    await wrapper.vm.$nextTick();
    firePointer(layerEl, "pointerup", { clientX: 110, clientY: 90 });
    await wrapper.vm.$nextTick();
    const cancel = wrapper.find("[data-action='cancel-select']");
    expect(cancel.exists()).toBe(true);
    await cancel.trigger("click");
    expect(wrapper.emitted("selectCancel")?.length).toBe(1);
  });

  it("does not show confirm/cancel buttons while still dragging", async () => {
    const doc = makeFakeDoc(10);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 5, selectionMode: true },
    });
    await flushPromises();
    const layerEl = wrapper.find("[data-test='select-layer']").element;
    stubLayerRect(layerEl);
    firePointer(layerEl, "pointerdown", { clientX: 10, clientY: 10 });
    firePointer(layerEl, "pointermove", { clientX: 110, clientY: 90 });
    await wrapper.vm.$nextTick();
    // Still dragging -> no buttons yet.
    expect(wrapper.find("[data-action='confirm-select']").exists()).toBe(false);
    // After release, the buttons appear.
    firePointer(layerEl, "pointerup", { clientX: 110, clientY: 90 });
    await wrapper.vm.$nextTick();
    expect(wrapper.find("[data-action='confirm-select']").exists()).toBe(true);
  });

  it("clicking the confirm button does not re-arm box-select (no pointerdown bubbling)", async () => {
    // Regression: a pointerdown on the confirm/cancel buttons used to bubble
    // to the select-layer and re-enter beginDrag(), which put the state
    // machine back into "dragging" and made the bar "jump" to the button
    // position when the user finally released. The buttons must stop their
    // own pointer events so the overlay never sees them.
    const doc = makeFakeDoc(10);
    setDoc(doc);
    const wrapper = mount(PdfViewer, {
      props: { src: "asset://book.pdf", page: 5, selectionMode: true },
    });
    await flushPromises();
    const layerEl = wrapper.find("[data-test='select-layer']").element;
    stubLayerRect(layerEl);
    // Drag a real selection first so the bar appears.
    firePointer(layerEl, "pointerdown", { clientX: 10, clientY: 10 });
    firePointer(layerEl, "pointermove", { clientX: 200, clientY: 100 });
    await wrapper.vm.$nextTick();
    firePointer(layerEl, "pointerup", { clientX: 200, clientY: 100 });
    await wrapper.vm.$nextTick();
    const confirm = wrapper.find<HTMLButtonElement>("[data-action='confirm-select']");
    expect(confirm.exists()).toBe(true);
    const btnEl = confirm.element;
    stubLayerRect(btnEl);
    // Simulate the real pointer sequence on the button: pointerdown -> click.
    firePointer(btnEl, "pointerdown", { clientX: 300, clientY: 320 });
    firePointer(btnEl, "pointerup", { clientX: 300, clientY: 320 });
    await wrapper.vm.$nextTick();
    // Click fires confirmSelection which emits "select".
    await confirm.trigger("click");
    await wrapper.vm.$nextTick();
    const emitted = wrapper.emitted("select");
    expect(emitted).toBeDefined();
    // And the emit rect must be the ORIGINAL drag, not a degenerate one at the
    // button location (which would mean the layer saw the pointerdown).
    expect(emitted![0]).toEqual([{ left: 10, top: 10, width: 190, height: 90 }]);
  });

  it("draws stored highlights for the page", async () => {
    const doc = makeFakeDoc(3);
    setDoc(doc);
    const w = mount(PdfViewer, {
      props: {
        src: "asset://book.pdf",
        page: 2,
        highlights: [
          {
            id: "h-1",
            courseId: "paper",
            pdfPage: 2,
            text: "x",
            note: "",
            color: "green",
            rect: { x: 0.1, y: 0.2, width: 0.3, height: 0.05 },
            createdAt: 1,
          },
        ],
      },
    });
    await flushPromises();
    const mark = w.find('[data-highlight-id="h-1"]');
    expect(mark.exists()).toBe(true);
    expect(mark.classes()).toContain("hl-green");
  });

  it("sizes the page from the measured scroll box when no scale is given", async () => {
    setDoc(makeFakeDoc(1));
    const w = mount(PdfViewer, { props: { src: "asset://book.pdf", page: 1 } });
    await settleFrames();
    const page = w.find(".page").element as HTMLElement;
    // jsdom reports 0 for clientWidth/Height, so the fit falls back to 1.2 × the natural size
    expect(page.style.width).toBe("120px");
    expect(page.style.height).toBe("240px");
    // and the pdf.js scale variables follow the same number
    expect(page.style.getPropertyValue("--total-scale-factor")).toBe("1.2");
  });

  it("asks for the paragraphs of the page and mixes each Chinese translation under its source when translation is on", async () => {
    const doc = makeFakeDoc(1, PARAGRAPHS);
    setDoc(doc);
    translateDocument.mockImplementation(async (texts: string[]) => texts.map((t) => `译:${t.slice(0, 8)}`));
    const w = mount(PdfViewer, { props: { src: "asset://paper.pdf", page: 1, translated: true }, attachTo: document.body });
    await flushPromises();
    await new Promise((r) => setTimeout(r, 30));
    // the two body paragraphs, in document order; the short title line above
    // them is merged into the first paragraph by the line-gap rule (same pitch),
    // which is acceptable: a title is translated together with its first line.
    expect(translateDocument).toHaveBeenCalledTimes(1);
    const requested = (translateDocument.mock.calls[0][0] as string[]).map((t) => t.replace(/\s+/g, " ").trim());
    expect(requested.map((t) => t.split(" ").slice(0, 2).join(" "))).toEqual(["Attention Is", "We propose"]);
    // every paragraph is sent whole, with its line breaks folded to spaces
    expect(requested[0].endsWith("networks.")).toBe(true);
    expect(requested[1].endsWith("attention.")).toBe(true);
    // the canvas keeps the pristine geometry: the page does NOT grow
    // (240px is the fit-scale fallback for the 100x200 page in jsdom)
    const page = w.element.querySelector(".page") as HTMLElement;
    expect(page.style.height).toBe("240px");
    // the mixed flow renders beside the page: source paragraph + translation
    const pane = w.find('[data-test="mix-pane"]');
    expect(pane.exists()).toBe(true);
    // the translation streams through a macrotask boundary; wait (bounded) for it
    let zh = w.findAll(".mix-zh");
    for (let i = 0; i < 25 && zh.length === 0; i++) {
      await new Promise((r) => setTimeout(r, 20));
      await flushPromises();
      zh = w.findAll(".mix-zh");
    }
    expect(zh).toHaveLength(2);
    expect(zh[0].text()).toBe("译:Attentio");
    expect(zh[1].text()).toBe("译:We propo");
    // each translation follows its own source paragraph
    const srcs = w.findAll(".mix-src");
    expect(srcs).toHaveLength(2);
    expect(srcs[0].text()).toContain("Attention Is");
    // the switch off → the pane disappears
    await w.setProps({ translated: false });
    expect(w.find('[data-test="mix-pane"]').exists()).toBe(false);
    w.unmount();
  });

  it("leaves figure-internal labels out of the reading flow and the translation", async () => {
    // A page: body block, a figure (label rows drawn as text) with its
    // caption below, then more body. The label sits inside the carve band of
    // the caption and must be neither shown nor translated.
    const doc = makeFakeDoc(1, [
      { str: "The dominant sequence transduction models", transform: [12, 0, 0, 12, 10, 182], width: 300, hasEOL: true },
      { str: "are based on complex recurrent architectures", transform: [12, 0, 0, 12, 10, 168], width: 300, hasEOL: true },
      { str: "700M OLMo3 700M U-MoLT figure labels", transform: [12, 0, 0, 12, 40, 130], width: 160, hasEOL: true },
      { str: "Figure 1: Results across benchmarks.", transform: [12, 0, 0, 12, 10, 100], width: 220, hasEOL: true },
      { str: "We propose a new simple architecture,", transform: [12, 0, 0, 12, 10, 60], width: 280, hasEOL: true },
      { str: "the Transformer, based solely on attention.", transform: [12, 0, 0, 12, 10, 46], width: 300, hasEOL: true },
    ]);
    doc._pages[0].getViewport = ({ scale = 1 } = {}) => ({ width: 360 * scale, height: 200 * scale });
    const context = HTMLCanvasElement.prototype.getContext("2d");
    Object.assign(context!, {
      getImageData: (_x: number, _y: number, width: number, height: number) => {
        const data = new Uint8ClampedArray(width * height * 4).fill(255);
        // Ink around the labels, separated from the body above by white space.
        for (let y = 65; y < Math.min(101, height); y++) {
          data.fill(0, (y * width + 20) * 4, (y * width + 270) * 4);
          for (let x = 20; x < 270; x++) data[(y * width + x) * 4 + 3] = 255;
        }
        return { data };
      },
    });
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue("data:image/png;base64,fixture");
    setDoc(doc);
    translateDocument.mockImplementation(async (texts: string[]) => texts.map((t) => `译:${t.slice(0, 8)}`));
    const w = mount(PdfViewer, { props: { src: "asset://paper.pdf", page: 1, translated: true }, attachTo: document.body });
    await settleFrames();
    const requested = (translateDocument.mock.calls[0]?.[0] as string[] | undefined)?.map((t) => t.replace(/\s+/g, " ").trim()) ?? [];
    expect(requested.some((t) => t.includes("700M"))).toBe(false);
    expect(requested.some((t) => t.startsWith("The dominant"))).toBe(true);
    expect(requested.some((t) => t.startsWith("Figure 1:"))).toBe(true);
    expect(requested.some((t) => t.startsWith("We propose"))).toBe(true);
    // and it is not rendered in the reading pane either
    const html = w.find('[data-test="mix-pane"]').text();
    expect(html).not.toContain("700M");
    expect(w.find('[data-test="pane-fig-img"]').exists()).toBe(true);
    w.unmount();
  });

  it("ignores earlier page arrivals and resets both scrollers on page changes", async () => {
    setDoc(makeFakeDoc(2, PARAGRAPHS));
    const streams: Array<(line: TranslatedLine) => void> = [];
    translateDocument.mockImplementation((_texts: string[], onLine: (line: TranslatedLine) => void) =>
      new Promise<string[]>((resolve) => streams.push((line) => {
        onLine(line);
        resolve([line.text]);
      })),
    );
    const w = mount(PdfViewer, { props: { src: "asset://paper.pdf", page: 1, translated: true } });
    await settleFrames();
    const pane = w.get<HTMLElement>(".mix-pane").element;
    const canvasWrap = w.get<HTMLElement>(".canvas-wrap").element;
    pane.scrollTop = 120;
    canvasWrap.scrollTop = 160;
    await w.setProps({ page: 2 });
    await flushPromises();
    expect(streams).toHaveLength(2);
    expect(pane.scrollTop).toBe(0);
    expect(canvasWrap.scrollTop).toBe(0);
    streams[0]({ index: 0, text: "旧页译文" });
    streams[1]({ index: 0, text: "当前页译文" });
    await flushPromises();
    expect(pane.textContent).not.toContain("旧页译文");
    expect(w.get(".mix-zh").text()).toBe("当前页译文");
    w.unmount();
  });

  it("keeps the current document when an earlier document finishes loading last", async () => {
    const oldDoc = makeFakeDoc(4);
    const currentDoc = makeFakeDoc(2);
    let finishOld!: (doc: typeof oldDoc) => void;
    const oldTask = {
      promise: new Promise<typeof oldDoc>((resolve) => { finishOld = resolve; }),
      destroy: vi.fn().mockResolvedValue(undefined),
    };
    mockGetDocument.mockReturnValueOnce(oldTask);
    const w = mount(PdfViewer, { props: { src: "asset://old.pdf", page: 1 } });
    setDoc(currentDoc);
    await w.setProps({ src: "asset://new.pdf" });
    await settleFrames();
    finishOld(oldDoc);
    await settleFrames();
    expect(oldTask.destroy).toHaveBeenCalledOnce();
    expect(oldDoc.getPage).not.toHaveBeenCalled();
    expect(w.vm.getNumPages()).toBe(2);
    w.unmount();
  });

  it("does not paint an earlier page after its text extraction finishes late", async () => {
    const doc = makeFakeDoc(2, PARAGRAPHS);
    let finishText!: (content: { items: object[]; styles: object }) => void;
    const extraction = new Promise<{ items: object[]; styles: object }>((resolve) => { finishText = resolve; });
    const getText = vi.spyOn(doc._pages[0], "getTextContent").mockReturnValue(extraction);
    setDoc(doc);
    translateDocument.mockResolvedValue(["当前页", "当前页第二段"]);
    const w = mount(PdfViewer, { props: { src: "asset://paper.pdf", page: 1, translated: true } });
    await settleFrames();
    expect(getText).toHaveBeenCalledOnce();
    await w.setProps({ page: 2 });
    await flushPromises();
    finishText({ items: [], styles: {} });
    await flushPromises();
    expect(doc._renders.map(({ pageNum }) => pageNum)).toEqual([2]);
    expect(translateDocument).toHaveBeenCalledOnce();
    expect(w.get(".mix-zh").text()).toBe("当前页");
    w.unmount();
  });

  it("preserves reading position and existing translations on same-page refits", async () => {
    setDoc(makeFakeDoc(1, PARAGRAPHS));
    translateDocument.mockResolvedValue(["第一段", "第二段"]);
    const w = mount(PdfViewer, { props: { src: "asset://paper.pdf", page: 1, scale: 1, translated: true } });
    await settleFrames();
    const pane = w.get<HTMLElement>(".mix-pane").element;
    const canvasWrap = w.get<HTMLElement>(".canvas-wrap").element;
    pane.scrollTop = 30;
    canvasWrap.scrollTop = 40;
    await w.setProps({ scale: 1.5 });
    await flushPromises();
    expect(canvasWrap.scrollTop).toBe(60);
    expect(pane.scrollTop).toBe(30);
    await w.setProps({ translated: false });
    await w.setProps({ translated: true });
    expect(w.findAll(".mix-zh").map((line) => line.text())).toEqual(["第一段", "第二段"]);
    expect(translateDocument).toHaveBeenCalledTimes(1);
    w.unmount();
  });

  it("retries only missing translations and keeps successful paragraphs visible", async () => {
    setDoc(makeFakeDoc(1, PARAGRAPHS));
    translateDocument.mockResolvedValueOnce(["第一段", null])
      .mockRejectedValueOnce(new Error("provider unavailable"))
      .mockResolvedValueOnce(["第二段"]);
    const w = mount(PdfViewer, { props: { src: "asset://paper.pdf", page: 1, translated: true } });
    await settleFrames();
    expect(w.get(".mix-status").text()).toContain("有 1 段尚未译出");
    expect(w.get(".mix-zh").text()).toBe("第一段");
    const retry = () => w.get('[data-action="retry-pdf-translation"]').trigger("click");
    await retry();
    await flushPromises();
    expect(w.get(".mix-zh").text()).toBe("第一段");
    await retry();
    await flushPromises();
    const initialTexts = translateDocument.mock.calls[0][0] as string[];
    expect(translateDocument.mock.calls.slice(1).map(([texts]) => texts)).toEqual([[initialTexts[1]], [initialTexts[1]]]);
    expect(w.findAll(".mix-zh").map((line) => line.text())).toEqual(["第一段", "第二段"]);
    expect(w.find(".mix-status").exists()).toBe(false);
    w.unmount();
  });

  it("shows an empty state for a page without extractable text", async () => {
    setDoc(makeFakeDoc(1));
    const w = mount(PdfViewer, { props: { src: "asset://scan.pdf", page: 1, translated: true } });
    await settleFrames();
    expect(w.get(".mix-status").text()).toBe("这一页没有可提取的文字。");
    expect(translateDocument).not.toHaveBeenCalled();
    w.unmount();
  });

  it("does not translate anything while the switch is off", async () => {
    const doc = makeFakeDoc(1, PARAGRAPHS);
    setDoc(doc);
    mount(PdfViewer, { props: { src: "asset://paper.pdf", page: 1 } });
    await flushPromises();
    expect(translateDocument).not.toHaveBeenCalled();
  });
});

describe("PdfViewer translation pane splitter", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => localStorage.clear());

  function mountTranslated() {
    setDoc(makeFakeDoc(1));
    const w = mount(PdfViewer, { props: { src: "asset://book.pdf", page: 1, translated: true } });
    const body = w.get<HTMLElement>(".pdf-body").element;
    vi.spyOn(body, "getBoundingClientRect").mockReturnValue({ left: 100 } as DOMRect);
    Object.defineProperty(body, "clientWidth", { value: 1000, configurable: true });
    return w;
  }

  function pointer(target: EventTarget, type: string, clientX: number) {
    target.dispatchEvent(new PointerEvent(type, { clientX, pointerId: 1, bubbles: true, cancelable: true }));
  }

  it("resizes the pane by dragging the splitter and persists the width", async () => {
    const w = mountTranslated();
    await settleFrames();
    const split = w.find('[data-test="pane-split"]');
    expect(split.exists()).toBe(true);
    const pane = w.find('[data-test="mix-pane"]');
    expect((pane.element as HTMLElement).style.width).toBe("");
    pointer(split.element, "pointerdown", 600);
    // dragging the handle to x=500 gives the pane 1000 - (500 - 100) - 10 = 590px
    pointer(window, "pointermove", 500);
    await settleFrames(1);
    expect((pane.element as HTMLElement).style.width).toBe("590px");
    pointer(window, "pointerup", 500);
    await settleFrames(1);
    expect(localStorage.getItem("matrixstudy.pdf-pane-width")).toBe("590");
  });

  it("clamps the pane to a sane minimum while dragging", async () => {
    const w = mountTranslated();
    await settleFrames();
    const split = w.find('[data-test="pane-split"]');
    pointer(split.element, "pointerdown", 900);
    // handle pushed far right -> pane hits the 300px minimum
    pointer(window, "pointermove", 10000);
    await settleFrames(1);
    const pane = w.find('[data-test="mix-pane"]');
    expect((pane.element as HTMLElement).style.width).toBe("300px");
    pointer(window, "pointerup", 10000);
  });

  it("collapses at the left edge and restores the saved width via the visible control", async () => {
    localStorage.setItem("matrixstudy.pdf-pane-width", "520");
    const w = mountTranslated();
    await settleFrames();
    const split = w.get('[data-test="pane-split"]').element;
    pointer(split, "pointerdown", 570);
    pointer(window, "pointermove", 120);
    pointer(window, "pointerup", 120);
    await flushPromises();

    expect(w.get(".pdf-body").classes()).toContain("source-hidden");
    expect(w.get<HTMLElement>(".canvas-wrap").element.style.display).toBe("none");
    expect(localStorage.getItem("matrixstudy.pdf-pane-width")).toBe("520");

    await w.get(".source-restore").trigger("click");
    expect(w.get<HTMLElement>(".canvas-wrap").element.style.display).not.toBe("none");
    expect(w.get<HTMLElement>(".mix-pane").element.style.width).toBe("520px");
    w.unmount();
  });

  it("reopens the original by dragging the same handle right or entering box selection", async () => {
    const w = mountTranslated();
    await settleFrames();
    const split = w.get('[data-test="pane-split"]').element;
    pointer(split, "pointerdown", 700);
    pointer(window, "pointermove", 100);
    pointer(window, "pointerup", 100);
    await flushPromises();

    pointer(split, "pointerdown", 105);
    pointer(window, "pointermove", 420);
    pointer(window, "pointerup", 420);
    await flushPromises();
    expect(w.get(".pdf-body").classes()).not.toContain("source-hidden");
    expect(w.get<HTMLElement>(".mix-pane").element.style.width).toBe("670px");

    pointer(split, "pointerdown", 420);
    pointer(window, "pointermove", 105);
    pointer(window, "pointerup", 105);
    await flushPromises();
    await w.setProps({ selectionMode: true });
    expect(w.get(".pdf-body").classes()).not.toContain("source-hidden");
    w.unmount();
  });

  it("restores the persisted width on mount and drops it on double click", async () => {
    localStorage.setItem("matrixstudy.pdf-pane-width", "520");
    const w = mountTranslated();
    await settleFrames();
    const pane = w.find('[data-test="mix-pane"]');
    expect((pane.element as HTMLElement).style.width).toBe("520px");
    await w.find('[data-test="pane-split"]').trigger("dblclick");
    expect((pane.element as HTMLElement).style.width).toBe("");
    expect(localStorage.getItem("matrixstudy.pdf-pane-width")).toBe(null);
  });
});
