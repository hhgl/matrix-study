<template>
  <main class="topic-library-page team-page" aria-labelledby="team-title">
    <aside class="team-side">
      <header class="workspace-bar">
        <h2 id="team-title">协同研读<span v-if="notebookTitle" class="count">{{ notebookTitle }}</span></h2>
        <button type="button" @click="emit('close')">返回</button>
      </header>
      <p v-if="error" class="error" role="alert">{{ error }}</p>

      <!-- 提问表单：没有进行中的 run 时显示 -->
      <section v-if="!view || isTerminal(view.status)" class="team-form" aria-label="发起协同研读">
        <form @submit.prevent="start">
          <label for="team-question">研究问题</label>
          <textarea id="team-question" v-model="question" rows="2" required
            placeholder="例如：这几篇论文在波束管理方法上的共识与分歧是什么？"></textarea>
          <div class="team-form-row">
            <label class="team-check">
              <input v-model="autoStart" type="checkbox" />
              不等确认直接开始
            </label>
            <label class="team-check">
              <input v-model="autoReport" type="checkbox" />
              汇总后自动生成报告
            </label>
            <button type="submit" :disabled="busy || !question.trim()">开始研读</button>
          </div>
          <p v-if="sourceCount === 0" class="error-inline" role="alert">该专题还没有文献。</p>
        </form>
        <p v-if="view && view.error" class="error-inline" role="alert">{{ view.error }}</p>
        <section v-if="history.length" class="team-history" aria-label="历史运行">
          <h4>历史运行</h4>
          <ul>
            <li v-for="run in history" :key="run.id">
              <button type="button" @click="void openRun(run.id)">
                <strong>{{ statusLabel(run.status) }}</strong> {{ run.question.slice(0, 40) }}
                <span class="meta">{{ formatDate(run.updatedAt) }}</span>
              </button>
            </li>
          </ul>
        </section>
      </section>

      <!-- 运行中：左栏只放阶段与取消 -->
      <section v-else class="team-side-status" aria-label="研读阶段">
        <p class="team-stage">
          <strong>{{ statusLabel(view.status) }}</strong>
        </p>
        <ol class="team-steps">
          <li v-for="st in stageFlow" :key="st.key" :class="{ done: isStageDone(st.key), active: view.status === st.key }">
            {{ st.label }}
          </li>
        </ol>
        <p v-if="view.status === 'reading'" class="meta" role="status">
          {{ doneCount }}/{{ view.sourceIds.length }} 篇完成
        </p>
        <button v-if="isActive(view.status)" type="button" data-action="team-cancel" @click="void cancelRun()">取消研读</button>
        <p v-if="view.error" class="error-inline" role="alert">{{ view.error }}</p>
      </section>
    </aside>

    <!-- 右栏：研读过程可视化 -->
    <section class="team-main" aria-label="研读过程">
      <div v-if="!view" class="team-empty">
        <h3>协同研读流程</h3>
        <ol class="team-steps static">
          <li>规划：按研究问题拆分每篇论文的细读任务</li>
          <li>确认计划：可调整每篇的细读重点与问题</li>
          <li>并行细读：逐篇提取摘要与证据（引文逐字核对原文）</li>
          <li>汇总：归纳共识、分歧与缺口</li>
          <li>报告：生成可保存到 Studio 的研读报告</li>
        </ol>
        <p class="meta">在左侧输入研究问题并点击「开始研读」。</p>
      </div>
      <template v-else>
        <p v-if="view.status !== 'awaitingPlan'" class="team-stage">
          <strong>{{ statusLabel(view.status) }}</strong>
        </p>

        <!-- 计划确认 -->
        <section v-if="view.status === 'awaitingPlan' && view.plan" class="team-plan" aria-label="细读计划">
          <h4>细读计划（可修改后开始）</h4>
          <p>{{ view.plan.summary }}</p>
          <div v-for="(task, index) in editableTasks" :key="task.paperId" class="team-plan-task">
            <strong>{{ task.title || task.paperId }}</strong>
            <input v-model="task.focus" aria-label="细读重点" placeholder="细读重点" />
            <input v-model="task.questions" aria-label="任务问题（逗号分隔）" placeholder="问题（逗号分隔）" />
            <button v-if="index < editableTasks.length" type="button" class="danger"
              @click="editableTasks.splice(index, 1)">移出</button>
          </div>
          <p v-for="skip in view.plan.skipped" :key="skip.paperId" class="error-inline">
            跳过 {{ skip.paperId }}：{{ skip.reason }}
          </p>
          <div class="team-form-row">
            <button type="button" data-action="team-begin" :disabled="busy" @click="void begin()">按此计划开始</button>
            <button type="button" :disabled="busy" @click="void begin(undefined, true)">直接用原计划开始</button>
          </div>
        </section>

        <!-- 任务卡片 -->
        <section v-if="view.tasks.length" class="team-tasks" aria-label="每篇论文的进度">
          <article v-for="task in view.tasks" :key="task.id" class="team-task" :class="task.status"
            :data-task-id="task.paperId">
            <header>
              <strong>{{ task.title || task.paperId }}</strong>
              <span class="badge">{{ statusLabel(task.status) }}</span>
            </header>
            <p v-if="task.status === 'running' && latestStep(task)" class="meta">
              {{ latestStep(task)?.name }}：{{ latestStep(task)?.summary }}
            </p>
            <p v-if="task.error" class="error-inline">{{ task.error }}</p>
            <button v-if="task.status === 'failed' && isTerminal(view.status)" type="button"
              class="team-retry" :disabled="busy" data-action="team-retry-task"
              @click="void retryTask(task)">重试此篇</button>
            <details v-if="task.digest" class="team-digest">
              <summary>{{ task.digest.oneLine || "细读摘要" }}</summary>
              <p v-for="(finding, fi) in task.digest.findings" :key="fi">
                {{ finding.claim }}
                <span v-for="(ev, ei) in finding.evidence" :key="ei" class="quote">“{{ ev.quote }}”</span>
              </p>
            </details>
          </article>
        </section>

        <!-- 汇总 -->
        <section v-if="view.synthesis" class="team-synthesis" aria-label="汇总">
          <h4>汇总</h4>
          <p>{{ view.synthesis.overview }}</p>
          <div v-if="view.synthesis.consensus.length">
            <h5>共识</h5>
            <ul>
              <li v-for="(point, index) in view.synthesis.consensus" :key="index">{{ point.point }}</li>
            </ul>
          </div>
          <div v-for="(conflict, index) in view.synthesis.conflicts" :key="index">
            <h5>分歧：{{ conflict.topic }}</h5>
            <ul>
              <li v-for="(pos, pi) in conflict.positions" :key="pi">
                {{ pos.paperIds.join("、") }}：{{ pos.claim }}
              </li>
            </ul>
          </div>
          <div v-if="view.synthesis.gaps.length">
            <h5>缺口</h5>
            <ul><li v-for="(gap, index) in view.synthesis.gaps" :key="index">{{ gap }}</li></ul>
          </div>
          <div v-if="view.synthesis.readingPath.length">
            <h5>建议阅读顺序</h5>
            <ol>
              <li v-for="step in view.synthesis.readingPath" :key="step.paperId">
                {{ notebookPaperTitle(step.paperId) || step.paperId }}：{{ step.why }}
              </li>
            </ol>
          </div>
          <button v-if="!view.reportArtifactId" type="button" data-action="team-report"
            :disabled="busy" @click="void makeReport()">生成报告</button>
        </section>

        <!-- 报告失败 / 等待生成 -->
        <section v-if="view.status === 'ready' && !reportArtifact && view.error" class="team-report-error" aria-label="报告错误">
          <p class="error-inline" role="alert">{{ view.error }}</p>
          <button type="button" data-action="team-report" :disabled="busy" @click="void makeReport()">重试生成报告</button>
        </section>

        <!-- 报告 -->
        <section v-if="reportArtifact" class="team-report" aria-label="报告">
          <h4>{{ reportArtifact.title }}</h4>
          <NoteReader :title="reportArtifact.title" :kind="reportArtifact.kind" :markdown="reportArtifact.content"
            @close="reportArtifact = null" />
        </section>
      </template>
    </section>
  </main>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import {
  cancelTeam,
  getTeamRun,
  listTeamRuns,
  onTeamProgress,
  planTeam,
  reportTeam,
  retryTeamTask,
  runTeam,
  startTeam,
  updateTeamPlan,
  type PaperDigest,
  type ReportTemplate,
  type StudioArtifact,
  type TeamPlan,
  type TeamProgress,
  type TeamRequest,
  type TeamRunView,
  type TeamTaskView,
} from "../api";
import NoteReader from "./NoteReader.vue";

