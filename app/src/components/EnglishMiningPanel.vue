<script setup lang="ts">
// 通过论文学英语：经典难句列表。P0 提供 挖掘按钮 + 星级分组列表 +
// 状态标记；点击句子跳原文（$emit jump）由父组件处理。
import { computed, onMounted, ref } from "vue";
import type { CloseReading, MinedSentence } from "../api";
import { listMinedSentences, mineSentences, readMinedSentence, setMinedStatus } from "../api";

const props = defineProps<{ courseId: string }>();
const emit = defineEmits<{
  (e: "jump", page: number, sentence: string): void;
}>();

const items = ref<MinedSentence[]>([]);
const loading = ref(false);
const error = ref("");
const filter = ref<"all" | "mined" | "done" | "dismissed">("all");
/** Sentence id -> its close reading, fetched once and kept for the session. */
const readings = ref<Map<string, CloseReading>>(new Map());
const openId = ref("");
/** Which sentence is being read right now (batch progress indicator). */
const readingId = ref("");

const pendingCount = computed(() =>
  items.value.filter((m) => m.status === "mined" || m.status === "reading").length,
);
const doneCount = computed(() => items.value.filter((m) => m.status === "done").length);

/** Reads every pending sentence, one at a time, updating rows as they finish. */
async function readAll() {
  error.value = "";
  const queue = items.value.filter((m) => m.status === "mined" || m.status === "reading");
  for (const row of queue) {
    readingId.value = row.id;
    try {
      readings.value.set(row.id, await readMinedSentence(row.id));
      row.status = "done";
    } catch (err) {
      row.status = "mined";
      error.value = `${row.sentence.slice(0, 40)}…：${String(err)}`;
    }
  }
  readingId.value = "";
}

/** Opens one sentence's close reading (fetching it if not loaded yet). */
async function toggle(id: string) {
  if (openId.value === id) {
    openId.value = "";
    return;
  }
  openId.value = id;
  if (!readings.value.has(id)) {
    try {
      readings.value.set(id, await readMinedSentence(id));
      const row = items.value.find((m) => m.id === id);
      if (row) row.status = "done";
    } catch (err) {
      error.value = String(err);
    }
  }
}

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

/** Vocabulary drill state: flattened word cards from all loaded readings. */
const vocab = ref<{ w: string; phonetic: string; meaning: string }[]>([]);
const flipped = ref<Record<number, boolean>>({});

/** Loads close readings for done rows not in memory (cache hits, no model cost). */
async function ensureDoneReadings() {
  for (const row of items.value) {
    if (row.status !== "done" || readings.value.has(row.id)) continue;
    try {
      readings.value.set(row.id, await readMinedSentence(row.id));
    } catch {
      // One unreadable row just contributes no words.
    }
  }
}

async function openVocab() {
  await ensureDoneReadings();
  const seen = new Set<string>();
  const list: { w: string; phonetic: string; meaning: string }[] = [];
  for (const r of readings.value.values()) {
    for (const word of r.words) {
      const key = word.w.toLowerCase();
      if (seen.has(key) || !word.w.trim()) continue;
      seen.add(key);
      list.push({ w: word.w, phonetic: word.phonetic ?? "", meaning: word.meaning });
    }
  }
  vocab.value = list;
  flipped.value = {};
}

const allFlipped = computed(() => vocab.value.length > 0 && vocab.value.every((_, i) => flipped.value[i]));

