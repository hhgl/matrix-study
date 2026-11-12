<script setup lang="ts">
// Titlebar course switcher. Lists the course packages and switches the active
// one; adding a package is delegated to App (the dialog lives there).
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useCoursesStore } from "../stores/courses";

const emit = defineEmits<{ switched: []; add: [] }>();
const store = useCoursesStore();
const open = ref(false);
const busyId = ref("");
const root = ref<HTMLElement | null>(null);

const current = computed(() => store.active);

function toggle() {
  open.value = !open.value;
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

function requestAdd() {
  open.value = false;
  emit("add");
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
      <button
        v-for="course in store.courses"
        :key="course.id"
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
          <span class="option-name">{{ course.title }}</span>
          <span class="option-path">{{ course.path }}</span>
        </span>
        <span v-if="busyId === course.id" class="busy">切换中…</span>
      </button>
      <div class="footer">
        <button type="button" class="add" data-action="add-course" @click="requestAdd">
          ＋ 添加课程…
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
.option-name {
  font-size: 12px;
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
