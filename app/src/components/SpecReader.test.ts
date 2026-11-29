import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import SpecReader from "./SpecReader.vue";

const specHtml = vi.fn();
const resolveAsset = vi.fn();
vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    specHtml: (...a: unknown[]) => specHtml(...a),
    resolveAsset: (...a: unknown[]) => resolveAsset(...a),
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

  it("re-reads the document when the course changes", async () => {
    const w = mountReader();
    await flushPromises();
    await w.setProps({ courseId: "spec-38-321" });
    await flushPromises();
    expect(specHtml).toHaveBeenCalledTimes(2);
  });
});
