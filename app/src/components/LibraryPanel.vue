<script setup lang="ts">
// alphaXiv-style course column: every course in one list with a status line
// and a one-click switch. Sits to the right of the icon rail and collapses
// when the user wants the whole width. `focus` decides what it holds: the
// courses column and the papers column are the same component shown one kind
// at a time, so the two never mix.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { courseStatuses, type Course, type CourseStatus } from "../api";
import { useCoursesStore } from "../stores/courses";

export type LibraryFocus = "course" | "paper" | "spec";
const props = defineProps<{ open: boolean; focus?: LibraryFocus }>();
const focus = computed<LibraryFocus>(() => props.focus ?? "course");
const isPaperFocus = computed(() => focus.value === "paper");
const isSpecFocus = computed(() => focus.value === "spec");
const emit = defineEmits<{
  (event: "close"): void;
  (event: "switched"): void;
  (event: "add"): void;
  (event: "add-paper"): void;
  (event: "discover"): void;
  (event: "add-spec"): void;
  (event: "discover-spec"): void;
  (event: "discover-bili"): void;
}>();

const store = useCoursesStore();
const statuses = ref<Record<string, CourseStatus>>({});
const busyId = ref("");
const removingId = ref("");
const query = ref("");

function matches(course: Course): boolean {
  const q = query.value.trim().toLowerCase();
  return !q || course.title.toLowerCase().includes(q) || (course.instructor ?? "").toLowerCase().includes(q);
}
const kindOf = (course: Course) => course.kind ?? "";
const isPaper = (course: Course) => kindOf(course) === "paper";
const isSpec = (course: Course) => kindOf(course) === "spec";
const isOther = (course: Course) => !isPaper(course) && !isSpec(course);
const courses = computed(() => (focus.value === "course" ? store.courses.filter((c) => isOther(c) && matches(c)) : []));
const papers = computed(() => (isPaperFocus.value ? store.courses.filter((c) => isPaper(c) && matches(c)).reverse() : []));
const specs = computed(() => (isSpecFocus.value ? store.courses.filter((c) => isSpec(c) && matches(c)).reverse() : []));
const empty = computed(() => !courses.value.length && !papers.value.length && !specs.value.length);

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
  const pages = status.textbookPages ?? 0;
  if (pages && status.videos === 0) return `${pages} 页 · 论文 ✓`;
  if (!pages && status.videos === 0 && status.sections > 0) return `${status.sections} 节 · 协议 ✓`;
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
  const message = `从列表中移除课程《${course.title}》？\n磁盘上的文件不会被删除。`;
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

defineExpose({ courses, papers, specs, statuses, query, pick, remove, focus });
</script>

<template>
  <aside
    v-show="open"
    class="library"
    data-role="library-panel"
    :data-focus="focus"
    :aria-label="isPaperFocus ? '我的论文' : isSpecFocus ? '我的协议' : '我的课程'"
  >
    <div class="head">
      <input
        v-model="query"
        type="search"
        spellcheck="false"
        :placeholder="isPaperFocus ? '筛选论文' : isSpecFocus ? '筛选协议' : '筛选课程'"
        :aria-label="isPaperFocus ? '筛选论文' : isSpecFocus ? '筛选协议' : '筛选课程'"
        data-role="library-filter"
      />
      <button type="button" class="icon" title="收起列表" data-action="collapse-library" @click="emit('close')">
        ⌘
      </button>
    </div>

    <div class="actions">
      <button v-if="focus === 'course'" type="button" class="primary" data-action="library-add-course" @click="emit('add')">
        ＋ 添加课程
      </button>
      <button v-else-if="focus === 'paper'" type="button" class="primary" data-action="library-add-paper" @click="emit('add-paper')">
        📄 添加论文
      </button>
      <button v-else type="button" class="primary" data-action="library-add-spec" @click="emit('add-spec')">
        📐 添加协议
      </button>
      <button v-if="focus === 'spec'" type="button" class="ghost" data-action="library-discover" @click="emit('discover-spec')">
        ⌕ 探索 3GPP
      </button>
      <button v-else-if="focus === 'course'" type="button" class="ghost" data-action="library-discover" @click="emit('discover-bili')">
        ⌕ 探索课程
      </button>
      <button v-else type="button" class="ghost" data-action="library-discover" @click="emit('discover')">
        ⌕ 探索 arXiv
      </button>
    </div>

    <p v-if="store.error" class="error" data-role="library-error">{{ store.error }}</p>

    <nav class="list" data-role="library-list">
      <template v-if="focus === 'course'">
      <p class="group">课程</p>
      <button
        v-for="course in courses"
        :key="course.id"
        type="button"
        class="item"
        :class="{ active: course.id === store.activeCourseId, busy: busyId === course.id }"
        :data-course-id="course.id"
        data-kind="course"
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
      <template v-else-if="isSpecFocus">
      <p class="group">协议</p>
      <button
        v-for="course in specs"
        :key="course.id"
        type="button"
        class="item"
        :class="{ active: course.id === store.activeCourseId, busy: busyId === course.id }"
        :data-course-id="course.id"
        data-kind="spec"
        :aria-current="course.id === store.activeCourseId ? 'page' : undefined"
        @click="pick(course)"
      >
        <span class="glyph">📐</span>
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
      <template v-else>
      <p class="group">论文</p>
      <button
        v-for="course in papers"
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
        <template v-if="query.trim()">{{ isPaperFocus ? "没有匹配的论文。" : isSpecFocus ? "没有匹配的协议。" : "没有匹配的课程。" }}</template>
        <template v-else>{{ isPaperFocus ? "还没有论文。点「📄 添加论文」或「⌕ 探索 arXiv」。" : isSpecFocus ? "还没有协议。点「📐 添加协议」从 3GPP 下载（默认 5G）。" : "还没有课程。点「＋ 添加课程」开始。" }}</template>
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
