<script setup lang="ts">
// "Add course" dialog: point at a directory, scan it (videos / PDF /
// transcripts / index), then register it as a course package.
import { computed, ref, watch } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { useCoursesStore } from "../stores/courses";
import type { Course, CourseScan } from "../api";

const props = defineProps<{ visible: boolean }>();
const emit = defineEmits<{ close: []; added: [course: Course] }>();
const store = useCoursesStore();

const path = ref("");
const title = ref("");
const instructor = ref("");
const scan = ref<CourseScan | null>(null);
const scanning = ref(false);
const adding = ref(false);
const error = ref("");

watch(
  () => props.visible,
  (visible) => {
    if (!visible) return;
    path.value = "";
    title.value = "";
    instructor.value = "";
    scan.value = null;
    error.value = "";
    scanning.value = false;
    adding.value = false;
  },
);

const canAdd = computed(
  () =>
    !!scan.value &&
    (scan.value.videos.length > 0 || scan.value.pdf !== null) &&
    !adding.value,
);

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

async function doScan() {
  const target = path.value.trim();
  if (!target) {
    error.value = "请填写课程目录";
    return;
  }
  scanning.value = true;
  error.value = "";
  try {
    const result = await store.scan(target);
    scan.value = result;
    title.value = result.title;
  } catch (e) {
    scan.value = null;
    error.value = message(e);
  } finally {
    scanning.value = false;
  }
}

async function pickFolder() {
  error.value = "";
  try {
    const picked = await open({
      directory: true,
      multiple: false,
      title: "选择课程目录",
    });
    const target = Array.isArray(picked) ? picked[0] : picked;
    if (!target) return;
    path.value = target;
    await doScan();
  } catch (e) {
    error.value = message(e);
  }
}

async function submit() {
  if (!canAdd.value) return;
  adding.value = true;
  error.value = "";
  try {
    const course = await store.add(
      path.value.trim(),
      title.value.trim() || null,
      instructor.value.trim() || null,
    );
    emit("added", course);
  } catch (e) {
    error.value = message(e);
  } finally {
    adding.value = false;
  }
}
</script>

<template>
  <div v-if="visible" class="backdrop" data-add-course-dialog @click.self="emit('close')">
    <div class="dialog" role="dialog" aria-label="添加课程">
      <header class="head">
        <h2>添加课程</h2>
        <button type="button" class="close" data-action="close-add-course" @click="emit('close')">
          ✕
        </button>
      </header>

      <p class="hint">
        选择一个文件夹，里面放课程视频（可含一份 PDF 教材）；转写稿放在
        <code>transcripts/</code>，索引放在 <code>data/</code>。
      </p>

      <label class="field">
        <span>课程目录</span>
        <div class="row">
          <input
            v-model="path"
            type="text"
            spellcheck="false"
            placeholder="/Users/you/Videos/某门课"
            data-role="course-path"
            @keydown.enter="doScan"
          />
          <button
            type="button"
            class="secondary"
            :disabled="scanning"
            data-action="pick-course-dir"
            @click="pickFolder"
          >
            选择目录…
          </button>
          <button
            type="button"
            class="secondary"
            :disabled="scanning"
            data-action="scan-course"
            @click="doScan"
          >
            {{ scanning ? "扫描中…" : "扫描" }}
          </button>
        </div>
      </label>

      <div v-if="scan" class="scan" data-role="scan-summary">
        <ul class="facts">
          <li>
            <span class="label">视频</span>
            <span data-role="scan-videos">{{ scan.videos.length }} 个</span>
          </li>
          <li>
            <span class="label">PDF</span>
            <span data-role="scan-pdf">{{ scan.pdf ?? "无" }}</span>
          </li>
          <li>
            <span class="label">转写稿</span>
            <span data-role="scan-transcripts">{{ scan.transcriptFiles }} 个</span>
          </li>
          <li>
            <span class="label">章节索引</span>
            <span>{{ scan.hasIndex ? "已有" : "无（将只显示视频列表）" }}</span>
          </li>
        </ul>
        <ul v-if="scan.videos.length" class="files">
          <li v-for="name in scan.videos.slice(0, 5)" :key="name">{{ name }}</li>
          <li v-if="scan.videos.length > 5" class="more">
            还有 {{ scan.videos.length - 5 }} 个…
          </li>
        </ul>
      </div>

      <template v-if="scan">
        <label class="field">
          <span>课程名称</span>
          <input v-model="title" type="text" data-role="course-title" />
        </label>
        <label class="field">
          <span>授课教师（可选）</span>
          <input v-model="instructor" type="text" data-role="course-instructor" />
        </label>
      </template>

      <p v-if="error" class="error" data-role="course-error">{{ error }}</p>

      <footer class="foot">
        <button type="button" class="ghost" data-action="cancel-add-course" @click="emit('close')">
          取消
        </button>
        <button
          type="button"
          class="primary"
          :disabled="!canAdd"
          data-action="confirm-add-course"
          @click="submit"
        >
          {{ adding ? "添加中…" : "添加课程" }}
        </button>
      </footer>
    </div>
  </div>
</template>

<style scoped>
.backdrop {
  position: fixed;
  inset: 0;
  z-index: 100;
  display: grid;
  place-items: center;
  background: rgba(0, 0, 0, 0.45);
}
.dialog {
  width: min(560px, calc(100vw - 48px));
  padding: 16px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--bg-elev);
  color: var(--fg);
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.45);
}
.head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}
h2 {
  margin: 0;
  font-size: 14px;
}
.close {
  border: 0;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.hint {
  margin: 0 0 12px;
  color: var(--fg-dim);
  font-size: 11px;
  line-height: 1.6;
}
code {
  padding: 1px 4px;
  border-radius: 4px;
  background: var(--bg);
}
.field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-bottom: 10px;
  font-size: 12px;
}
.row {
  display: flex;
  gap: 8px;
}
input {
  flex: 1;
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg);
  color: var(--fg);
  font-size: 12px;
}
.scan {
  margin: 4px 0 10px;
  padding: 8px;
  border: 1px solid var(--line);
  border-radius: 8px;
}
.facts {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 16px;
  margin: 0;
  padding: 0;
  list-style: none;
  font-size: 12px;
}
.label {
  margin-right: 4px;
  color: var(--fg-dim);
}
.files {
  margin: 8px 0 0;
  padding-left: 16px;
  color: var(--fg-dim);
  font-size: 11px;
}
.more {
  list-style: none;
  margin-left: -12px;
}
.error {
  margin: 4px 0;
  color: var(--danger, #e06c75);
  font-size: 12px;
}
.foot {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 12px;
}
button {
  height: 28px;
  padding: 0 12px;
  border-radius: 6px;
  font-size: 12px;
  cursor: pointer;
}
.secondary,
.ghost {
  border: 1px solid var(--line);
  background: var(--bg);
  color: var(--fg);
}
.primary {
  border: 1px solid var(--accent);
  background: var(--accent);
  color: #fff;
}
.primary:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
</style>
