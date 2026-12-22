<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { Crepe } from "@milkdown/crepe";
import { editorViewCtx, parserCtx } from "@milkdown/kit/core";
import { imageBlockSchema } from "@milkdown/kit/component/image-block";
import { uploadConfig, type Uploader } from "@milkdown/kit/plugin/upload";
import { $prose } from "@milkdown/kit/utils";
import { NodeSelection } from "@milkdown/prose/state";
import type { Schema, Node as ProseNode } from "@milkdown/kit/prose/model";
import "@milkdown/crepe/theme/common/style.css";
import "@milkdown/crepe/theme/frame.css";
import "katex/dist/katex.min.css";
import { saveDiaryImage, toAssetUrl } from "../api";
import { blobToBase64, imageExtForMime } from "../lib/diary";
import { assetUrlFor, forDisk, forDisplay } from "../lib/diaryMarkdown";
import {
  alignDecorationPlugin,
  altToAttrs,
  attrsToAlt,
  decodeTitle,
  encodeTitle,
  imageSelectionPlugin,
  type ImageAlignValue,
  type ImageSelectionInfo,
} from "../lib/imageAlign";

const props = defineProps<{
  modelValue: string;
  date: string;
  assetsDir: string;
  placeholder?: string;
}>();
const emit = defineEmits<{
  "update:modelValue": [value: string];
  save: [];
  "image-error": [message: string];
}>();

const editorRoot = ref<HTMLElement>();
const ready = ref(false);
const error = ref("");
const imgInfo = ref<ImageSelectionInfo>({ selected: false, align: null, pos: -1 });
let crepe: Crepe | undefined;
let disposed = false;
let lastEmitted = props.modelValue;

const alignOptions: Array<{ value: ImageAlignValue; label: string; title: string }> = [
  { value: "left", label: "左", title: "靠左" },
  { value: "center", label: "中", title: "居中" },
  { value: "right", label: "右", title: "靠右" },
  { value: "wrap-left", label: "环左", title: "浮动到左侧，文字环绕" },
  { value: "wrap-right", label: "环右", title: "浮动到右侧，文字环绕" },
];

/// Saves an image file into the diary `assets/` folder and returns the
/// absolute asset-protocol url the editor should display.
async function uploadFile(file: File): Promise<string> {
  try {
    const imageBase64 = await blobToBase64(file);
    const saved = await saveDiaryImage({
      date: props.date,
      imageBase64,
      ext: imageExtForMime(file.type),
    });
    const absolutePath = assetUrlFor(saved.relativePath, props.assetsDir);
    return absolutePath ? toAssetUrl(absolutePath) : saved.relativePath;
  } catch (err) {
    emit("image-error", String(err));
    throw err;
  }
}

/// Uploader for the paste/drop path (the upload plugin): saves every image
/// file and builds image-block nodes so paste results support resize,
/// caption and alignment right away.
const uploader: Uploader = async (files, schema: Schema) => {
  const blockType = schema.nodes["image-block"] ?? schema.nodes.image;
  if (!blockType) return [];
  const nodes: ProseNode[] = [];
  for (let i = 0; i < files.length; i += 1) {
    const file = files.item(i);
    if (!file || !file.type.startsWith("image/")) continue;
    nodes.push(
      blockType.create({
        src: await uploadFile(file),
        alt: file.name || "图片",
        caption: "",
        ratio: 1,
        align: null,
      }),
    );
  }
  return nodes;
};

/// Extends the stock image-block schema with an `align` attribute. The
/// attribute round-trips through the markdown title field (`align=…`), so
/// disk files stay plain markdown readable by Quiet/Obsidian.
function extendImageBlockSchema(): Parameters<typeof Crepe.prototype.editor.config>[0] {
  return (ctx) => {
    ctx.update(imageBlockSchema.key, (factory) => (innerCtx) => {
      const base = factory(innerCtx);
      return {
        ...base,
        attrs: {
          ...base.attrs,
          align: { default: null, validate: "string|null" },
        },
        parseMarkdown: {
          match: (node) => node.type === "image-block",
          runner: (state, node, type) => {
            const { align, caption } = decodeTitle(
              (node.title as string | null) ?? null,
            );
            const { alt, ratio } = altToAttrs((node.alt as string) ?? "");
            state.addNode(type, { src: node.url, alt, caption, ratio, align });
          },
        },
        toMarkdown: {
          match: (node) => node.type.name === "image-block",
          runner: (state, node) => {
            state.openNode("paragraph");
            state.addNode("image", undefined, undefined, {
              title: encodeTitle(
                node.attrs.caption as string,
                node.attrs.align as ImageAlignValue | null,
              ),
              url: node.attrs.src as string,
              alt: attrsToAlt(
                node.attrs.alt as string | null,
                node.attrs.ratio as string | number,
              ),
            });
            state.closeNode();
          },
        },
      };
    });
  };
}

/// Emits the markdown with references normalised back to relative
/// `assets/…` form — the on-disk format Quiet/Obsidian can read.
function flush(): void {
  if (!crepe) return;
  const markdown = forDisk(crepe.getMarkdown(), props.assetsDir);
  if (markdown === lastEmitted) return;
  lastEmitted = markdown;
  emit("update:modelValue", markdown);
}

function onSaveShortcut(event: KeyboardEvent): void {
  if (
    !(event.metaKey || event.ctrlKey) ||
    event.altKey ||
    event.shiftKey ||
    event.key.toLowerCase() !== "s" ||
    !ready.value ||
    !editorRoot.value?.getClientRects().length
  ) {
    return;
  }
  event.preventDefault();
  if (!event.repeat) emit("save");
}

