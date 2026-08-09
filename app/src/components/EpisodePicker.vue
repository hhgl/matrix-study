<script setup lang="ts">
// Popover shown when a section is taught in more than one episode. Lists every
// (episode, start time) entry; the parent jumps to the chosen one. The parent
// decides when to show it (single-entry sections jump directly).
import type { Index, SectionLocation } from "../lib/segmentQuery";
import { formatClock } from "../lib/formatClock";

const props = defineProps<{
  sectionNumber: string;
  sectionTitle: string;
  index: Index;
  options: SectionLocation[];
}>();

const emit = defineEmits<{
  (e: "choose", loc: SectionLocation): void;
  (e: "cancel"): void;
}>();

function titleFor(episodeId: string): string {
  return (
    props.index.episodes.find((ep) => ep.id === episodeId)?.title ?? episodeId
  );
}
</script>

<template>
  <div
    v-if="options.length > 0"
    class="picker-overlay"
    @click.self="emit('cancel')"
  >
    <div class="picker" data-role="picker" role="dialog" aria-modal="true">
      <div class="picker-head">
        <span class="picker-title"
          >{{ sectionNumber }} {{ sectionTitle }}</span
        >
        <button
          class="picker-close"
          data-role="cancel"
          title="取消"
          @click="emit('cancel')"
        >
          ×
        </button>
      </div>
      <p class="picker-hint">该节在多个视频中讲解,请选择入口:</p>
      <ul class="entry-list">
        <li
          v-for="(opt, i) in options"
          :key="`${opt.episodeId}-${opt.videoStart}-${i}`"
        >
          <button
            class="entry"
            data-role="episode-entry"
            @click="emit('choose', opt)"
          >
            <span class="entry-title">{{ titleFor(opt.episodeId) }}</span>
            <span class="entry-time">{{ formatClock(opt.videoStart) }}</span>
          </button>
        </li>
      </ul>
    </div>
  </div>
</template>

<style scoped>
.picker-overlay {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 100;
}
.picker {
  background: var(--panel, #2a2a30);
  color: var(--text, #e6e6e6);
  border: 1px solid var(--border, #3a3a42);
  border-radius: 8px;
  width: min(440px, 90vw);
  max-height: 80vh;
  overflow: auto;
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
}
.picker-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 12px 16px;
  border-bottom: 1px solid var(--border, #3a3a42);
}
.picker-title {
  font-weight: 600;
  font-size: 14px;
}
.picker-close {
  background: transparent;
  border: none;
  color: var(--muted, #9a9aa4);
  font-size: 20px;
  line-height: 1;
  cursor: pointer;
  padding: 0 4px;
}
.picker-close:hover {
  color: var(--text, #e6e6e6);
}
.picker-hint {
  margin: 0;
  padding: 10px 16px 4px;
  font-size: 12px;
  color: var(--muted, #9a9aa4);
}
.entry-list {
  list-style: none;
  margin: 0;
  padding: 8px;
}
.entry {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  width: 100%;
  text-align: left;
  background: transparent;
  border: none;
  color: inherit;
  padding: 10px 12px;
  border-radius: 6px;
  cursor: pointer;
  font-size: 13px;
}
.entry:hover {
  background: rgba(106, 166, 255, 0.15);
}
.entry-title {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.entry-time {
  font-variant-numeric: tabular-nums;
  color: var(--accent, #6aa6ff);
  font-size: 12px;
  flex-shrink: 0;
}
</style>