const props = defineProps<{
  notebookId: string;
  notebookTitle?: string;
  sourceIds: string[];
  paperTitles?: Record<string, string>;
  question?: string;
}>();

const emit = defineEmits<{ close: [] }>();

const ACTIVE = new Set(["planning", "reading", "synthesizing", "reporting"]);
const STATUS_LABELS: Record<string, string> = {
  planning: "规划中",
  awaitingPlan: "等待确认计划",
  reading: "细读中",
  synthesizing: "汇总中",
  ready: "汇总完成",
  reporting: "生成报告中",
  completed: "已完成",
  failed: "失败",
  cancelled: "已取消",
};

const question = ref(props.question ?? "");
const autoStart = ref(false);
const autoReport = ref(true);
const busy = ref(false);
const error = ref("");
const view = ref<TeamRunView | null>(null);
const history = ref<{ id: string; question: string; status: string; updatedAt: number }[]>([]);
const reportArtifact = ref<StudioArtifact | null>(null);
const editableTasks = ref<TeamPlan["tasks"]>([]);
const doneCount = ref(0);
let unlisten: (() => void) | null = null;
let pollTimer: number | null = null;

const sourceCount = computed(() => props.sourceIds.length);
const notebookPaperTitle = computed(() => {
  const titles = props.paperTitles ?? {};
  return (paperId: string) => titles[paperId] ?? paperId;
});
const notebookTitle = computed(() => props.notebookTitle ?? "");