onMounted(async () => {
  window.addEventListener("keydown", onSaveShortcut);
  try {
    if (!editorRoot.value) return;
    const instance = new Crepe({
      root: editorRoot.value,
      defaultValue: forDisplay(props.modelValue, props.assetsDir),
      features: {
        [Crepe.Feature.Latex]: true,
        [Crepe.Feature.Placeholder]: true,
      },
      featureConfigs: {
        [Crepe.Feature.Latex]: { katexOptions: { trust: false } },
        [Crepe.Feature.Placeholder]: { text: props.placeholder ?? "", mode: "doc" },
        [Crepe.Feature.ImageBlock]: {
          onUpload: uploadFile,
          blockOnUpload: uploadFile,
          inlineOnUpload: uploadFile,
        },
      },
    });
    if (props.assetsDir) {
      instance.editor.config((ctx) => {
        ctx.update(uploadConfig.key, (prev) => ({ ...prev, uploader }));
      });
    }
    instance.editor
      .config(extendImageBlockSchema())
      .use($prose(() => alignDecorationPlugin()))
      .use(
        $prose(() =>
          imageSelectionPlugin((info) => {
            imgInfo.value = info;
          }),
        ),
      );
    await instance.create();
    if (disposed) {
      await instance.destroy();
      return;
    }
    crepe = instance;
    instance.on((listener) => listener.markdownUpdated(() => flush()));
    ready.value = true;
  } catch {
    error.value = "编辑器初始化失败。";
  }
});

onBeforeUnmount(() => {
  disposed = true;
  window.removeEventListener("keydown", onSaveShortcut);
  void crepe?.destroy();
  crepe = undefined;
});

/// Applies an alignment to the selected image-block node (`null` restores
/// the default full-width centered layout).
function setImgAlign(value: ImageAlignValue | null): void {
  const info = imgInfo.value;
  if (!crepe || !info.selected) return;
  crepe.editor.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const selection = view.state.selection;
    if (
      !(selection instanceof NodeSelection) ||
      selection.node.type.name !== "image-block"
    ) {
      return;
    }
    view.dispatch(view.state.tr.setNodeAttribute(selection.from, "align", value));
  });
}

/// Inserts markdown (e.g. the daily recap draft) at the top of the document.
function prependMarkdown(markdown: string): void {
  crepe?.editor.action((ctx) => {
    const view = ctx.get(editorViewCtx);
    const content = ctx.get(parserCtx)(markdown);
    if (!content) return;
    view.dispatch(view.state.tr.insert(0, content.content));
  });
  flush();
}

defineExpose({ ready, prependMarkdown });
</script>

<template>
  <div class="diary-crepe">
    <p v-if="error" role="alert" data-diary-editor-error>{{ error }}</p>
    <div v-if="imgInfo.selected" class="img-align-toolbar" data-diary-img-toolbar>
      <button
        v-for="opt in alignOptions"
        :key="opt.value"
        type="button"
        class="img-align-btn"
        :class="{ active: imgInfo.align === opt.value }"
        :title="opt.title"
        :data-align="opt.value"
        @click="setImgAlign(opt.value)"
      >
        {{ opt.label }}
      </button>
    </div>
    <div ref="editorRoot" data-diary-editor />
  </div>
</template>

<style scoped>
.diary-crepe {
  position: relative;
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--panel);
  overflow: hidden;
}
.diary-crepe:focus-within {
  border-color: var(--accent);
}
.diary-crepe [role="alert"] {
  margin: 8px 12px 0;
  font-size: 12px;
  color: var(--danger);
}
.img-align-toolbar {
  position: absolute;
  top: 8px;
  right: 12px;
  z-index: 30;
  display: flex;
  gap: 2px;
  align-items: center;
  padding: 2px 4px;
  border-radius: 8px;
  background: var(--panel);
  border: 1px solid var(--line);
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.14);
}
.img-align-btn {
  border: 0;
  background: transparent;
  color: var(--text);
  font-size: 12px;
  padding: 3px 8px;
  border-radius: 6px;
  cursor: pointer;
}
.img-align-btn:hover {
  background: var(--bg-elev);
}
.img-align-btn.active {
  background: var(--accent);
  color: #fff;
}
.diary-crepe :deep(.milkdown) {
  --crepe-color-background: var(--panel);
  --crepe-color-surface: var(--bg-elev);
  --crepe-color-on-background: var(--text);
  --crepe-color-on-surface: var(--text);
  --crepe-color-primary: var(--accent);
  --crepe-color-outline: var(--line);
}
.diary-crepe :deep(.ProseMirror) {
  flex: 1;
  min-height: 220px;
  padding: 14px;
  font-size: 14px;
  line-height: 1.7;
  overflow-y: auto;
}
.diary-crepe :deep(img) {
  max-width: 100%;
  border-radius: 8px;
  background: var(--bg-elev);
}

/* 图片块对齐：默认（无 align）由 crepe 主题通栏居中；以下按装饰类覆盖。 */
.diary-crepe :deep(.milkdown-image-block.diary-img-left > .image-wrapper) {
  margin: 0 auto 0 0;
}
.diary-crepe :deep(.milkdown-image-block.diary-img-center > .image-wrapper) {
  margin: 0 auto;
}
.diary-crepe :deep(.milkdown-image-block.diary-img-right > .image-wrapper) {
  margin: 0 0 0 auto;
}
.diary-crepe :deep(.milkdown-image-block.diary-img-wrap-left) {
  float: left;
  max-width: 50%;
  margin: 4px 16px 8px 0;
}
.diary-crepe :deep(.milkdown-image-block.diary-img-wrap-right) {
  float: right;
  max-width: 50%;
  margin: 4px 0 8px 16px;
}
</style>
