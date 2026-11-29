<script setup lang="ts">
// alphaXiv-style library column: every course and imported paper in one list,
// grouped by kind, with a status line and a one-click switch. Sits to the
// right of the icon rail and collapses when the user wants the whole width.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { courseStatuses, type Course, type CourseStatus } from "../api";
import { useCoursesStore } from "../stores/courses";

const props = defineProps<{ open: boolean; focus: "all" | "paper" }>();
const emit = defineEmits<{
  (event: "close"): void;
  (event: "switched"): void;
  (event: "add"): void;
  (event: "add-paper"): void;
  (event: "discover"): void;
}>();

const store = useCoursesStore();
const statuses = ref<Record<string, CourseStatus>>({});
const busyId = ref("");
const removingId = ref("");
const query = ref("");

const isPaper = (course: Course) => (course.kind ?? "") === "paper";
const shown = computed(() => {
  const q = query.value.trim().toLowerCase();
  const match = (course: Course) =>
    !q || course.title.toLowerCase().includes(q) || (course.instructor ?? "").toLowerCase().includes(q);
  if (props.focus === "paper") return { courses: [] as Course[], papers: store.courses.filter(isPaper).filter(match) };
  return {
    courses: store.courses.filter((c) => !isPaper(c)).filter(match),
    papers: store.courses.filter(isPaper).filter(match),
  };
});
const empty = computed(() => !shown.value.courses.length && !shown.value.papers.length);

/** Badges are optional: a failed probe must not block switching courses. */
async function loadStatuses() {
  try {
    const rows = await courseStatuses();
    statuses.value = Object.fromEntries(rows.map((row) => [row.courseId, row.status]));
  } catch {
    statuses.value = {};
  }
}

function statusLine(id: string): string {
  const status = statuses.value[id];
  if (!status) return "";
  if (!status.hasIndex && status.videos === 0) return "空目录";
  const parts = [`${status.videos} 集`];
  if (status.transcripts > 0) parts.push(`字幕 ${status.transcripts}`);
  parts.push(status.textbook ? "教材 ✓" : "无教材");
  return parts.join(" · ");
}

async function pick(course: Course) {
  if (course.id === store.activeCourseId) {
    emit("close");
    return;
  }
  busyId.value = course.id;
  try {
    await store.switchTo(course.id);
    emit("switched");
  } catch {
    // the store keeps `error`; leave the list open so the user can retry
  } finally {
    busyId.value = "";
  }
}

async function remove(course: Course) {
  if (course.id === store.activeCourseId) return;
  const ask = (globalThis as { confirm?: (message: string) => boolean }).confirm;
  const kind = isPaper(course) ? "论文" : "课程";
  const message = `从列表中移除${kind}《${course.title}》？\n磁盘上的文件不会被删除。`;
  if (ask && !ask(message)) return;
  removingId.value = course.id;
  try {
    await store.remove(course.id);
  } finally {
    removingId.value = "";
  }
}

function onKey(event: KeyboardEvent) {
  if (event.key === "Escape" && props.open) emit("close");
}

watch(
  () => props.open,
  (open) => {
    if (open) void loadStatuses();
  },
);
onMounted(() => {
  window.addEventListener("keydown", onKey);
  if (props.open) void loadStatuses();
});
onBeforeUnmount(() => window.removeEventListener("keydown", onKey));

defineExpose({ shown, statuses, query, pick, remove });
</script>

