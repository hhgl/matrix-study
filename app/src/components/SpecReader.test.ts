import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import SpecReader from "./SpecReader.vue";
import type { TranslatedLine } from "../api";

const specHtml = vi.fn();
const resolveAsset = vi.fn();
const translateDocument = vi.fn();
vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    specHtml: (...a: unknown[]) => specHtml(...a),
    resolveAsset: (...a: unknown[]) => resolveAsset(...a),
    translateDocument: (...a: unknown[]) => translateDocument(...a),
  };
});

/** A trimmed pandoc document: numbered clauses and an Annex paragraph heading. */
const HTML = `
<h1 id="contents">Contents</h1>
<p>1 Scope <a href="#scope">16</a></p>
<h1 id="scope">1 Scope</h1><p>The present document specifies the NR RRC protocol.</p>
<h1 id="general">4 General</h1><p>Architecture.</p>
<h2 id="arch">4.1 Introduction</h2><p>Body of 4.1 with a <b>bold</b> word.</p>
<h3 id="states">4.2.1 RRC states</h3><table><tr><th>State</th></tr></table>
<p class="heading" id="annex-a-informative">Annex A (informative): Guidelines</p>
<h2 id="a1">A.1 Introduction</h2><p>Annex body.</p>
`;

function mountReader(props: Partial<{ courseId: string; anchor: string | null; page: number | null }> = {}) {
  return mount(SpecReader, {
    props: { courseId: "spec-38-331", anchor: null, page: null, ...props },
    attachTo: document.body,
  });
}

