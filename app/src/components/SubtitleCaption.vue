<script setup lang="ts">
// Overlay subtitle at the bottom of the video, synced to the playhead. Two lines
// are shown when available (dimmed previous + current) because the teacher's
// segments are short and a single line reads too jumpily.
import { computed } from "vue";
import { lineAt, type SubtitleLine } from "../lib/subtitles";

const props = defineProps<{
  lines: SubtitleLine[];
  time: number;
  visible: boolean;
}>();

const previous = computed(() => {
  const idx = props.lines.findIndex((l) => l === lineAt(props.lines, props.time));
  return idx > 0 ? props.lines[idx - 1].text : "";
});

const current = computed(() => lineAt(props.lines, props.time)?.text ?? "");
const show = computed(() => props.visible && current.value !== "");
</script>

<template>
  <div v-if="show" class="subtitle-caption" data-role="subtitle-caption">
    <div v-if="previous" class="prev" data-role="subtitle-prev">{{ previous }}</div>
    <div class="cur" data-role="subtitle-cur">{{ current }}</div>
  </div>
</template>

<style scoped>
.subtitle-caption {
  position: absolute;
  left: 50%;
  bottom: 10px;
  transform: translateX(-50%);
  width: min(92%, 720px);
  padding: 6px 10px;
  border-radius: 8px;
  background: rgba(0, 0, 0, 0.66);
  color: #fff;
  text-align: center;
  pointer-events: none;
  z-index: 5;
}
.prev {
  font-size: 12px;
  opacity: 0.55;
  margin-bottom: 2px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.cur {
  font-size: 15px;
  line-height: 1.45;
  text-shadow: 0 1px 2px rgba(0, 0, 0, 0.8);
}
</style>
