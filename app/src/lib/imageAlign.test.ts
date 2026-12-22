import { describe, expect, it } from "vitest";
import { Schema } from "@milkdown/prose/model";
import { EditorState, NodeSelection, TextSelection } from "@milkdown/prose/state";
import {
  alignDecorationPlugin,
  decodeTitle,
  encodeTitle,
  IMAGE_ALIGN_VALUES,
  imageSelectionPlugin,
  parseImageBlockAlt,
  serializeImageBlockAlt,
} from "./imageAlign";

const schema = new Schema({
  nodes: {
    doc: { content: "block+" },
    paragraph: { group: "block", content: "text*" },
    text: { group: "inline" },
    "image-block": {
      group: "block",
      atom: true,
      attrs: {
        src: { default: "" },
        alt: { default: null },
        caption: { default: "" },
        ratio: { default: 1 },
        align: { default: null },
      },
      toDOM: () => ["img", { "data-type": "image-block" }],
      parseDOM: [
        {
          tag: "img[data-type='image-block']",
          getAttrs: () => ({}),
        },
      ],
    },
  },
});

function block(attrs: Record<string, unknown>) {
  return schema.nodes["image-block"].create(attrs);
}

describe("encodeTitle / decodeTitle", () => {
  it("returns the caption unchanged when align is null", () => {
    expect(encodeTitle("", null)).toBeNull();
    expect(encodeTitle("图说", null)).toBe("图说");
  });

  it("encodes align as an align= prefix on the title", () => {
    expect(encodeTitle("", "right")).toBe("align=right");
    expect(encodeTitle("图说", "wrap-left")).toBe("align=wrap-left 图说");
  });

  it("decodes plain titles back to no align", () => {
    expect(decodeTitle(null)).toEqual({ align: null, caption: "" });
    expect(decodeTitle("图说")).toEqual({ align: null, caption: "图说" });
    expect(decodeTitle("align= 1.5")).toEqual({ align: null, caption: "align= 1.5" });
  });

  it("round-trips align and caption", () => {
    for (const align of IMAGE_ALIGN_VALUES) {
      const title = encodeTitle("图说", align);
      expect(decodeTitle(title)).toEqual({ align, caption: "图说" });
      const bare = encodeTitle("", align);
      expect(decodeTitle(bare)).toEqual({ align, caption: "" });
    }
  });
});

describe("ratio codec (mirrors @milkdown/components image-block)", () => {
  it("parses ratio-only alt", () => {
    expect(parseImageBlockAlt("1.50")).toEqual({ alt: null, ratio: 1.5 });
    expect(parseImageBlockAlt("1.00")).toEqual({ alt: null, ratio: 1 });
    expect(parseImageBlockAlt("0.10")).toEqual({ alt: null, ratio: 0.1 });
    // "0.00" fails the >0 check → falls back to the default ratio
    expect(parseImageBlockAlt("0.00")).toEqual({ alt: null, ratio: 1 });
  });

  it("parses alt|ratio pairs and plain alts", () => {
    expect(parseImageBlockAlt("截图|0.75")).toEqual({ alt: "截图", ratio: 0.75 });
    expect(parseImageBlockAlt("截图")).toEqual({ alt: "截图", ratio: 1 });
    expect(parseImageBlockAlt("a|b")).toEqual({ alt: "a|b", ratio: 1 });
  });

  it("serializes ratio-only and alt|ratio forms", () => {
    expect(serializeImageBlockAlt({ alt: null, ratio: 1.5 })).toBe("1.50");
    expect(serializeImageBlockAlt({ alt: null, ratio: 1 })).toBe("1.00");
    expect(serializeImageBlockAlt({ alt: "截图", ratio: 0.75 })).toBe("截图|0.75");
    expect(serializeImageBlockAlt({ alt: "截图", ratio: 1 })).toBe("截图");
    // alt that itself ends in a ratio-looking suffix needs an explicit default
    expect(serializeImageBlockAlt({ alt: "a|1.00", ratio: 1 })).toBe("a|1.00|1.00");
  });

  it("round-trips through the markdown alt string", () => {
    for (const ratio of [1, 1.5, 0.75, 2.25]) {
      const alt = serializeImageBlockAlt({ alt: "截图", ratio });
      const back = parseImageBlockAlt(alt);
      expect(back).toEqual({ alt: "截图", ratio });
    }
  });
});

describe("alignDecorationPlugin", () => {
  function decoClasses(
    state: ReturnType<typeof EditorState.create>,
    plugin: ReturnType<typeof alignDecorationPlugin>,
  ): string[] {
    return (plugin.getState(state)?.find() ?? []).map(
      (deco: { type: { attrs: { class?: string } } }) =>
        deco.type.attrs.class as string,
    );
  }

  it("adds a diary-img-<align> class decoration on aligned image blocks", () => {
    const plugin = alignDecorationPlugin();
    const state = EditorState.create({
      schema,
      doc: schema.nodes.doc.create(null, [
        block({ src: "assets/a.png", align: "wrap-right" }),
      ]),
      plugins: [plugin],
    });
    expect(decoClasses(state, plugin)).toEqual(["diary-img-wrap-right"]);
  });

  it("adds no decoration for unaligned image blocks", () => {
    const plugin = alignDecorationPlugin();
    const state = EditorState.create({
      schema,
      doc: schema.nodes.doc.create(null, [block({ src: "assets/a.png" })]),
      plugins: [plugin],
    });
    expect(decoClasses(state, plugin)).toEqual([]);
  });
});

describe("imageSelectionPlugin", () => {
  const info0 = { selected: false, align: null, pos: -1 };

  function drive(states: ReturnType<typeof EditorState.create>[]) {
    const seen: Array<{ selected: boolean; align: string | null; pos: number }> = [];
    const plugin = imageSelectionPlugin((info) => seen.push(info));
    const viewFn = plugin.spec.view as unknown as
      | ((view: never) => { update: (view: never) => void } | undefined)
      | undefined;
    const handle = viewFn?.({ state: states[0] } as never);
    const updates = handle ? [handle] : [];
    for (let i = 1; i < states.length; i += 1) {
      updates[0]?.update({ state: states[i] } as never);
    }
    return seen;
  }

  it("reports selected align and pos when the selection is an image block", () => {
    const doc = schema.nodes.doc.create(null, [
      schema.nodes.paragraph.create(null, schema.text("hi")),
      block({ src: "assets/a.png", align: "center" }),
    ]);
    const base = EditorState.create({ schema, doc });
    const pos = 4; // paragraph 0..3, image-block 3..4 → selection inside at 4
    const selected = base.apply(
      base.tr.setSelection(NodeSelection.create(base.doc, pos)),
    );
    expect(drive([base, selected])).toEqual([
      info0,
      { selected: true, align: "center", pos },
    ]);
  });

  it("does not repeat reports for plain text selections", () => {
    const doc = schema.nodes.doc.create(null, [
      schema.nodes.paragraph.create(null, schema.text("hi")),
    ]);
    const base = EditorState.create({ schema, doc });
    const textSelected = base.apply(
      base.tr.setSelection(TextSelection.create(base.doc, 1)),
    );
    expect(drive([base, textSelected])).toEqual([info0]);
  });
});
