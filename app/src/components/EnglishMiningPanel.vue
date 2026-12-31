<script setup lang="ts">
// 通过论文学英语：经典难句列表。P0 提供 挖掘按钮 + 星级分组列表 +
// 状态标记；点击句子跳原文（$emit jump）由父组件处理。
import { computed, onMounted, ref } from "vue";
import type { MinedSentence } from "../api";
import { listMinedSentences, mineSentences, setMinedStatus } from "../api";

const props = defineProps<{ courseId: string }>();
const emit = defineEmits<{
  (e: "jump", page: number, sentence: string): void;
}>();

const items = ref<MinedSentence[]>([]);
const loading = ref(false);
const error = ref("");
const filter = ref<"all" | "mined" | "done" | "dismissed">("all");

const shown = computed(() =>
  items.value.filter((m) => filter.value === "all" || m.status === filter.value),
);

const grouped = computed(() => {
  const map = new Map<number, MinedSentence[]>();
  for (const m of shown.value) {
    const list = map.get(m.stars) ?? [];
    list.push(m);
    map.set(m.stars, list);
  }
  return [3, 2, 1].map((stars) => ({ stars, list: map.get(stars) ?? [] })).filter((g) => g.list.length > 0);
});

async function refresh() {
  error.value = "";
  try {
    items.value = await listMinedSentences(props.courseId);
  } catch (err) {
    error.value = String(err);
  }
}

async function mine() {
  loading.value = true;
  error.value = "";
  try {
    items.value = await mineSentences(props.courseId);
  } catch (err) {
    error.value = String(err);
  } finally {
    loading.value = false;
  }
}

async function mark(id: string, status: string) {
  await setMinedStatus(id, status);
  const row = items.value.find((m) => m.id === id);
  if (row) row.status = status;
}

const STATUS_LABEL: Record<string, string> = {
  mined: "待精读",
  reading: "精读中",
  done: "已精读",
  dismissed: "已忽略",
};

onMounted(() => void refresh());
</script>

<template>
  <div class="mining" data-mining-panel>
    <div class="mining-head">
      <h2>经典难句</h2>
      <div class="mining-actions">
        <select v-model="filter" data-mining-filter>
          <option value="all">全部</option>
          <option value="mined">待精读</option>
          <option value="done">已精读</option>
          <option value="dismissed">已忽略</option>
        </select>
        <button
          type="button"
          class="secondary"
          :disabled="loading"
          data-action="mine-sentences"
          @click="mine"
        >
          {{ items.length > 0 ? "重新挖掘" : "挖掘难句" }}
        </button>
      </div>
    </div>
    <p v-if="loading" class="mining-loading" data-mining-loading>
      正在整篇扫描，挑选经典难句…
    </p>
    <p v-if="error" class="mining-error" data-mining-error>{{ error }}</p>
    <p v-if="!loading && !error && items.length === 0" class="mining-empty" data-mining-empty>
      还没有挖掘过难句。点击「挖掘难句」，整篇识别值得精读的长难句。
    </p>
    <section
      v-for="group in grouped"
      :key="group.stars"
      class="mining-group"
      :data-mining-stars="group.stars"
    >
      <h3>{{ "★".repeat(group.stars) }} 复杂度 {{ group.stars }}</h3>
      <article
        v-for="m in group.list"
        :key="m.id"
        class="mining-item"
        :data-mining-item="m.id"
        :data-status="m.status"
      >
        <p class="mining-sentence" data-mining-sentence @click="emit('jump', m.page, m.sentence)">
          {{ m.sentence }}
        </p>
        <p class="mining-reason" data-mining-reason>
          <span class="mining-page" data-mining-page>p.{{ m.page }}</span>
          {{ m.reason }}
        </p>
        <div class="mining-item-actions">
          <span class="mining-status" data-mining-status>{{ STATUS_LABEL[m.status] || m.status }}</span>
          <button
            v-if="m.status !== 'dismissed'"
            type="button"
            class="link"
            :data-action="'mining-dismiss-' + m.id"
            @click="mark(m.id, 'dismissed')"
          >
            忽略
          </button>
          <button
            v-if="m.status === 'dismissed'"
            type="button"
            class="link"
            :data-action="'mining-restore-' + m.id"
            @click="mark(m.id, 'mined')"
          >
            恢复
          </button>
        </div>
      </article>
    </section>
  </div>
</template>

<style scoped>
.mining { display: flex; flex-direction: column; gap: 12px; padding: 12px; }
.mining-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.mining-head h2 { margin: 0; font-size: 15px; }
.mining-actions { display: flex; align-items: center; gap: 8px; }
.mining-actions select { font-size: 12px; }
.mining-loading, .mining-empty, .mining-error { font-size: 13px; color: var(--fg-dim); }
.mining-error { color: var(--danger); }
.mining-group h3 { margin: 4px 0; font-size: 13px; color: var(--fg-dim); }
.mining-item { border: 1px solid var(--line); border-radius: 8px; padding: 8px 10px; margin-bottom: 8px; }
.mining-item[data-status="dismissed"] { opacity: 0.55; }
.mining-item[data-status="done"] { border-color: var(--accent); }
.mining-sentence { margin: 0 0 4px; font-size: 13px; line-height: 1.5; cursor: pointer; }
.mining-sentence:hover { text-decoration: underline; }
.mining-reason { margin: 0 0 6px; font-size: 12px; color: var(--fg-dim); }
.mining-page { display: inline-block; margin-right: 6px; font-weight: 600; }
.mining-item-actions { display: flex; align-items: center; gap: 10px; }
.mining-status { font-size: 12px; color: var(--fg-dim); }
button.link { border: none; background: none; color: var(--accent); cursor: pointer; font-size: 12px; padding: 0; }
</style>
