import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import PdfViewer from "./PdfViewer.vue";

// A fake pdf.js document: 3 pages, each render() records its call.
function makeFakeDoc(numPages: number) {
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
      getTextContent: async () => ({ items: [], styles: {} }),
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

function setDoc(doc: ReturnType<typeof makeFakeDoc>) {
  mockGetDocument.mockReturnValue({ promise: Promise.resolve(doc) });
}

beforeEach(() => {
  mockGetDocument.mockReset();
  // happy-dom returns null for getContext("2d"); provide a minimal stub so the
  // component's render path runs.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    // enough surface for pdf.js page.render — most calls are no-ops in tests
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
    await flushPromises();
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
    await flushPromises();
    const page = w.find(".page").element as HTMLElement;
    // jsdom reports 0 for clientWidth/Height, so the fit falls back to 1.2 × the natural size
    expect(page.style.width).toBe("120px");
    expect(page.style.height).toBe("240px");
    // and the pdf.js scale variables follow the same number
    expect(page.style.getPropertyValue("--total-scale-factor")).toBe("1.2");
  });
});
