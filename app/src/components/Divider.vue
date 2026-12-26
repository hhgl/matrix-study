<script setup lang="ts">
// A draggable splitter between two panes. Resizing math lives in the injected
// split layout; this component only handles pointer drag and renders a restore
// chevron when its pane is collapsed to zero.

import { ref, computed, onBeforeUnmount } from "vue";
import type { SplitLayout, PaneName } from "../composables/useSplitLayout";

const props = defineProps<{
  pane: PaneName;
  layout: SplitLayout;
  /** Current primary-axis size of the container (width for vertical, height
   *  for horizontal), kept up to date by the parent via ResizeObserver. */
  containerSize: number;
}>();

const vertical = computed(() => props.pane !== "bottom");
const collapsed = computed(() => {
  switch (props.pane) {
    case "left":
      return props.layout.leftCollapsed.value;
    case "right":
      return props.layout.rightCollapsed.value;
    case "center":
      return props.layout.centerCollapsed.value;
    case "bottom":
      return props.layout.bottomCollapsed.value;
  }
});

// The center pane has no draggable boundary of its own (it is the remainder
// between left and right); its divider only appears as a floating restore
// strip when the PDF has been dragged to zero. Position it exactly in the
// seam where the left and right dividers meet.
const centerStripStyle = computed(() => ({
  left: `${props.layout.leftWidth.value + 6}px`,
}));

const isCenter = computed(() => props.pane === "center");

const dragging = ref(false);
let startX = 0;
let startY = 0;

