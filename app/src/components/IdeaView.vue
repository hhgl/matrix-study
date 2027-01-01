<script setup lang="ts">
// 灵感库（Idea 库）：原子化 Idea 卡片 × 业务痛点清单。
// 卡片来自资讯页的「✦ 提炼」（模型按固定模板萃取，落库 SQLite）；
// 本页按业务问题筛选碰撞，支持痛点清单管理（新增 / 删除）。
import { computed, onMounted, ref, watch } from "vue";
import {
  addBusinessProblem,
  deleteBusinessProblem,
  deleteIdeaCard,
  listBusinessProblems,
  listIdeaCards,
  type BusinessProblem,
  type IdeaCard,
} from "../api";

const emit = defineEmits<{
  (event: "close"): void;
}>();

const cards = ref<IdeaCard[]>([]);
const problems = ref<BusinessProblem[]>([]);
const problemFilter = ref<string>("");
/** 来源分类过滤（空=全部）。记忆用户上次的选择。 */
const topicFilter = ref<string>(localStorage.getItem("idea.topic") || "");
watch(topicFilter, (t) => localStorage.setItem("idea.topic", t));
const loading = ref(false);
const error = ref("");
const managing = ref(false);
const newCode = ref("");
const newName = ref("");
const deletingId = ref("");

const MATURITY_LABEL: Record<string, string> = {
  green: "🟢 工程可落地",
  yellow: "🟡 需算法验证",
  red: "🔴 纯理论前沿",
};

const HEAT_LABEL: Record<string, string> = {
  hot: "🔥 高热",
  warm: "温",
  cold: "❄ 冷",
};

const filtered = computed(() =>
  cards.value.filter(
    (card) =>
      (!problemFilter.value || card.problem === problemFilter.value) &&
      (!topicFilter.value || card.topic === topicFilter.value),
  ),
);

/** 卡片里出现过的来源分类（保持出现顺序，去空）。 */
const topics = computed(() => {
  const seen: string[] = [];
  for (const card of cards.value) {
    const topic = card.topic?.trim();
    if (topic && !seen.includes(topic)) seen.push(topic);
  }
  return seen;
});

function nameOf(code: string): string {
  return problems.value.find((problem) => problem.code === code)?.name ?? code;
}

async function load() {
  loading.value = true;
  error.value = "";
  try {
    [cards.value, problems.value] = await Promise.all([listIdeaCards(null), listBusinessProblems()]);
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    loading.value = false;
  }
}

async function removeCard(id: string) {
  deletingId.value = id;
  try {
    await deleteIdeaCard(id);
    cards.value = cards.value.filter((card) => card.id !== id);
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    deletingId.value = "";
  }
}

async function addProblem() {
  const code = newCode.value.trim();
  const name = newName.value.trim();
  if (!code || !name) return;
  try {
    await addBusinessProblem(code, name);
    newCode.value = "";
    newName.value = "";
    problems.value = await listBusinessProblems();
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  }
}

async function removeProblem(code: string) {
  try {
    await deleteBusinessProblem(code);
    if (problemFilter.value === code) problemFilter.value = "";
    problems.value = await listBusinessProblems();
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  }
}

function formatDate(stamp: number): string {
  if (!stamp) return "";
  return new Date(stamp).toLocaleDateString("zh-CN");
}

onMounted(load);
</script>

