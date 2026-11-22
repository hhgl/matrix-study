<script setup lang="ts">
// Left pane: chapter/section tree. Clicking a section emits its number; the
// parent resolves episode/time via indexStore.sectionLocations().
import { computed } from "vue";
import { useIndexStore } from "../stores/index";
import type { Episode } from "../lib/segmentQuery";

const props = defineProps<{ activeSection?: string; plainNumbers?: boolean }>();
defineEmits<{
  (e: "select", sectionNumber: string): void;
  // 习题课/复习课 have no section mapping; they are listed by episode instead.
  (e: "select-episode", episodeId: string): void;
}>();

const indexStore = useIndexStore();
const reviewEpisodes = computed(() =>
  indexStore.episodes.filter((ep) => ep.kind === "review"),
);

/** A chapter whose only section repeats its title is rendered as one row. */
function soloSection(ch: {
  number: string;
  title: string;
  sections: { number: string; title: string; bookPage: number }[];
}) {
  if (ch.sections.length !== 1) return null;
  const only = ch.sections[0];
  return only.title === ch.title && only.number === ch.number ? only : null;
}

function reviewLabel(ep: Episode): string {
  const tail = ep.title.split(/p\d{2}\s+/).pop() ?? ep.title;
  return `${ep.id} · ${tail.replace(/\.mp4$/, "").trim()}`;
}
</script>

<template>
  <nav v-if="indexStore.loaded" class="index-tree">
    <section v-for="ch in indexStore.chapters" :key="ch.number" class="chapter">
      <h2
        v-if="!soloSection(ch)"
        class="chapter-title"
      >
        <span v-if="ch.number" class="chapter-number">
          {{ props.plainNumbers ? ch.number : `第${ch.number}章` }}
        </span>
        <span class="chapter-name">{{ ch.title }}</span>
      </h2>
      <ul v-if="soloSection(ch)" class="section-list">
        <li
          class="section-item"
          :class="{ active: soloSection(ch)!.number === activeSection }"
          :data-section="soloSection(ch)!.number"
          @click="$emit('select', soloSection(ch)!.number)"
        >
          <span class="section-number">
            {{ props.plainNumbers ? "" : soloSection(ch)!.number }}
          </span>
          <span class="section-title">{{ ch.title }}</span>
          <span class="section-page">p.{{ soloSection(ch)!.bookPage }}</span>
        </li>
      </ul>
      <ul v-else class="section-list">
        <li
          v-for="s in ch.sections"
          :key="s.number"
          class="section-item"
          :class="{ active: s.number === activeSection }"
          :aria-current="s.number === activeSection ? 'true' : undefined"
          :data-section="s.number"
          @click="$emit('select', s.number)"
        >
          <span class="section-number">{{ s.number }}</span>
          <span class="section-title">{{ s.title }}</span>
          <span class="section-page">p.{{ s.bookPage }}</span>
        </li>
      </ul>
    </section>

    <section v-if="reviewEpisodes.length" class="chapter" data-review-group>
      <h2 class="chapter-title">
        <span class="chapter-name">习题课 / 复习课</span>
      </h2>
      <ul class="section-list">
        <li
          v-for="ep in reviewEpisodes"
          :key="ep.id"
          class="section-item"
          :data-review-episode="ep.id"
          @click="$emit('select-episode', ep.id)"
        >
          <span class="section-title">{{ reviewLabel(ep) }}</span>
        </li>
      </ul>
    </section>
  </nav>
</template>

<style scoped>
.index-tree {
  padding: 8px 4px;
  overflow-y: auto;
  height: 100%;
  font-size: 13px;
}
.chapter {
  margin-bottom: 12px;
}
.chapter-title {
  font-size: 13px;
  margin: 8px 8px 4px;
  color: var(--muted, #888);
  display: flex;
  gap: 6px;
}
.section-list {
  list-style: none;
  margin: 0;
  padding: 0;
}
.section-item {
  display: flex;
  align-items: baseline;
  gap: 6px;
  padding: 4px 10px;
  cursor: pointer;
  border-radius: 4px;
}
.section-item:hover {
  background: var(--hover, #f0f0f0);
}
.section-item.active {
  background: var(--accent-soft, #e3f2fd);
  color: var(--accent, #1565c0);
  font-weight: 600;
}
.section-number {
  color: var(--muted, #888);
  font-variant-numeric: tabular-nums;
  min-width: 2.2em;
}
.section-item.active .section-number {
  color: var(--accent, #1565c0);
}
.section-title {
  flex: 1;
}
.section-page {
  font-size: 11px;
  color: var(--muted, #aaa);
}
</style>
