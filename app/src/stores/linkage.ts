// Three-pane linkage store: which episode/time is playing and which PDF page
// is shown. It owns the "follow mode" rule: while following, the PDF page
// tracks the segment under the playhead; a manual page flip suspends follow
// until the user jumps/seeks again.

import { defineStore } from "pinia";
import { segmentAt, type Index, type Segment } from "../lib/segmentQuery";

interface State {
  index: Index | null;
  currentEpisodeId: string;
  currentTime: number;
  pdfPage: number;
  activeSection: string;
  followMode: boolean;
  /** Temporarily true after the user manually flips the PDF; cleared on jump. */
  followSuspended: boolean;
}

function segmentFor(
  index: Index | null,
  episodeId: string,
  time: number,
): Segment | undefined {
  const ep = index?.episodes.find((e) => e.id === episodeId);
  if (!ep) return undefined;
  return segmentAt(ep.segments, time);
}

export const useLinkageStore = defineStore("linkage", {
  state: (): State => ({
    index: null,
    currentEpisodeId: "",
    currentTime: 0,
    pdfPage: 0,
    activeSection: "",
    followMode: true,
    followSuspended: false,
  }),
  actions: {
    bindIndex(index: Index) {
      this.index = index;
    },
    /** Programmatic jump (clicking the index tree): sets episode/time and the
     *  matching PDF page, always resuming follow. */
    jumpTo(episodeId: string, timeSec: number, pdfPage?: number) {
      this.currentEpisodeId = episodeId;
      this.currentTime = timeSec;
      this.followSuspended = false;
      const seg = segmentFor(this.index, episodeId, timeSec);
      this.pdfPage = pdfPage ?? seg?.pdfPage ?? this.pdfPage;
      this.activeSection = seg?.section ?? "";
    },
    /** Called on the video's timeupdate event. While following (and not
     *  suspended by a manual flip), updates the PDF page when the segment
     *  under the playhead changes. */
    updateTime(timeSec: number) {
      this.currentTime = timeSec;
      if (!this.followMode || this.followSuspended) return;
      const seg = segmentFor(this.index, this.currentEpisodeId, timeSec);
      if (seg) {
        if (seg.section !== this.activeSection) {
          this.activeSection = seg.section;
          this.pdfPage = seg.pdfPage;
        }
      }
    },
    /** The user manually turned a PDF page or scrolled: stop auto-following
     *  until the next explicit jump. */
    suspendFollow() {
      this.followSuspended = true;
    },
    /** Manual page flip from the PDF viewer. */
    setPdfPage(page: number) {
      this.pdfPage = page;
      this.followSuspended = true;
    },
    toggleFollowMode() {
      this.followMode = !this.followMode;
      if (this.followMode) this.followSuspended = false;
    },
  },
});