<template>
  <aside v-show="open" class="library" data-role="library-panel" aria-label="我的课程与论文">
    <div class="head">
      <input
        v-model="query"
        type="search"
        spellcheck="false"
        placeholder="筛选课程 / 论文"
        aria-label="筛选课程或论文"
        data-role="library-filter"
      />
      <button type="button" class="icon" title="收起列表" data-action="collapse-library" @click="emit('close')">
        ⌘
      </button>
    </div>

    <div class="actions">
      <button type="button" class="primary" data-action="library-add-course" @click="emit('add')">
        ＋ 课程
      </button>
      <button type="button" class="primary" data-action="library-add-paper" @click="emit('add-paper')">
        📄 论文
      </button>
      <button type="button" class="ghost" data-action="library-discover" @click="emit('discover')">
        ⌕ 探索
      </button>
    </div>

    <p v-if="store.error" class="error" data-role="library-error">{{ store.error }}</p>

    <nav class="list" data-role="library-list">
      <template v-if="shown.courses.length">
        <p class="group">课程</p>
        <button
          v-for="course in shown.courses"
          :key="course.id"
          type="button"
          class="item"
          :class="{ active: course.id === store.activeCourseId, busy: busyId === course.id }"
          :data-course-id="course.id"
          :data-kind="course.kind || 'course'"
          :aria-current="course.id === store.activeCourseId ? 'page' : undefined"
          @click="pick(course)"
        >
          <span class="glyph">🎬</span>
          <span class="text">
            <span class="title">{{ course.title }}</span>
            <span v-if="course.instructor" class="sub">{{ course.instructor }}</span>
            <span v-if="statusLine(course.id)" class="sub status">{{ statusLine(course.id) }}</span>
          </span>
          <span
            v-if="course.id !== store.activeCourseId"
            class="x"
            role="button"
            title="从列表移除"
            data-action="remove-course"
            :data-course-remove="course.id"
            @click.stop="remove(course)"
          >×</span>
          <span v-else class="now">当前</span>
        </button>
      </template>

      <template v-if="shown.papers.length">
        <p class="group">论文</p>
        <button
          v-for="course in shown.papers"
          :key="course.id"
          type="button"
          class="item"
          :class="{ active: course.id === store.activeCourseId, busy: busyId === course.id }"
          :data-course-id="course.id"
          data-kind="paper"
          :aria-current="course.id === store.activeCourseId ? 'page' : undefined"
          @click="pick(course)"
        >
          <span class="glyph">📄</span>
          <span class="text">
            <span class="title">{{ course.title }}</span>
            <span v-if="course.instructor" class="sub">{{ course.instructor }}</span>
            <span v-if="statusLine(course.id)" class="sub status">{{ statusLine(course.id) }}</span>
          </span>
          <span
            v-if="course.id !== store.activeCourseId"
            class="x"
            role="button"
            title="从列表移除"
            data-action="remove-course"
            :data-course-remove="course.id"
            @click.stop="remove(course)"
          >×</span>
          <span v-else class="now">当前</span>
        </button>
      </template>

      <p v-if="empty" class="empty" data-role="library-empty">
        {{ query.trim() ? "没有匹配的内容。" : "还没有课程或论文。" }}
      </p>
    </nav>
  </aside>
</template>

<style scoped>
.library {
  flex: 0 0 300px;
  display: flex;
  flex-direction: column;
  width: 300px;
  min-height: 0;
  border-right: 1px solid var(--line);
  background: var(--panel);
}
.head {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 10px 10px 6px;
}
.head input {
  flex: 1;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 13px;
  outline: none;
}
.head input:focus {
  border-color: var(--accent);
}
.icon {
  width: 30px;
  height: 30px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.icon:hover {
  background: var(--bg-hover);
  color: var(--fg);
}
.actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  padding: 4px 10px 10px;
  border-bottom: 1px solid var(--line);
}
.primary,
.ghost {
  height: 28px;
  padding: 0 12px;
  border-radius: 999px;
  font-size: 13px;
  cursor: pointer;
}
.primary {
  border: 0;
  background: var(--accent-soft);
  color: var(--fg);
}
.primary:hover {
  background: var(--bg-active);
}
.ghost {
  border: 1px solid var(--line);
  background: transparent;
  color: var(--fg-dim);
}
.ghost:hover {
  color: var(--fg);
  border-color: var(--accent);
}
.error {
  margin: 6px 10px;
  color: var(--danger);
  font-size: 12px;
}
.list {
  flex: 1;
  min-height: 0;
  padding: 4px 8px 14px;
  overflow-y: auto;
}
.group {
  margin: 12px 8px 4px;
  font-size: 12px;
  color: var(--fg-dim);
}
.item {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  width: 100%;
  padding: 8px 8px 8px 10px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--fg);
  text-align: left;
  cursor: pointer;
}
.item:hover {
  background: var(--bg-hover);
}
.item.active {
  background: var(--accent-soft);
}
.item.busy {
  opacity: 0.6;
}
.glyph {
  flex: 0 0 auto;
  margin-top: 2px;
  font-size: 15px;
  line-height: 1.2;
}
.text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.title {
  font-size: 14px;
  line-height: 1.35;
  overflow: hidden;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
}
.sub {
  font-size: 12px;
  color: var(--fg-dim);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.status {
  font-variant-numeric: tabular-nums;
}
.x {
  flex: 0 0 auto;
  padding: 0 4px;
  color: var(--fg-dim);
  font-size: 16px;
  line-height: 1.2;
  cursor: pointer;
}
.x:hover {
  color: var(--danger);
}
.now {
  flex: 0 0 auto;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--bg-active);
  color: var(--fg-dim);
  font-size: 11px;
}
.empty {
  margin: 24px 10px;
  color: var(--fg-dim);
  font-size: 13px;
}
</style>