function flipAll() {
  const next: Record<number, boolean> = {};
  if (!allFlipped.value) vocab.value.forEach((_, i) => (next[i] = true));
  flipped.value = next;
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
        <button
          v-if="pendingCount > 0"
          type="button"
          class="secondary"
          :disabled="readingId !== ''"
          data-action="read-all-mined"
          @click="readAll"
        >
          {{ readingId !== "" ? "精读中…" : `批量精读（${pendingCount}）` }}
        </button>
        <button
          v-if="doneCount > 0"
          type="button"
          class="secondary"
          data-action="vocab-open"
          @click="openVocab"
        >
          词汇复习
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
          <button
            type="button"
            class="link"
            :data-action="'mining-open-' + m.id"
            @click="toggle(m.id)"
          >
            {{ openId === m.id ? "收起精读" : readings.has(m.id) ? "看精读" : m.status === "done" ? "看精读" : "精读这句" }}
          </button>
          <span
            v-if="readingId === m.id"
            class="mining-status"
            :data-mining-reading="m.id"
          >精读中…</span>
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
        <div v-if="openId === m.id && readings.has(m.id)" class="mining-reading" :data-mining-reading-card="m.id">
          <p v-if="readings.get(m.id)?.translation" class="reading-block" data-reading-translation>
            <strong>译文</strong>
            {{ readings.get(m.id)?.translation }}
          </p>
          <ol v-if="(readings.get(m.id)?.structure ?? []).length" class="reading-block" data-reading-structure>
            <strong>结构</strong>
            <li v-for="(step, i) in readings.get(m.id)?.structure" :key="i">{{ step }}</li>
          </ol>
          <p v-if="(readings.get(m.id)?.words ?? []).length" class="reading-block" data-reading-words>
            <strong>难词</strong>
            <span v-for="w in readings.get(m.id)?.words" :key="w.w" class="word-chip">
              {{ w.w }} <i>{{ w.phonetic }}</i> {{ w.pos }} {{ w.meaning }}
            </span>
          </p>
          <div v-if="readings.get(m.id)?.writing?.pattern" class="reading-block" data-reading-writing>
            <strong>句型</strong>
            <p>{{ readings.get(m.id)?.writing?.technique }}</p>
            <p><code>{{ readings.get(m.id)?.writing?.pattern }}</code></p>
            <p>{{ readings.get(m.id)?.writing?.rewrite }}</p>
            <p>{{ readings.get(m.id)?.writing?.tip }}</p>
          </div>
        </div>
      </article>
    </section>
    <section v-if="vocab.length" class="vocab" data-vocab-panel>
      <div class="vocab-head">
        <h3>词汇复习（{{ vocab.length }}）</h3>
        <button type="button" class="link" data-action="vocab-close" @click="vocab = []">关闭</button>
        <button type="button" class="link" data-action="vocab-flip-all" @click="flipAll">
          {{ allFlipped ? "全部盖住" : "全部翻开" }}
        </button>
      </div>
      <div class="vocab-grid">
        <button
          v-for="(word, i) in vocab"
          :key="word.w"
          type="button"
          class="vocab-card"
          :class="{ flipped: flipped[i] }"
          :data-vocab-card="word.w"
          @click="flipped = { ...flipped, [i]: !flipped[i] }"
        >
          <span v-if="!flipped[i]" class="vocab-front">
            {{ word.w }} <i v-if="word.phonetic">{{ word.phonetic }}</i>
          </span>
          <span v-else class="vocab-back" data-vocab-back>{{ word.meaning }}</span>
        </button>
      </div>
    </section>
  </div>
</template>

<style scoped>
.mining { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 12px; padding: 12px; }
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
.mining-reading { margin-top: 8px; border-top: 1px solid var(--line); padding-top: 8px; display: flex; flex-direction: column; gap: 8px; }
.reading-block { margin: 0; font-size: 12px; line-height: 1.6; }
.reading-block strong { display: block; margin-bottom: 2px; color: var(--fg-dim); }
.reading-block ol { margin: 2px 0 0; padding-left: 18px; }
.word-chip { display: inline-block; margin: 2px 8px 2px 0; padding: 1px 6px; border: 1px solid var(--line); border-radius: 6px; }
.reading-block code { font-size: 12px; }
.reading-block p { margin: 2px 0; }
.vocab-head { display: flex; align-items: center; gap: 10px; }
.vocab-head h3 { margin: 0; font-size: 13px; color: var(--fg-dim); }
.vocab-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 8px; }
.vocab-card { text-align: left; border: 1px solid var(--line); border-radius: 8px; padding: 8px 10px; background: none; cursor: pointer; font-size: 13px; min-height: 44px; }
.vocab-card.flipped { border-color: var(--accent); }
.vocab-front i { color: var(--fg-dim); font-size: 12px; margin-left: 4px; }
.vocab-back { color: var(--accent); }
</style>
