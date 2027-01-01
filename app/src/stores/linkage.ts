// 联动 store：当前播放的集与时间、当前显示的 PDF 页。
// 播放时 PDF 自动跟随播放头所在的小节；用户手动翻页后暂停跟随，直到下一次显式跳转。

import { defineStore } from "pinia";
import { segmentAt, type Index, type Segment } from "../lib/segmentQuery";

interface State {
  index: Index | null;
  currentEpisodeId: string;
  currentTime: number;
  pdfPage: number;
  activeSection: string;
  /** 用户手动翻页后为 true；下一次跳转时清除。 */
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
    followSuspended: false,
  }),
  actions: {
    bindIndex(index: Index) {
      this.index = index;
      // 换课程 = 播放头清零：旧课程的集在新课程的索引里不存在，
      // 残留会让提问附带 unknown episode（用户 m55324 遇到 p05）。
      this.currentEpisodeId = "";
      this.currentTime = 0;
      this.pdfPage = 0;
      this.activeSection = "";
      this.followSuspended = false;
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
    /** 视频 timeupdate 时调用；未被手动翻页挂起时，播放头跨到新小节就切换 PDF 页。 */
    updateTime(timeSec: number) {
      this.currentTime = timeSec;
      if (this.followSuspended) return;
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
  },
});