<template>
  <section class="ideas" data-role="idea-view">
    <header class="ideas-head">
      <button type="button" class="ghost" data-action="ideas-close" @click="emit('close')">← 返回</button>
      <span class="ideas-title">灵感库</span>
      <span class="ideas-count">{{ filtered.length }} 张卡片</span>
      <button
        type="button"
        class="ghost"
        :class="{ on: managing }"
        data-action="ideas-manage"
        @click="managing = !managing"
      >{{ managing ? "完成" : "管理痛点" }}</button>
    </header>

    <div class="problem-row" data-role="idea-problems">
      <button
        type="button"
        class="chip"
        :class="{ on: problemFilter === '' }"
        data-problem=""
        @click="problemFilter = ''"
      >全部</button>
      <span v-for="problem in problems" :key="problem.code" class="chip-wrap">
        <button
          type="button"
          class="chip"
          :class="{ on: problemFilter === problem.code }"
          :data-problem="problem.code"
          :title="problem.name"
          @click="problemFilter = problem.code"
        >{{ problem.code }}</button>
        <button
          v-if="managing"
          type="button"
          class="chip-x"
          :data-action="`idea-problem-delete-${problem.code}`"
          title="删除该痛点"
          @click="removeProblem(problem.code)"
        >✕</button>
      </span>
      <form v-if="managing" class="problem-add" data-role="idea-problem-add" @submit.prevent="addProblem">
        <input v-model="newCode" class="code-input" placeholder="代号，如 P5" data-input="idea-problem-code" />
        <input v-model="newName" class="name-input" placeholder="业务痛点描述" data-input="idea-problem-name" />
        <button type="submit" class="primary" data-action="idea-problem-save">添加</button>
      </form>
    </div>

    <div v-if="topics.length" class="problem-row topic-row" data-role="idea-topics">
      <button
        type="button"
        class="chip"
        :class="{ on: topicFilter === '' }"
        data-topic=""
        @click="topicFilter = ''"
      >全部分类</button>
      <button
        v-for="topic in topics"
        :key="topic"
        type="button"
        class="chip"
        :class="{ on: topicFilter === topic }"
        :data-topic="topic"
        :title="topic"
        @click="topicFilter = topic"
      >{{ topic }}</button>
    </div>

    <p class="maturity-legend">🟢 工程可落地 · 🟡 需算法验证 · 🔴 纯理论前沿</p>
    <p v-if="error" class="ideas-error" data-role="idea-error">{{ error }}</p>
    <p v-else-if="loading" class="ideas-loading">加载中…</p>

    <p v-if="!loading && !filtered.length" class="ideas-empty" data-role="idea-empty">
      还没有灵感卡片。去「资讯」页点任意条目的 <strong>✦ 提炼</strong>，模型会把最反直觉的机制拆成卡片存到这里。
    </p>

    <ul class="card-list" data-role="idea-cards">
      <li v-for="card in filtered" :key="card.id" class="idea-card" :data-idea-id="card.id">
        <div class="card-head">
          <span class="card-dot" :class="card.maturity" :title="MATURITY_LABEL[card.maturity] ?? card.maturity" />
          <span class="card-title">{{ card.title }}</span>
          <span v-if="card.problem" class="card-problem" :title="nameOf(card.problem)">{{ card.problem }}</span>
          <span v-if="card.topic" class="card-topic">{{ card.topic }}</span>
          <button
            type="button"
            class="ghost card-del"
            :disabled="deletingId === card.id"
            :data-action="`idea-delete-${card.id}`"
            @click="removeCard(card.id)"
          >{{ deletingId === card.id ? "删除中…" : "删除" }}</button>
        </div>
        <p class="card-trick">{{ card.trick }}</p>
        <div v-if="card.affiliation || card.heat || card.verified" class="card-prov" data-role="card-prov">
          <span v-if="card.affiliation" class="prov-item" :title="`作者单位：${card.affiliation}`">🏛 {{ card.affiliation }}</span>
          <span v-if="card.heat" class="prov-item heat" :class="card.heat" :data-heat="card.heat">{{ HEAT_LABEL[card.heat] ?? card.heat }}</span>
          <span v-if="card.verified" class="prov-item" :title="`验证状态：${card.verified}`">✅ {{ card.verified }}</span>
          <a v-if="card.openSource" class="prov-item repo" :href="card.openSource" target="_blank" rel="noopener">代码</a>
        </div>
        <p v-if="card.modelStructure" class="card-line" data-role="card-model"><span class="card-label">结构</span>{{ card.modelStructure }}</p>
        <p v-if="card.mathTools" class="card-line" data-role="card-math"><span class="card-label">数学</span>{{ card.mathTools }}</p>
        <p v-if="card.influence" class="card-line" data-role="card-influence"><span class="card-label">影响</span>{{ card.influence }}</p>
        <p v-if="card.limits" class="card-line"><span class="card-label">局限</span>{{ card.limits }}</p>
        <p v-if="card.transfer" class="card-line"><span class="card-label">迁移</span>{{ card.transfer }}</p>
        <div class="card-foot">
          <span v-for="tag in card.techTags" :key="tag" class="card-tag">#{{ tag }}</span>
          <span class="card-meta">
            <span v-if="card.sourceTitle" class="card-maturity-label">{{ MATURITY_LABEL[card.maturity] }}</span>
            <span v-if="card.sourceUrl" >
              <a :href="card.sourceUrl" target="_blank" rel="noopener">{{ card.sourceTitle || "来源" }}</a>
            </span>
            <span>{{ formatDate(card.createdAt) }}</span>
          </span>
        </div>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.ideas { display: flex; flex-direction: column; flex: 1; min-height: 0; padding: 12px 18px 20px; gap: 10px; }
