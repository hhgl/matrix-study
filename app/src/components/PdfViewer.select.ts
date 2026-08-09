// Pure state machine for the PDF box-select overlay. Lives next to
// PdfViewer.vue so the component can hold an instance via `createBoxSelectState()`,
// but the logic has no DOM/canvas/pdf.js dependencies and is unit-testable in
// isolation.
//
// Lifecycle:
//   idle -> dragging -> pending -> confirmed -> idle (after consumption)
//                 \-> idle           \-> idle (cancel)
//
// `pending` means a drag finished but the user has not yet confirmed; the
// overlay shows a "确认 / 取消" affordance.
//
// Reactivity: the controller wraps the state in a Vue `shallowRef` and exposes
// the underlying value as `state`. We assign a fresh object on every
// transition so Vue's reactivity triggers computed properties that read
// `state`. (Mutating the existing object would not trigger reactivity — we
// could `triggerRef` instead, but assignment is clearer.)

import { shallowRef, type ShallowRef } from "vue";
import type { Rect } from "../lib/pdfCoords";

export type BoxSelectState =
  | { mode: "idle" }
  | {
      mode: "dragging";
      startCssX: number;
      startCssY: number;
      endCssX: number;
      endCssY: number;
    }
  | { mode: "pending"; rect: Rect }
  | { mode: "confirmed"; rect: Rect };

export interface BoxSelectController {
  /** Reactive current state. Read inside Vue `computed` to drive UI. */
  readonly state: ShallowRef<BoxSelectState>;
  beginDrag(cssX: number, cssY: number): void;
  updateDrag(cssX: number, cssY: number): void;
  endDrag(): void;
  confirm(): void;
  cancel(): void;
}

function normalizeRect(
  startX: number,
  startY: number,
  endX: number,
  endY: number,
): Rect {
  return {
    left: Math.min(startX, endX),
    top: Math.min(startY, endY),
    width: Math.abs(endX - startX),
    height: Math.abs(endY - startY),
  };
}

export function createBoxSelectState(): BoxSelectController {
  const state = shallowRef<BoxSelectState>({ mode: "idle" });

  function set(next: BoxSelectState) {
    state.value = next;
  }

  return {
    state,
    beginDrag(cssX, cssY) {
      if (state.value.mode === "dragging") return;
      set({
        mode: "dragging",
        startCssX: cssX,
        startCssY: cssY,
        endCssX: cssX,
        endCssY: cssY,
      });
    },
    updateDrag(cssX, cssY) {
      if (state.value.mode !== "dragging") return;
      const cur = state.value;
      set({
        mode: "dragging",
        startCssX: cur.startCssX,
        startCssY: cur.startCssY,
        endCssX: cssX,
        endCssY: cssY,
      });
    },
    endDrag() {
      if (state.value.mode !== "dragging") return;
      const cur = state.value;
      set({
        mode: "pending",
        rect: normalizeRect(cur.startCssX, cur.startCssY, cur.endCssX, cur.endCssY),
      });
    },
    confirm() {
      if (state.value.mode !== "pending") return;
      set({ mode: "confirmed", rect: state.value.rect });
    },
    cancel() {
      if (state.value.mode === "idle") return;
      set({ mode: "idle" });
    },
  };
}