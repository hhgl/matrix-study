// Resizable-pane layout state for the study app. The split math lives here
// (not inside a component) so the resize/collapse rules can be unit-tested
// without a DOM; Divider.vue handles pointer events and calls into it.
//
// Three vertical panes share a measured width:
//   left | center | right
// with two 6px dividers between them. left and right hold explicit widths;
// center is the flexible remainder and can also be dragged to zero. The
// bottom chat pane is a separate vertical split below the three-pane row.
//
// Every pane (including the center PDF) can collapse to zero and be reopened.

import { ref, computed } from "vue";
import type { InjectionKey, Ref } from "vue";

const DIVIDER_WIDTH = 6;
/** Two vertical dividers sit between left/center and center/right. */
const VERTICAL_DIVIDERS = DIVIDER_WIDTH * 2;
/** The horizontal divider above the chat pane is 6px tall. */
const HORIZONTAL_DIVIDER = DIVIDER_WIDTH;
/** Min height kept for the three-pane row when growing the bottom chat pane. */
const TOP_MIN = 120;

export type PaneName = "left" | "center" | "right" | "bottom";

/** Provide/inject seam for the shared pane-drag flag. Components that resize
 *  with the panes (the PDF viewer) inject this to hold their re-renders while
 *  a divider is being dragged, instead of flashing on every pointer move. */
export const PANE_DRAGGING_KEY: InjectionKey<Ref<boolean>> = Symbol("paneDragging");

const DEFAULTS: Record<"left" | "right" | "bottom", number> = {
  left: 280,
  right: 480,
  bottom: 240,
};

function clamp(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(v, max));
}