.ideas-head { display: flex; align-items: center; gap: 12px; }
.ideas-title { font-weight: 700; font-size: 15px; }
.ideas-count { color: var(--fg-dim); font-size: 12px; }
.ghost {
  padding: 5px 12px; border: 1px solid var(--line); border-radius: 8px;
  background: var(--panel); color: var(--fg-dim); cursor: pointer; font-size: 12.5px;
}
.ghost:hover { color: var(--fg); }
.ghost.on { color: var(--accent); border-color: var(--accent); }
.primary {
  padding: 5px 12px; border: 1px solid var(--accent); border-radius: 8px;
  background: var(--accent); color: var(--on-accent); cursor: pointer; font-size: 12.5px;
}
.problem-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.topic-row { margin-top: 8px; }
.topic-row .chip { opacity: 0.9; }
.chip-wrap { display: inline-flex; align-items: center; gap: 2px; }
.chip {
  padding: 4px 12px; border: 1px solid var(--line); border-radius: 999px;
  background: var(--panel); color: var(--fg-dim); cursor: pointer; font-size: 12.5px;
}
.chip.on { background: var(--accent-soft); color: var(--fg); border-color: var(--accent); }
.chip-x {
  border: none; background: none; color: var(--fg-dim); cursor: pointer; font-size: 11px;
}
.chip-x:hover { color: #d33; }
.problem-add { display: flex; gap: 6px; align-items: center; }
.problem-add input {
  padding: 4px 8px; border: 1px solid var(--line); border-radius: 8px;
  background: var(--panel); color: var(--fg); font-size: 12px;
}
.code-input { width: 90px; }
.name-input { width: 260px; }
.maturity-legend { margin: 0; font-size: 12px; color: var(--fg-dim); }
.ideas-error { margin: 0; font-size: 12px; color: #d33; }
.ideas-loading { margin: 0; font-size: 12px; color: var(--fg-dim); }
.ideas-empty { margin: 24px 0; font-size: 13px; color: var(--fg-dim); line-height: 1.7; }
.card-list {
  list-style: none; margin: 0; padding: 0; overflow-y: auto; flex: 1;
  display: flex; flex-direction: column; gap: 12px;
}
.idea-card {
  display: flex; flex-direction: column; gap: 6px; padding: 12px 14px;
  border: 1px solid var(--line); border-radius: 12px; background: var(--panel);
}
.card-head { display: flex; align-items: center; gap: 8px; }
.card-dot { width: 10px; height: 10px; border-radius: 50%; flex: none; }
.card-dot.green { background: #2e9e5b; }
.card-dot.yellow { background: #d9a514; }
.card-dot.red { background: #d33; }
.card-title { font-weight: 600; font-size: 14px; color: var(--fg); flex: 1; min-width: 0; }
.card-problem {
  flex: none; font-size: 11px; padding: 1px 8px; border-radius: 999px;
  background: var(--accent-soft); color: var(--accent); cursor: help;
}
.card-topic {
  flex: none; font-size: 11px; padding: 1px 8px; border-radius: 999px;
  background: var(--accent-soft); color: var(--fg-dim); opacity: 0.9;
}
.card-del { flex: none; }
.card-trick { margin: 0; font-size: 13px; line-height: 1.6; color: var(--fg); }
.card-line { margin: 0; font-size: 12.5px; line-height: 1.6; color: var(--fg-dim); }
.card-prov { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin: 0; font-size: 12px; color: var(--fg-dim); }
.prov-item { display: inline-flex; align-items: center; }
.prov-item.heat.hot { color: #d2543c; font-weight: 600; }
.prov-item.heat.cold { color: var(--fg-dim); }
.prov-item.repo { color: var(--accent, #4a7adf); text-decoration: none; }
.prov-item.repo:hover { text-decoration: underline; }
.card-label {
  display: inline-block; margin-right: 6px; padding: 0 6px; border-radius: 4px;
  background: var(--bg-hover); font-size: 11px; color: var(--fg-dim);
}
.card-foot { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.card-tag { font-size: 11.5px; color: var(--accent); }
.card-meta { display: flex; align-items: center; gap: 10px; margin-left: auto; font-size: 11.5px; color: var(--fg-dim); }
.card-meta a { color: var(--fg-dim); }
.card-meta a:hover { color: var(--accent); }
.card-maturity-label { cursor: help; }
</style>
