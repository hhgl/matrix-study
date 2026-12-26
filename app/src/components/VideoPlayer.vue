<script setup lang="ts">
// Right pane: HTML5 video. The parent (linkage store) owns the current time
// and playing state. We seek the element when an external jump moves the time
// far from the playhead, but emit timeupdate for ordinary playback so the
// parent can follow without feeding back into a seek loop.

import { ref, watch, onMounted, onBeforeUnmount } from "vue";
import { trace, reportError } from "../lib/frontendLog";
import { captureVideoFrame } from "../lib/captureVideoFrame";
import { isOnlineVideo } from "../lib/videoSource";

const props = defineProps<{
  src: string;
  currentTime: number;
  playing: boolean;
  playbackRate?: number;
}>();
const emit = defineEmits<{
  (e: "timeupdate", t: number): void;
  (e: "metadata", size: { width: number; height: number }): void;
  (e: "pause"): void;
  (e: "play"): void;
}>();

const videoRef = ref<HTMLVideoElement | null>(null);

// Expose the underlying element and a frame-capture helper so the parent's
// "screenshot" button can grab the current frame as a PNG.
defineExpose({
  getVideo: () => videoRef.value,
  captureFrame: () => (videoRef.value ? captureVideoFrame(videoRef.value) : Promise.reject(new Error("视频未就绪"))),
  /// WKWebView 在 display:none → 恢复后视频渲染层不刷新（黑屏，声音正常）。
  /// 强制视频层重新合成：合成层抖动 + currentTime 微移触发解码器重送帧。
  repaint: () => {
    const video = videoRef.value;
    if (!video || video.readyState < 2) return;
    if (video.paused) {
      // 暂停态：解码器不送帧，currentTime 微移无效。play/pause 抖动强制送一帧。
      const t = video.currentTime;
      void video
        .play()
        .then(() => {
          video.pause();
          video.currentTime = t;
        })
        .catch(() => {});
      return;
    }
    const t = video.currentTime;
    video.style.transform = "translateZ(0)";
    void video.offsetWidth; // flush style
    video.currentTime = Math.max(0, t - 0.04);
    requestAnimationFrame(() => {
      video.style.transform = "";
    });
  },
});
// Ignore the next timeupdate after a programmatic seek so we don't echo it.
let suppressTimeupdate = false;
const SEEK_TOLERANCE = 0.5;

function onTimeUpdate() {
  if (suppressTimeupdate) {
    suppressTimeupdate = false;
    return;
  }
  emit("timeupdate", videoRef.value?.currentTime ?? 0);
}

function onLoadedMetadata() {
  const v = videoRef.value;
  if (!v) return;
  trace(
    `video loaded: ${v.videoWidth}x${v.videoHeight} duration=${v.duration}s src=${v.currentSrc.slice(0, 60)}`,
  );
  // Let the parent size the subtitle row from the real aspect ratio.
  emit("metadata", { width: v.videoWidth, height: v.videoHeight });
  // If the parent asked us to be at a different time before metadata was
  // available, the earlier `v.currentTime = t` assignment was ignored by the
  // browser (setting currentTime before metadata loads is a no-op). Re-apply
  // it now that the element has a duration.
  const target = props.currentTime;
  if (Math.abs(v.currentTime - target) > SEEK_TOLERANCE) {
    suppressTimeupdate = true;
    v.currentTime = target;
  }
}

function onVideoError() {
  const v = videoRef.value;
  const err = v?.error;
  const code = err ? err.code : -1;
  reportError(
    "video",
    `failed to load video (code=${code}): ${v?.currentSrc ?? props.src}`,
  );
}

onMounted(() => {
  const v = videoRef.value;
  if (!v) return;
  // apply initial play state after the element has a src
  if (props.playing) void v.play().catch(() => {});
});

watch(
  () => props.currentTime,
  (t) => {
    const v = videoRef.value;
    if (!v) return;
    if (Math.abs(v.currentTime - t) > SEEK_TOLERANCE) {
      suppressTimeupdate = true;
      v.currentTime = t;
    }
  },
);

watch(
  () => props.playing,
  (playing) => {
    const v = videoRef.value;
    if (!v) return;
    if (playing) void v.play().catch(() => {});
    else v.pause();
  },
);

watch(
  () => props.playbackRate,
  (rate) => {
    if (videoRef.value && rate) videoRef.value.playbackRate = rate;
  },
);

onBeforeUnmount(() => {
  // nothing to clean up beyond element removal
});
</script>

<template>
  <div class="video-player">
    <video
      ref="videoRef"
      :crossorigin="isOnlineVideo(src) ? undefined : 'anonymous'"
      :src="src"
      controls
      playsinline
      preload="metadata"
      @timeupdate="onTimeUpdate"
      @loadedmetadata="onLoadedMetadata"
      @error="onVideoError"
      @pause="$emit('pause')"
      @play="$emit('play')"
    />
  </div>
</template>

<style scoped>
.video-player {
  flex: 1;
  min-height: 0;
  background: #000;
  display: flex;
}
video {
  width: 100%;
  height: 100%;
  object-fit: contain;
}
</style>