function endDrag(e?: PointerEvent) {
  if (!dragging.value) return;
  dragging.value = false;
  if (e) {
    try {
      (e.target as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {
      /* already released */
    }
  }
  props.layout.paneDragging.value = false;
  document.documentElement.classList.remove("pane-dragging");
  document.body.style.cursor = "";
  window.removeEventListener("pointerup", onWindowPointerEnd);
  window.removeEventListener("pointercancel", onWindowPointerEnd);
  window.removeEventListener("blur", onWindowBlur);
}

// Ending on window (not only on the handle) is the safety net for when the
// handle is removed mid-drag (the pane collapses) or pointer capture is lost:
// otherwise the global resize cursor would stay stuck on every pane.
function onWindowPointerEnd() {
  endDrag();
}

function onWindowBlur() {
  endDrag();
}

function onLostCapture() {
  endDrag();
}

function onPointerDown(e: PointerEvent) {
  if (collapsed.value) return;
  if ((e.button ?? 0) !== 0) return;
  // Canceling pointerdown suppresses the compatibility mousedown, which is
  // what starts a native drag-selection in WebKit — without it a drag on the
  // handle paints a selection across the neighbouring pane (the blue wash).
  e.preventDefault();
  dragging.value = true;
  window.getSelection()?.removeAllRanges();
  startX = e.clientX;
  startY = e.clientY;
  (e.target as HTMLElement).setPointerCapture(e.pointerId);
  // Shared via the layout so resize consumers (PDF re-fit) can hold off
  // during the whole drag instead of re-rendering on every move.
  props.layout.paneDragging.value = true;
  document.documentElement.classList.add("pane-dragging");
  document.body.style.cursor = vertical.value ? "col-resize" : "row-resize";
  window.addEventListener("pointerup", onWindowPointerEnd);
  window.addEventListener("pointercancel", onWindowPointerEnd);
  window.addEventListener("blur", onWindowBlur);
}

onBeforeUnmount(() => {
  endDrag();
});

function onPointerMove(e: PointerEvent) {
  if (!dragging.value) return;
  // WebKit can still form a selection range mid-drag even with user-select
  // disabled (the range just contributes no text). Kill it every frame so
  // the ::selection background never gets painted onto the PDF page.
  window.getSelection()?.removeAllRanges();
  const delta = vertical.value ? e.clientX - startX : e.clientY - startY;
  props.layout.applyDelta(props.pane, delta, props.containerSize);
  // Re-anchor so the next move is relative to the current position; this keeps
  // dragging smooth even when applyDelta clamps the value.
  startX = e.clientX;
  startY = e.clientY;
}

function restore() {
  props.layout.restore(props.pane);
}

const chevron = computed(() => {
  switch (props.pane) {
    case "left":
      return "»";
    case "right":
      return "«";
    case "bottom":
      return "▲";
    case "center":
      return "⇤";
  }
});
</script>

<template>
  <!-- Center pane: no drag handle; when collapsed, a floating restore strip
       sits exactly in the seam where the two side panes meet. -->
  <button
    v-if="isCenter && collapsed"
    class="center-restore"
    data-role="restore"
    :style="centerStripStyle"
    title="重新展开 PDF"
    @click="restore"
  >
    <span class="center-chev">⇤</span>
    <span class="center-label">PDF</span>
    <span class="center-chev">⇥</span>
  </button>

  <div
    v-else-if="!isCenter"
    class="divider"
    :class="[vertical ? 'vertical' : 'horizontal', { dragging, collapsed }]"
    data-role="divider"
  >
    <button
      v-if="collapsed"
      class="restore"
      data-role="restore"
      :title="`重新展开${pane === 'bottom' ? '问答区' : pane === 'left' ? '目录' : '视频'}`"
      @click="restore"
    >
      {{ chevron }}
    </button>
    <div
      v-else
      class="handle"
      data-role="handle"
      @pointerdown="onPointerDown"
      @pointermove="onPointerMove"
      @pointerup="endDrag"
      @pointercancel="endDrag"
      @lostpointercapture="onLostCapture"
    />
  </div>
</template>

<style scoped>
.divider {
  position: relative;
  flex-shrink: 0;
  z-index: 5;
}
.divider.vertical {
  width: 6px;
  cursor: col-resize;
}
.divider.horizontal {
  height: 6px;
  cursor: row-resize;
}
.handle {
  width: 100%;
  height: 100%;
  position: relative;
}
/* 每条分隔带中央画一根 1px 细线：分区边界可见，同时保留 6px 拖拽热区。 */
.handle::before {
  content: "";
  position: absolute;
  background: var(--line);
}
.divider.vertical .handle::before {
  top: 0;
  bottom: 0;
  left: 50%;
  width: 1px;
  transform: translateX(-0.5px);
}
.divider.horizontal .handle::before {
  left: 0;
  right: 0;
  top: 50%;
  height: 1px;
  transform: translateY(-0.5px);
}
.divider.vertical:hover .handle,
.divider.vertical.dragging .handle {
  background: var(--accent);
  opacity: 0.35;
}
.divider.horizontal:hover .handle,
.divider.horizontal.dragging .handle {
  background: var(--accent);
  opacity: 0.35;
}
.divider.collapsed {
  background: var(--panel);
  display: flex;
  align-items: center;
  justify-content: center;
}
.divider.vertical.collapsed {
  border-right: 1px solid var(--border);
  width: 18px;
  background: rgba(106, 166, 255, 0.08);
}
.divider.horizontal.collapsed {
  border-top: 1px solid var(--border);
  height: 18px;
  background: rgba(106, 166, 255, 0.08);
}
.restore {
  background: transparent;
  border: none;
  color: var(--accent);
  cursor: pointer;
  font-size: 16px;
  font-weight: 600;
  line-height: 1;
  padding: 0;
  width: 100%;
  height: 100%;
}
.restore:hover {
  color: #fff;
  background: rgba(106, 166, 255, 0.25);
}

/* Floating strip shown in the seam where center collapsed to zero. It is
   positioned absolutely by the parent (.panes must be position:relative). */
.center-restore {
  position: absolute;
  top: 0;
  bottom: 0;
  z-index: 6;
  width: 22px;
  transform: translateX(-50%);
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  background: var(--panel);
  border-left: 1px solid var(--border);
  border-right: 1px solid var(--border);
  color: var(--muted);
  cursor: pointer;
  padding: 0;
  font-size: 11px;
}
.center-restore:hover {
  color: var(--accent);
  background: rgba(106, 166, 255, 0.12);
}
.center-chev {
  font-size: 12px;
  line-height: 1;
}
.center-label {
  writing-mode: vertical-rl;
  letter-spacing: 1px;
  font-size: 10px;
}
</style>