function isTerminal(status: string) {
  return status === "completed" || status === "failed" || status === "cancelled";
}
function isActive(status: string) {
  return ACTIVE.has(status) || status === "awaitingPlan";
}
function statusLabel(status: string) {
  return STATUS_LABELS[status] ?? status;
}

const STAGE_ORDER = ["planning", "awaitingPlan", "reading", "synthesizing", "ready", "reporting", "completed"] as const;
const stageFlow = [
  { key: "planning", label: "规划" },
  { key: "awaitingPlan", label: "确认计划" },
  { key: "reading", label: "并行细读" },
  { key: "synthesizing", label: "汇总" },
  { key: "ready", label: "汇总完成" },
  { key: "reporting", label: "生成报告" },
] as const;
function isStageDone(key: string) {
  const run = view.value;
  if (!run) return false;
  if (run.status === "completed") return true;
  const cur = STAGE_ORDER.indexOf(run.status as typeof STAGE_ORDER[number]);
  const idx = STAGE_ORDER.indexOf(key as typeof STAGE_ORDER[number]);
  return cur >= 0 && idx >= 0 && idx < cur;
}
function formatDate(ts?: number) {
  if (!ts) return "";
  return new Date(ts).toLocaleString();
}

function latestStep(task: TeamTaskView) {
  return task.steps.length ? task.steps[task.steps.length - 1] : null;
}

function applyView(next: TeamRunView | null) {
  view.value = next;
  if (next?.plan?.tasks) editableTasks.value = next.plan.tasks.map(task => ({ ...task }));
  if (next && (next.status === "completed" || next.status === "ready")) {
    doneCount.value = next.tasks.filter(task => task.status === "completed").length;
  } else if (next) {
    doneCount.value = next.tasks.filter(task => task.status === "completed").length;
  }
}

async function refreshHistory() {
  try {
    history.value = (await listTeamRuns(props.notebookId)).map(run => ({
      id: run.id,
      question: run.question,
      status: run.status,
      updatedAt: run.updatedAt,
    }));
  } catch { /* 历史加载失败不打断主流程 */ }
}

async function start() {
  if (!question.value.trim() || !sourceCount.value) return;
  busy.value = true;
  error.value = "";
  try {
    const request: TeamRequest = {
      notebookId: props.notebookId,
      sourceIds: props.sourceIds,
      question: question.value.trim(),
      mode: "closeReading",
      options: {
        autoStart: autoStart.value,
        autoReport: autoReport.value,
        concurrency: null,
        reportFormat: null,
        reportTemplate: null,
      },
      runId: null,
    };
    const next = autoStart.value ? await runTeam(request) : await planTeam(request);
    applyView(next);
    void refreshHistory();
  } catch (cause) {
    error.value = String(cause);
  } finally {
    busy.value = false;
  }
}

async function begin(options?: ReportTemplate | undefined, useOriginal = false) {
  if (!view.value) return;
  busy.value = true;
  error.value = "";
  try {
    if (!useOriginal) {
      const plan: TeamPlan = {
        summary: view.value.plan?.summary ?? "",
        tasks: editableTasks.value,
        skipped: view.value.plan?.skipped ?? [],
      };
      view.value = await updateTeamPlan(view.value.id, plan);
    }
    const merged = {
      autoStart: true,
      autoReport: autoReport.value,
      concurrency: null,
      reportFormat: null,
      reportTemplate: options ?? null,
    };
    applyView(await startTeam(view.value.id, merged));
    void refreshHistory();
  } catch (cause) {
    error.value = String(cause);
  } finally {
    busy.value = false;
  }
}

