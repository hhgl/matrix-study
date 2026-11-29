<script setup lang="ts">
// Titlebar course switcher. Lists the course packages and switches the active
// one; adding a package is delegated to App (the dialog lives there).
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { courseStatuses, type CourseStatus } from "../api";
import { useCoursesStore } from "../stores/courses";

const emit = defineEmits<{ switched: []; add: []; "add-paper": []; discover: [] }>();
const store = useCoursesStore();
const open = ref(false);
const busyId = ref("");
const removingId = ref("");
const root = ref<HTMLElement | null>(null);

const current = computed(() => store.active);
const statuses = ref<Record<string, CourseStatus>>({});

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

async function toggle() {
  open.value = !open.value;
  if (open.value) await loadStatuses();
}

async function pick(id: string) {
  if (id === store.activeCourseId) {
    open.value = false;
    return;
  }
  busyId.value = id;
  try {
    await store.switchTo(id);
    open.value = false;
    emit("switched");
  } catch {
    // The store keeps `error`; the menu stays open so the user can retry.
  } finally {
    busyId.value = "";
  }
}

async function remove(id: string) {
  const course = store.courses.find((item) => item.id === id);
  if (!course) return;
  if (id === store.activeCourseId) return;
  // `confirm` is missing in some headless DOMs, so degrade to "yes" there.
  const ask = (globalThis as { confirm?: (message: string) => boolean }).confirm;
  const message = `从课程列表中移除《${course.title}》？\n磁盘上的视频和讲义不会被删除。`;
  if (ask && !ask(message)) return;
  removingId.value = id;
  try {
    await store.remove(id);
  } finally {
    removingId.value = "";
  }
}

function requestAdd() {
  open.value = false;
  emit("add");
}

function requestDiscover() {
  open.value = false;
  emit("discover");
}

function requestAddPaper() {
  open.value = false;
  emit("add-paper");
}

function onDocPointer(event: PointerEvent) {
  if (!open.value || !root.value) return;
  if (!root.value.contains(event.target as Node)) open.value = false;
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape" && open.value) open.value = false;
}

onMounted(() => {
  document.addEventListener("pointerdown", onDocPointer);
  document.addEventListener("keydown", onKeydown);
});
onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onDocPointer);
  document.removeEventListener("keydown", onKeydown);
});
</script>

<template>
  <div ref="root" class="course-switcher" data-course-switcher>
    <button
      type="button"
      class="trigger"
      :title="current ? `课程目录：${current.path}` : '切换课程'"
      data-action="open-course-picker"
      @click="toggle"
    >
      <span class="course-title">{{ current?.title ?? "课程" }}</span>
      <span class="caret" aria-hidden="true">▾</span>
    </button>

    <div v-if="open" class="menu" role="menu" data-course-menu>
      <div class="group-title">课程</div>
      <p v-if="store.courses.length === 0" class="empty">还没有课程</p>
      <div v-for="course in store.courses" :key="course.id" class="option-row">
        <button
          type="button"
          role="menuitemradio"
          class="option"
          :class="{ selected: course.id === store.activeCourseId }"
          :aria-checked="course.id === store.activeCourseId"
          :data-course-id="course.id"
          @click="pick(course.id)"
        >
          <span class="check">{{ course.id === store.activeCourseId ? "✓" : "" }}</span>
          <span class="option-body">
            <span class="option-name">
              <span v-if="course.kind === 'paper'" class="kind-badge" title="论文">📄</span>
              {{ course.title }}
            </span>
            <span class="option-path">{{ course.path }}</span>
            <span
              v-if="statusLine(course.id)"
              class="option-status"
              data-role="course-status"
              :data-course-status="course.id"
              >{{ statusLine(course.id) }}</span
            >
          </span>
          <span v-if="busyId === course.id" class="busy">切换中…</span>
        </button>
        <button
          v-if="course.id !== store.activeCourseId"
          type="button"
          class="remove"
          title="从列表移除（不删除磁盘文件）"
          data-action="remove-course"
          :data-course-remove="course.id"
          :disabled="removingId === course.id"
          @click.stop="remove(course.id)"
        >
          ×
        </button>
      </div>
      <div class="footer">
        <button type="button" class="add" data-action="add-course" @click="requestAdd">
          ＋ 添加课程…
        </button>
        <button type="button" class="add" data-action="add-paper" @click="requestAddPaper">
          📄 添加论文…
        </button>
        <button type="button" class="add" data-action="open-discover" @click="requestDiscover">
          ⌕ 探索 arXiv…
        </button>
      </div>
      <p v-if="store.error" class="error">{{ store.error }}</p>
    </div>
  </div>
</template>

<style scoped>
.course-switcher {
  position: relative;
  display: inline-flex;
}
.trigger {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 12px;
  cursor: pointer;
  max-width: 220px;
}
.trigger:hover {
  border-color: var(--fg-dim);
}
.course-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.caret {
  color: var(--fg-dim);
  font-size: 10px;
}
.menu {
  position: absolute;
  top: calc(100% + 6px);
  left: 0;
  z-index: 50;
  width: 320px;
  max-height: 60vh;
  overflow-y: auto;
  padding: 6px;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--bg-elev);
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
}
.group-title {
  padding: 4px 8px;
  color: var(--fg-dim);
  font-size: 11px;
}
.empty {
  margin: 4px 8px;
  color: var(--fg-dim);
  font-size: 12px;
}
.option-row {
  display: flex;
  align-items: stretch;
  gap: 4px;
}
.remove {
  flex: 0 0 auto;
  border: 1px solid transparent;
  background: transparent;
  color: var(--fg-dim);
  border-radius: 6px;
  padding: 0 8px;
  font-size: 14px;
  cursor: pointer;
}
.remove:hover {
  color: var(--danger);
  border-color: var(--line);
}
.option {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 6px 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--fg);
  text-align: left;
  cursor: pointer;
}
.option:hover {
  background: var(--bg-hover);
}
.option.selected {
  background: var(--bg-active, var(--bg-hover));
}
.check {
  width: 12px;
  color: var(--accent);
  font-size: 11px;
}
.option-body {
  display: flex;
  flex: 1;
  flex-direction: column;
  min-width: 0;
}
.kind-badge {
  margin-right: 2px;
}

.option-name {
  font-size: 12px;
}
.option-status {
  color: var(--fg-dim);
  font-size: 11px;
}
.option-path {
  overflow: hidden;
  color: var(--fg-dim);
  font-size: 10px;
  text-overflow: ellipsis;
  white-space: nowrap;
  direction: rtl;
  text-align: left;
}
.busy {
  color: var(--fg-dim);
  font-size: 11px;
}
.footer {
  margin-top: 6px;
  padding-top: 6px;
  border-top: 1px solid var(--line);
}
.add {
  width: 100%;
  padding: 6px 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--accent);
  font-size: 12px;
  text-align: left;
  cursor: pointer;
}
.add:hover {
  background: var(--bg-hover);
}
.error {
  margin: 6px 8px 2px;
  color: var(--danger, #e06c75);
  font-size: 11px;
}
</style>
