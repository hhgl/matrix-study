/// 图片块（milkdown crepe image-block）的对齐扩展。
///
/// 对齐值不新增存储格式：写进 markdown 图片语法的 title 字段，形如
/// `![截图|1.50](assets/a.png "align=right 图说")`。Quiet/Obsidian 等外部
/// 阅读器会把它当普通图片处理（title 变成悬停提示），无损兼容。
///
/// 尺寸（ratio）编解码复刻 @milkdown/components image-block 的内部实现——
/// 那份代码未导出，只能按源码重写，格式必须逐字节一致才能互通。

import {
  Decoration,
  DecorationSet,
  type EditorView,
} from "@milkdown/prose/view";
import {
  NodeSelection,
  Plugin,
  PluginKey,
  type EditorState,
} from "@milkdown/prose/state";
import type { Node as ProseNode } from "@milkdown/prose/model";

export type ImageAlignValue =
  | "left"
  | "center"
  | "right"
  | "wrap-left"
  | "wrap-right";

export const IMAGE_ALIGN_VALUES: readonly ImageAlignValue[] = [
  "left",
  "center",
  "right",
  "wrap-left",
  "wrap-right",
];

export const IMAGE_BLOCK_NODE = "image-block";

const ALIGN_TITLE_RE =
  /^align=(left|center|right|wrap-left|wrap-right)(?:\s+(.*))?$/;

/// `("图说", "right") → "align=right 图说"`；无对齐时退回普通 title。
export function encodeTitle(
  caption: string,
  align: ImageAlignValue | null,
): string | null {
  if (!align) return caption || null;
  return caption ? `align=${align} ${caption}` : `align=${align}`;
}

export function decodeTitle(title: string | null): {
  align: ImageAlignValue | null;
  caption: string;
} {
  if (!title) return { align: null, caption: "" };
  const m = ALIGN_TITLE_RE.exec(title);
  if (!m) return { align: null, caption: title };
  return { align: m[1] as ImageAlignValue, caption: m[2] ?? "" };
}

// ---- ratio 编解码（与 @milkdown/components image-block 逐字节一致）----

const DEFAULT_RATIO = 1;
const WRITTEN_DEFAULT_RATIO = DEFAULT_RATIO.toFixed(2);
const WHOLE_ALT_RATIO = /^\d+\.\d+$/;
const WRITTEN_RATIO = /^\d+\.\d{2}$/;

function formatRatio(ratio: number): string | null {
  const formatted = ratio.toFixed(2);
  return WRITTEN_RATIO.test(formatted) && Number(formatted) > 0
    ? formatted
    : null;
}

export interface ImageBlockAlt {
  alt: string | null;
  ratio: number;
}

export function parseImageBlockAlt(value: string): ImageBlockAlt {
  if (WHOLE_ALT_RATIO.test(value)) {
    const written = formatRatio(Number(value));
    return {
      alt: null,
      ratio: written === null ? DEFAULT_RATIO : Number(written),
    };
  }
  const index = value.lastIndexOf("|");
  if (index !== -1) {
    const suffix = value.slice(index + 1);
    if (WRITTEN_RATIO.test(suffix) && formatRatio(Number(suffix)) !== null) {
      return { alt: value.slice(0, index), ratio: Number(suffix) };
    }
  }
  return { alt: value, ratio: DEFAULT_RATIO };
}

export function serializeImageBlockAlt({
  alt,
  ratio,
}: ImageBlockAlt): string {
  const written = formatRatio(ratio) ?? WRITTEN_DEFAULT_RATIO;
  if (alt === null) return written;
  if (written !== WRITTEN_DEFAULT_RATIO) return `${alt}|${written}`;
  return parseImageBlockAlt(alt).alt === alt
    ? alt
    : `${alt}|${WRITTEN_DEFAULT_RATIO}`;
}

/// markdown alt 字段 ↔ 节点 attrs（编辑器节点里 ratio 可能为字符串）。
export function attrsToAlt(alt: string | null, ratio: string | number): string {
  return serializeImageBlockAlt({ alt, ratio: Number.parseFloat(String(ratio)) });
}

export function altToAttrs(value: string): {
  alt: string | null;
  ratio: number;
} {
  return parseImageBlockAlt(value);
}

// ---- 对齐装饰：给 image-block 的 host DOM 加 diary-img-<align> class ----

export function imageAlignDecorations(doc: ProseNode): DecorationSet {
  const decorations: Decoration[] = [];
  doc.descendants((node: ProseNode, pos: number) => {
    if (node.type.name === IMAGE_BLOCK_NODE) {
      const align = node.attrs["align"] as ImageAlignValue | null;
      if (align) {
        decorations.push(
          Decoration.node(pos, pos + node.nodeSize, {
            class: `diary-img-${align}`,
          }),
        );
      }
    }
    return true;
  });
  return DecorationSet.create(doc, decorations);
}

const alignDecorationKey = new PluginKey<DecorationSet>("diary-image-align");

export function alignDecorationPlugin(): Plugin {
  return new Plugin({
    key: alignDecorationKey,
    state: {
      init: (_, state) => imageAlignDecorations(state.doc),
      apply: (tr, prev) =>
        tr.docChanged ? imageAlignDecorations(tr.doc) : prev.map(tr.mapping, tr.doc),
    },
    props: {
      decorations: (state) => alignDecorationKey.getState(state) ?? DecorationSet.empty,
    },
  });
}

// ---- 选中上报：当前选区是否为 image-block（供工具条显隐与高亮）----

export interface ImageSelectionInfo {
  selected: boolean;
  align: ImageAlignValue | null;
  pos: number;
}

export function imageSelectionPlugin(
  onChange: (info: ImageSelectionInfo) => void,
): Plugin {
  let last: ImageSelectionInfo | undefined;
  const compute = (state: EditorState): ImageSelectionInfo => {
    const selection = state.selection;
    if (
      selection instanceof NodeSelection &&
      selection.node.type.name === IMAGE_BLOCK_NODE
    ) {
      return {
        selected: true,
        align:
          (selection.node.attrs["align"] as ImageAlignValue | null) ?? null,
        pos: selection.from,
      };
    }
    return { selected: false, align: null, pos: -1 };
  };
  const report = (state: EditorState, force = false): void => {
    const info = compute(state);
    if (
      force ||
      !last ||
      info.selected !== last.selected ||
      info.align !== last.align ||
      info.pos !== last.pos
    ) {
      last = info;
      onChange(info);
    }
  };
  return new Plugin({
    key: new PluginKey("diary-image-align-toolbar"),
    view(view: EditorView) {
      report(view.state, true);
      return {
        update(v: EditorView) {
          report(v.state);
        },
        destroy() {
          if (last?.selected) {
            last = { selected: false, align: null, pos: -1 };
            onChange({ selected: false, align: null, pos: -1 });
          }
        },
      };
    },
  });
}
