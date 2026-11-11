<script setup lang="ts">
// Transcript panel that hangs in the letterbox area under the video. Shows a
// rolling window of lines with the current one highlighted, so the panel uses
// the space the 16:9 video leaves free instead of covering the picture.
import { computed, nextTick, ref, watch } from "vue";
import { lineAt, type SubtitleLine } from "../lib/subtitles";

const props = defineProps<{
  lines: SubtitleLine[];
  time: number;
  visible: boolean;
}>();
const emit = defineEmits<{ (e: "seek", t: number): void }>();

const WINDOW_BEFORE = 2;
const WINDOW_AFTER = 4;

const listRef = ref<HTMLElement | null>(null);

const currentIndex = computed(() => {
  const line = lineAt(props.lines, props.time);
  if (!line) return -1;
  return props.lines.indexOf(line);
});

const windowLines = computed(() => {
  if (!props.lines.length) return [];
  const idx = currentIndex.value < 0 ? 0 : currentIndex.value;
  const start = Math.max(0, idx - WINDOW_BEFORE);
  const end = Math.min(props.lines.length, idx + WINDOW_AFTER + 1);
  return props.lines.slice(start, end).map((line, i) => ({ line, index: start + i }));
});

const activeIndex = computed(() => currentIndex.value);

// Keep the highlighted line visible while playing.
watch(activeIndex, async () => {
  await nextTick();
  const el = listRef.value?.querySelector<HTMLElement>("[data-active='true']");
  el?.scrollIntoView({ block: "nearest" });
});

function formatClock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const m = Math.floor(s / 60);
  const h = Math.floor(m / 60);
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m % 60)}:${pad(s % 60)}` : `${pad(m)}:${pad(s % 60)}`;
}
</script>

<template>
  <div v-if="visible" class="subtitle-panel" data-role="subtitle-panel">
    <div ref="listRef" class="lines" data-role="subtitle-lines">
      <button
        v-for="item in windowLines"
        :key="item.index"
        type="button"
        class="line"
        :class="{ current: item.index === activeIndex, past: item.index < activeIndex }"
        :data-active="item.index === activeIndex"
        :data-line-index="item.index"
        :title="`跳到 ${formatClock(item.line.start)}`"
        @click="emit('seek', item.line.start)"
      >
        <span class="ts">{{ formatClock(item.line.start) }}</span>
        <span class="text">{{ item.line.text }}</span>
      </button>
      <div v-if="!windowLines.length" class="empty">这一集还没有字幕</div>
    </div>
  </div>
</template>

<style scoped>
.subtitle-panel {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  max-height: 46%;
  display: flex;
  justify-content: flex-end;
  pointer-events: none;
}
.lines {
  pointer-events: auto;
  width: 100%;
  max-height: 100%;
  overflow-y: auto;
  padding: 8px 12px 10px;
  background: linear-gradient(to top, rgba(8, 10, 14, 0.92), rgba(8, 10, 14, 0.55));
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.line {
  display: grid;
  grid-template-columns: 54px 1fr;
  gap: 8px;
  padding: 3px 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: rgba(226, 232, 240, 0.62);
  font: inherit;
  font-size: 13px;
  line-height: 1.45;
  text-align: left;
  cursor: pointer;
}
.line:hover {
  background: rgba(255, 255, 255, 0.08);
}
.line.past {
  opacity: 0.55;
}
.line.current {
  color: #fff;
  background: rgba(37, 99, 235, 0.28);
  font-size: 15px;
  font-weight: 600;
}
.ts {
  color: rgba(148, 163, 184, 0.75);
  font-variant-numeric: tabular-nums;
  font-size: 12px;
  padding-top: 2px;
}
.line.current .ts {
  color: #93c5fd;
}
.text {
  white-space: pre-wrap;
}
.empty {
  color: rgba(148, 163, 184, 0.7);
  font-size: 12px;
  padding: 6px;
}
</style>
