<script setup lang="ts">
import { computed } from "vue";
import { layoutMindMap, parseMindMap } from "../lib/studio";
import { renderMarkdown } from "../lib/renderMarkdown";

const props = defineProps<{ markdown: string }>();

const layout = computed(() => layoutMindMap(parseMindMap(props.markdown)));
const fallback = computed(() => renderMarkdown(props.markdown));

function nodeHtml(text: string): string {
  return renderMarkdown(text).replace(/^<p>/, "").replace(/<\/p>\s*$/, "");
}

const paths = computed(() => {
  const byId = new Map(layout.value.nodes.map((node) => [node.id, node]));
  return layout.value.edges.flatMap((edge) => {
    const parent = byId.get(edge.from);
    const child = byId.get(edge.to);
    if (!parent || !child) return [];
    const x1 = parent.x + parent.width;
    const y1 = parent.y;
    const x2 = child.x;
    const y2 = child.y;
    const mid = (x1 + x2) / 2;
    return [`M ${x1} ${y1} C ${mid} ${y1}, ${mid} ${y2}, ${x2} ${y2}`];
  });
});
</script>

<template>
  <div class="mindmap" data-role="mindmap">
    <div v-if="!layout.nodes.length" class="mm-fallback" v-html="fallback" />
    <div v-else class="mm-scroll">
      <div
        class="mm-canvas"
        :style="{ width: `${layout.width}px`, height: `${layout.height}px` }"
      >
        <svg class="mm-lines" :width="layout.width" :height="layout.height" aria-hidden="true">
          <path v-for="(d, index) in paths" :key="index" :d="d" />
        </svg>
        <div
          v-for="node in layout.nodes"
          :key="node.id"
          class="mm-node"
          :class="`mm-depth-${Math.min(node.depth, 3)}`"
          :style="{
            left: `${node.x}px`,
            top: `${node.y - node.height / 2}px`,
            width: `${node.width}px`,
            minHeight: `${node.height}px`,
          }"
          :title="node.text"
          v-html="nodeHtml(node.text)"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
.mindmap { overflow: auto; max-height: 66vh; }
.mm-scroll { overflow: auto; max-height: 66vh; padding-bottom: 8px; }
.mm-canvas { position: relative; }
.mm-lines { position: absolute; inset: 0; pointer-events: none; }
.mm-lines path { fill: none; stroke: #b9c6db; stroke-width: 1.5; }
.mm-node {
  position: absolute;
  box-sizing: border-box;
  padding: 6px 10px;
  border: 1px solid #c7d4e8;
  border-radius: 8px;
  background: var(--panel, #fff);
  font-size: 12px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}
.mm-node :deep(p) { margin: 0; }
.mm-depth-0 { background: #1f6feb; border-color: #1f6feb; color: #fff; font-weight: 600; }
.mm-depth-1 { background: #eef4ff; }
.mm-fallback :deep(p:first-child) { margin-top: 0; }
</style>
