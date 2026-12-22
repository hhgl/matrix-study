/** Views that hide the main pane (video included) via `v-show` in App.vue.
 *  The player stays mounted there, so playback must be paused explicitly. */
export function mainPaneHidden(view: string): boolean {
  return view === "topics" || view === "research" || view === "diary";
}