async function cancelRun() {
  if (!view.value) return;
  try {
    applyView(await cancelTeam(view.value.id));
  } catch (cause) {
    error.value = String(cause);
  }
}

async function retryTask(task: TeamTaskView) {
  if (!view.value || busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    applyView(await retryTeamTask(view.value.id, task.paperId));
    const report = view.value.report;
    reportArtifact.value = report ?? null;
    if (view.value.status === "completed" || view.value.status === "ready") {
      void refreshHistory();
    }
  } catch (cause) {
    error.value = String(cause);
  } finally {
    busy.value = false;
  }
}

async function makeReport() {
  if (!view.value) return;
  busy.value = true;
  error.value = "";
  try {
    applyView(await reportTeam(view.value.id, { format: undefined, template: undefined }));
    reportArtifact.value = view.value.report;
  } catch (cause) {
    error.value = String(cause);
  } finally {
    busy.value = false;
  }
}

async function openRun(runId: string) {
  error.value = "";
  try {
    applyView(await getTeamRun(runId));
  } catch (cause) {
    error.value = String(cause);
  }
}

function handleProgress(progress: TeamProgress) {
  if (!view.value || progress.runId !== view.value.id) return;
  if (progress.task) {
    const task = view.value.tasks.find(item => item.id === progress.task?.id);
    if (task) {
      task.status = progress.task.status as TeamTaskView["status"];
      if (progress.task.step) task.steps.push(progress.task.step);
    }
  }
  if (progress.stage === "reading" && progress.total > 0) {
    doneCount.value = progress.done;
  }
  if (progress.stage === "completed" || progress.stage === "ready" || progress.stage === "failed" || progress.stage === "cancelled") {
    void openRun(progress.runId);
    void refreshHistory();
  }
}

onMounted(async () => {
  unlisten = await onTeamProgress(handleProgress);
  void refreshHistory();
});
onBeforeUnmount(() => {
  unlisten?.();
  if (pollTimer !== null) window.clearInterval(pollTimer);
});

const paperDigestGuard = (digest: PaperDigest | null) => digest;
defineExpose({ paperDigestGuard });
</script>

<style scoped>
.team-page { display: flex; flex-direction: row; gap: 0; padding: 0; overflow: hidden; flex: 1; min-height: 0; }
.team-side { width: 340px; flex-shrink: 0; display: flex; flex-direction: column; gap: 16px; padding: 20px 18px; overflow-y: auto; border-right: 1px solid var(--line); }
.team-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 16px; padding: 20px 24px; overflow-y: auto; }
.team-steps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
.team-steps li { font-size: 13px; color: var(--muted); padding-left: 18px; position: relative; }
.team-steps li::before { content: "○"; position: absolute; left: 0; }
.team-steps li.active { color: var(--text); font-weight: 600; }
.team-steps li.active::before { content: "●"; color: var(--accent, #8a6d3b); }
.team-steps li.done { color: var(--text); }
.team-steps li.done::before { content: "✓"; }
.team-steps.static li::before { content: none; padding-left: 0; }
.team-empty { border: 1px dashed var(--line); border-radius: 12px; padding: 24px; }
.team-side-status button { margin-top: 8px; }
.team-retry { font-size: 12px; padding: 3px 12px; }
.team-form textarea { width: 100%; }
.team-form-row { display: flex; align-items: center; gap: 14px; margin-top: 8px; }
.team-check { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; }
.team-stage { display: flex; align-items: center; gap: 12px; }
.team-task { border: 1px solid var(--line); border-radius: 10px; padding: 10px 14px; margin-bottom: 10px; background: var(--panel); }
.team-task.running { border-color: var(--accent, #8a6d3b); }
.team-task.completed { border-color: #6a8f6a; }
.team-task.failed { border-color: #b0524d; }
.team-task header { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
.badge { font-size: 12px; color: var(--muted); border: 1px solid var(--line); border-radius: 999px; padding: 2px 10px; }
.quote { color: var(--muted); font-size: 12px; margin-left: 6px; }
.team-plan-task { display: flex; align-items: center; gap: 8px; margin-bottom: 6px; }
.team-plan-task strong { min-width: 140px; }
.team-history ul { list-style: none; padding: 0; }
.team-history li { margin-bottom: 6px; }
.team-history button { width: 100%; text-align: left; }
.meta { color: var(--muted); font-size: 12px; }
</style>