export function useSplitLayout() {
  // Measured via ResizeObserver on the .panes container (width) and the same
  // row (height, used to bound the bottom chat pane).
  const containerWidth = ref(2000);
  const containerHeight = ref(600);

  /** True while any divider handle is under an active pointer drag. Resize
   *  consumers (the PDF viewer re-fit) watch this to coalesce a whole drag
   *  into one trailing re-render instead of flashing on every move. */
  const paneDragging = ref(false);

  /** Widths the user asked for (drag / collapse / restore). They survive the
   *  window being too narrow to show them, so growing the window gives the
   *  panes back instead of leaving them permanently squeezed. */
  const wantedLeft = ref(DEFAULTS.left);
  const wantedRight = ref(DEFAULTS.right);
  const leftWidth = ref(DEFAULTS.left);
  const rightWidth = ref(DEFAULTS.right);
  const bottomHeight = ref(DEFAULTS.bottom);

  /** Center fills whatever the two side panes and dividers leave. */
  const centerWidth = computed(() =>
    Math.max(
      0,
      containerWidth.value - leftWidth.value - rightWidth.value - VERTICAL_DIVIDERS,
    ),
  );

  const leftCollapsed = computed(() => leftWidth.value === 0);
  const rightCollapsed = computed(() => rightWidth.value === 0);
  const centerCollapsed = computed(() => centerWidth.value === 0);
  const bottomCollapsed = computed(() => bottomHeight.value === 0);

  /** Feed in the measured container size. If the width shrinks below what the
   *  two side panes + dividers need, the overflow is peeled off the sides
   *  (right first, then left) so the layout never overflows. */
  function setContainerSize(width: number, height: number) {
    containerWidth.value = width;
    containerHeight.value = height;
    reflowSides();
  }

  function reflowSides() {
    // Start from what the user wants; only what does not fit is peeled off
    // (right first, then left) so the layout never overflows.
    let left = wantedLeft.value;
    let right = wantedRight.value;
    const overflow = left + right + VERTICAL_DIVIDERS - containerWidth.value;
    if (overflow > 0) {
      const fromRight = Math.min(right, overflow);
      right -= fromRight;
      left = Math.max(0, left - (overflow - fromRight));
    }
    leftWidth.value = left;
    rightWidth.value = right;
  }

  function setLeftWidth(width: number) {
    const max = Math.max(0, containerWidth.value - rightWidth.value - VERTICAL_DIVIDERS);
    wantedLeft.value = clamp(Math.round(width), 0, max);
    reflowSides();
  }

  function setRightWidth(width: number) {
    const max = Math.max(0, containerWidth.value - leftWidth.value - VERTICAL_DIVIDERS);
    wantedRight.value = clamp(Math.round(width), 0, max);
    reflowSides();
  }

  function setBottomHeight(height: number, workspaceHeight: number) {
    // workspaceHeight is the FIXED total height of (top-row + divider + chat).
    // The chat pane can grow up to that minus TOP_MIN (for the top row) minus
    // the divider itself. Because workspaceHeight is constant during a drag
    // (the top row doesn't grow to push the chat back), the chat pane is no
    // longer clamped by its own growing footprint.
    const max = Math.max(0, workspaceHeight - TOP_MIN - HORIZONTAL_DIVIDER);
    bottomHeight.value = clamp(Math.round(height), 0, max);
  }

  /** Drag the left/center boundary. +dx grows left and shrinks center. */
  function dragLeftBoundary(delta: number) {
    setLeftWidth(leftWidth.value + delta);
  }

  /** Drag the center/right boundary. +dx shrinks right and grows center. */
  function dragRightBoundary(delta: number) {
    setRightWidth(rightWidth.value - delta);
  }

  /** Drag the horizontal divider above the chat pane. Dragging up (-dy) grows
   *  the bottom pane; dragging down (+dy) collapses it. workspaceHeight is the
   *  fixed total height of (top-row + divider + chat), passed in by the
   *  parent so the bottom pane can grow up to nearly the whole workspace. */
  function dragBottom(delta: number, workspaceHeight: number) {
    setBottomHeight(bottomHeight.value - delta, workspaceHeight);
  }

  /** Divider.vue entry point: dispatches a pointer delta to the right boundary. */
  function applyDelta(name: PaneName, delta: number, containerSize: number) {
    switch (name) {
      case "left":
        dragLeftBoundary(delta);
        break;
      case "right":
        dragRightBoundary(delta);
        break;
      case "bottom":
        dragBottom(delta, containerSize);
        break;
      case "center":
        // The center has no divider of its own; it is reopened via restore().
        break;
    }
  }

  function restore(name: PaneName) {
    switch (name) {
      case "left":
        setLeftWidth(DEFAULTS.left);
        break;
      case "right":
        setRightWidth(DEFAULTS.right);
        break;
      case "center":
        // Reset both sides so the center gets its default remainder back.
        setLeftWidth(DEFAULTS.left);
        setRightWidth(DEFAULTS.right);
        break;
      case "bottom":
        setBottomHeight(DEFAULTS.bottom, containerHeight.value);
        break;
    }
  }

  function collapsed(name: PaneName): boolean {
    switch (name) {
      case "left":
        return leftCollapsed.value;
      case "right":
        return rightCollapsed.value;
      case "center":
        return centerCollapsed.value;
      case "bottom":
        return bottomCollapsed.value;
    }
  }

  function toggle(name: PaneName) {
    if (collapsed(name)) {
      restore(name);
      return;
    }
    switch (name) {
      case "left":
        setLeftWidth(0);
        break;
      case "right":
        setRightWidth(0);
        break;
      case "center":
        // Absorb the whole center into the left pane (right stays put).
        setLeftWidth(containerWidth.value - rightWidth.value - VERTICAL_DIVIDERS);
        break;
      case "bottom":
        setBottomHeight(0, containerHeight.value);
        break;
    }
  }

  return {
    containerWidth,
    containerHeight,
    paneDragging,
    leftWidth,
    centerWidth,
    rightWidth,
    bottomHeight,
    leftCollapsed,
    centerCollapsed,
    rightCollapsed,
    bottomCollapsed,
    setContainerSize,
    dragLeftBoundary,
    dragRightBoundary,
    dragBottom,
    applyDelta,
    restore,
    toggle,
  };
}

export type SplitLayout = ReturnType<typeof useSplitLayout>;