describe("SpecReader", () => {
  beforeEach(() => {
    specHtml.mockReset().mockResolvedValue(HTML);
    resolveAsset.mockReset().mockImplementation(async (_kind: string, path: string) => `asset://localhost/${encodeURIComponent(path)}`);
    // jsdom has no layout: scrollIntoView is a no-op we can observe
    Element.prototype.scrollIntoView = vi.fn();
    localStorage.removeItem("matrixstudy.spec.translate");
    translateDocument.mockReset();
  });

  it("points the extracted pictures at the asset protocol", async () => {
    specHtml.mockResolvedValue(`
<h1 id="scope">1 Scope</h1>
<p><img src="media/image1.png" /></p>
<p><img src="media/image10.png" /> and <img src="https://example.org/x.png" alt="external" /></p>
`);
    const w = mountReader();
    await flushPromises();
    // every relative picture is resolved under the course's data/ folder…
    expect(resolveAsset).toHaveBeenCalledWith("spec-media", "data/media/image1.png");
    expect(resolveAsset).toHaveBeenCalledWith("spec-media", "data/media/image10.png");
    // …exactly once per distinct source, and never for absolute URLs
    expect(resolveAsset).toHaveBeenCalledTimes(2);
    const imgs = w.findAll("img").map((i) => i.attributes("src"));
    expect(imgs).toEqual([
      "asset://localhost/data%2Fmedia%2Fimage1.png",
      "asset://localhost/data%2Fmedia%2Fimage10.png",
      "https://example.org/x.png",
    ]);
  });

  it("keeps the document when one picture cannot be resolved", async () => {
    resolveAsset.mockRejectedValueOnce(new Error("file extension not allowed"));
    specHtml.mockResolvedValue(`<p><img src="media/image1.emf" /></p><p>Text</p>`);
    const w = mountReader();
    await flushPromises();
    expect(w.find('[data-role="spec-doc"]').text()).toContain("Text");
    expect(w.find("img").attributes("src")).toBe("media/image1.emf");
  });

  it("renders the spec HTML and reports how many headings it has", async () => {
    const w = mountReader();
    await flushPromises();
    expect(specHtml).toHaveBeenCalledTimes(1);
    const doc = w.find('[data-role="spec-doc"]');
    expect(doc.exists()).toBe(true);
    expect(doc.text()).toContain("The present document specifies the NR RRC protocol");
    expect(doc.find("table").exists()).toBe(true);
    expect(w.emitted("loaded")?.[0]).toEqual([6]);
  });

  it("scrolls to the clause matching a number prefix and flashes it", async () => {
    const w = mountReader({ anchor: "4.2.1" });
    await flushPromises();
    const heading = w.find("#states");
    expect(heading.classes()).toContain("flash");
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledWith(
      expect.objectContaining({ block: "start" }),
    );
  });

  it("follows anchor changes without re-fetching the document", async () => {
    const w = mountReader();
    await flushPromises();
    await w.setProps({ anchor: "4.1" });
    await flushPromises();
    expect(w.find("#arch").classes()).toContain("flash");
    expect(specHtml).toHaveBeenCalledTimes(1);
  });

  it("matches a clause number without jumping to a version banner or a longer number", async () => {
    specHtml.mockResolvedValue(`
      <h1 id="cover">3GPP TS 38.331</h1><h1 id="contents">Contents</h1>
      <h2 id="other">30 Another clause</h2><h1 id="definitions">3 Definitions</h1>`);
    const w = mountReader({ anchor: "3" });
    await flushPromises();
    expect(w.get("#definitions").classes()).toContain("flash");
    expect(w.get("#cover").classes()).not.toContain("flash");
  });

  it("follows a printed directory link on the first click", async () => {
    const w = mountReader();
    await flushPromises();
    await w.get('.toc a[href="#scope"]').trigger("click");
    await flushPromises();
    expect(w.get("#scope").classes()).toContain("flash");
    expect(w.emitted("navigate")?.[0]).toEqual(["1 Scope"]);
  });

  it("matches an unnumbered heading by its title (annex, front matter)", async () => {
    const w = mountReader({ anchor: "Annex A (informative): Guidelines" });
    await flushPromises();
    expect(w.find("#annex-a-informative").classes()).toContain("flash");
    // the banner is split into number + title spans for styling
    expect(w.find("#annex-a-informative .no").text()).toBe("Annex A (informative)");
    expect(w.find("#annex-a-informative .title").text()).toBe("Guidelines");
  });

  it("shows the backend error when the HTML cannot be read", async () => {
    specHtml.mockRejectedValue(new Error("这门课程不是协议：缺少 data/spec.html"));
    const w = mountReader();
    await flushPromises();
    expect(w.find('[data-role="spec-error"]').text()).toContain("缺少 data/spec.html");
    expect(w.find('[data-role="spec-doc"]').exists()).toBe(false);
  });

  it("keeps translation off until the reader asks for it", async () => {
    const w = mountReader();
    await flushPromises();
    expect(translateDocument).not.toHaveBeenCalled();
    expect(w.find('[data-role="zh-line"]').exists()).toBe(false);
    expect(w.find('[data-action="toggle-spec-translate"]').attributes("aria-pressed")).toBe("false");
  });

  it("streams each translated line under its paragraph as it arrives", async () => {
    translateDocument.mockImplementation(async (_texts: string[], onLine: (line: TranslatedLine) => void) => {
      // the model finished line 1 first; line 0 comes later
      onLine({ index: 1, text: "架构。" });
      onLine({ index: 0, text: "本文件规定了 NR RRC 协议。" });
      return ["本文件规定了 NR RRC 协议。", "架构。"];
    });
    const w = mountReader();
    await flushPromises();
    await w.find('[data-action="toggle-spec-translate"]').trigger("click");
    await flushPromises();
    const lines = w.findAll('[data-role="zh-line"]');
    expect(lines.map((l) => l.text())).toContain("本文件规定了 NR RRC 协议。");
    // the Chinese sits under the English paragraph it translates
    const scope = w.find('[data-prose="0"]');
    expect(scope.text()).toContain("The present document specifies");
    expect(scope.find('[data-role="zh-line"]').text()).toBe("本文件规定了 NR RRC 协议。");
    expect(w.find('[data-action="toggle-spec-translate"]').text()).toContain("已译");
    // the document was sent in one request, with the paragraph text only
    expect(translateDocument.mock.calls[0][0]).toContain("The present document specifies the NR RRC protocol.");
  });

  it("translates the bullet items between two paragraphs, not only the paragraphs", async () => {
    specHtml.mockResolvedValue(`
<h1 id="scope">1 Scope</h1><p>The scope of the present document also includes:</p>
<p>- the radio related information transported in a transparent container between source gNB and target gNB upon inter gNB handover;</p>
<p>- the radio related information transported in a transparent container between a source or target gNB and another system upon inter RAT handover.</p>
<p>The RRC protocol is also used to configure the radio interface between an IAB-node and its parent node.</p>
`);
    translateDocument.mockImplementation(async (texts: string[]) => texts.map((t) => `译:${t.slice(0, 10)}`));
    localStorage.setItem("matrixstudy.spec.translate", "1");
    const w = mountReader();
    await flushPromises();
    // the two dash bullets are on the wire together with the paragraphs around them…
    const sent = translateDocument.mock.calls.flatMap((call) => call[0] as string[]);
    expect(sent.map((t) => t.slice(0, 14))).toEqual([
      "The scope of t",
      "the radio rela",
      "the radio rela",
      "The RRC protoc",
    ]);
    // …and each one gets its own Chinese line inside the list item
    const lines = Array.from(w.element.querySelectorAll("[data-role='zh-line']") as NodeListOf<HTMLElement>).map(
      (el) => el.textContent,
    );
    expect(lines).toEqual(["译:The scope ", "译:the radio ", "译:the radio ", "译:The RRC pr"]);
  });

  it("opens on the first clause when translation is on, so the first pass has something to translate", async () => {
    specHtml.mockResolvedValue(`
<header><h1 class="title">3GPP TS 38.331</h1></header><p>V16.22.0</p><p>Technical Specification</p>
<h1 id="foreword"><br />Foreword</h1><p>This Technical Specification has been produced by the 3GPP Organizational Partners.</p>
`);
    translateDocument.mockImplementation(async (texts: string[]) => texts.map((t) => `译:${t.slice(0, 8)}`));
    localStorage.setItem("matrixstudy.spec.translate", "1");
    const scrolled = Element.prototype.scrollIntoView as unknown as ReturnType<typeof vi.fn>;
    scrolled.mockClear();
    mountReader();
    await flushPromises();
    // the reader leaves the cover page and lands on the first real heading
    expect(scrolled).toHaveBeenCalledTimes(1);
    // "Foreword" is front matter and gets a clause-style heading in the tree: either class means "a real heading, not the cover"
    expect((scrolled.mock.instances[0] as HTMLElement).className).toMatch(/front-heading|clause-heading/);
    expect(translateDocument).toHaveBeenCalledTimes(1);
  });

  it("turns translation off and remembers the choice", async () => {
    localStorage.setItem("matrixstudy.spec.translate", "1");
    translateDocument.mockResolvedValue(["本文件规定了 NR RRC 协议。", "架构。"]);
    const w = mountReader();
    await flushPromises();
    expect(w.findAll('[data-role="zh-line"]').length).toBeGreaterThan(0);
    await w.find('[data-action="toggle-spec-translate"]').trigger("click");
    expect(w.findAll('[data-role="zh-line"]').length).toBe(0);
    expect(localStorage.getItem("matrixstudy.spec.translate")).toBe("0");
  });

  it("re-reads the document when the course changes", async () => {
    const w = mountReader();
    await flushPromises();
    await w.setProps({ courseId: "spec-38-321" });
    await flushPromises();
    expect(specHtml).toHaveBeenCalledTimes(2);
  });
});
