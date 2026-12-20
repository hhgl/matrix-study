<script setup lang="ts">
// alphaXiv-style course column: every course in one list with a status line
// and a one-click switch. Sits to the right of the icon rail and collapses
// when the user wants the whole width. `focus` decides what it holds: the
// courses column and the papers column are the same component shown one kind
// at a time, so the two never mix.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { courseStatuses, type Course, type CourseStatus, type PaperGroup } from "../api";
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
  (event: "discover-bili"): void;
  (event: "analyze-group", paperIds: string[], name: string, groupId?: string): void;
}>();

const store = useCoursesStore();
const statuses = ref<Record<string, CourseStatus>>({});
const busyId = ref("");
const removingId = ref("");
const query = ref("");
const creatingGroup = ref(false);
const newGroupName = ref("");
const renamingId = ref("");
const renameName = ref("");
const groupBusy = ref(false);
/** Tree state: a collapsed section id hides its papers; searching always shows matches. */
const collapsedSections = ref<Record<string, boolean>>({});
const papersCollapsed = ref(false);
// ---- 课程分组 ----
const GROUP_COLLAPSE_KEY = "matrixstudy-course-groups-collapsed";
function readCollapsedGroups(): string[] {
  try {
    const raw = JSON.parse(localStorage.getItem(GROUP_COLLAPSE_KEY) ?? "[]");
    return Array.isArray(raw) ? raw.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}
const collapsedGroups = ref<string[]>(readCollapsedGroups());
function toggleCourseGroup(name: string) {
  const i = collapsedGroups.value.indexOf(name);
  if (i === -1) collapsedGroups.value.push(name);
  else collapsedGroups.value.splice(i, 1);
  localStorage.setItem(GROUP_COLLAPSE_KEY, JSON.stringify(collapsedGroups.value));
}
const isCourseGroupCollapsed = (name: string) => collapsedGroups.value.includes(name);
const allGroupNames = computed(() => {
  const names: string[] = [];
  for (const c of store.courses.filter(isOther)) {
    const g = c.group?.trim();
    if (g && !names.includes(g)) names.push(g);
  }
  return names;
});
interface CourseBucket {
  name: string | null;
  courses: Course[];
}
const courseBuckets = computed(() => {
  const order: (string | null)[] = [];
  const map = new Map<string | null, Course[]>();
  for (const c of courses.value) {
    const name = c.group?.trim() || null;
    if (!map.has(name)) {
      map.set(name, []);
      order.push(name);
    }
    map.get(name)!.push(c);
  }
  const named = order
    .filter((n): n is string => n !== null)
    .map((n) => ({ name: n, courses: map.get(n)! }));
  const loose: CourseBucket[] = order.includes(null)
    ? [{ name: null, courses: map.get(null)! }]
    : [];
  // named groups keep first-seen order; 未分组 always last
  return { buckets: [...named, ...loose], hasGroups: named.length > 0 };
});
const courseGroupEditId = ref("");
const courseGroupEditName = ref("");
async function assignCourseGroup(courseId: string, value: string) {
  if (value === "__new__") {
    courseGroupEditId.value = courseId;
    courseGroupEditName.value = "";
    return;
  }
  courseGroupEditId.value = "";
  try {
    await store.setGroup(courseId, value.trim() || null);
  } catch {
    // store.error carries the message; the row stays as it was
  }
}
function onCourseGroupChange(courseId: string, e: Event) {
  void assignCourseGroup(courseId, (e.target as HTMLSelectElement).value);
}
async function confirmCourseNewGroup() {
  const name = courseGroupEditName.value.trim();
  if (!name || !courseGroupEditId.value) return;
  await assignCourseGroup(courseGroupEditId.value, name);
}
function cancelCourseNewGroup() {
  courseGroupEditId.value = "";
  courseGroupEditName.value = "";
}
const searchActive = computed(() => !!query.value.trim());
const papersHidden = computed(() => !searchActive.value && papersCollapsed.value);

function matches(course: Course): boolean {
  const q = query.value.trim().toLowerCase();
  if (!q || course.title.toLowerCase().includes(q) || (course.instructor ?? "").toLowerCase().includes(q)) return true;
  const number = /^(?:ts\s*)?(\d{2})\.?\s*(\d{3})$/i.exec(q);
  return course.kind === "spec" && !!number && course.title.includes(`${number[1]}.${number[2]}`);
}
const kindOf = (course: Course) => course.kind ?? "";
const isPaper = (course: Course) => kindOf(course) === "paper";
const isSpec = (course: Course) => kindOf(course) === "spec";
const isOther = (course: Course) => !isPaper(course) && !isSpec(course);
const courses = computed(() => (focus.value === "course" ? store.courses.filter((c) => isOther(c) && matches(c)) : []));
const allPapers = computed(() => store.courses.filter(isPaper));
const papers = computed(() => (isPaperFocus.value ? allPapers.value.filter(matches).reverse() : []));
const specs = computed(() => (isSpecFocus.value ? store.courses.filter((c) => isSpec(c) && matches(c)).reverse() : []));
const empty = computed(() => !courses.value.length && !papers.value.length && !specs.value.length);

interface PaperSection {
  id: string;
  name: string;
  group: PaperGroup | null;
  papers: Course[];
}
const paperSections = computed<PaperSection[]>(() => {
  if (!isPaperFocus.value) return [];
  const groups = store.paperGroups;
  if (!groups.length) return [{ id: "", name: "论文", group: null, papers: papers.value }];
  const groupedIds = new Set(groups.flatMap((group) => group.paperIds));
  const filtering = !!query.value.trim();
  const sections: PaperSection[] = groups
    .map((group) => ({
      id: group.id,
      name: group.name,
      group,
      papers: papers.value.filter((paper) => group.paperIds.includes(paper.id)),
    }))
    .filter((section) => !filtering || section.papers.length > 0);
  const ungrouped = papers.value.filter((paper) => !groupedIds.has(paper.id));
  if (ungrouped.length) {
    sections.push({ id: "__ungrouped__", name: "未分组", group: null, papers: ungrouped });
  }
  return sections;
});
const hasGroups = computed(() => store.paperGroups.length > 0);

function groupOf(paperId: string): string {
  return store.paperGroups.find((group) => group.paperIds.includes(paperId))?.id ?? "";
}

/** All existing papers in a group, ignoring the current search filter. */
function groupMembers(group: PaperGroup): Course[] {
  return allPapers.value.filter((paper) => group.paperIds.includes(paper.id)).reverse();
}

function paperCount(group: PaperGroup): number {
  return groupMembers(group).length;
}

async function createGroup() {
  const name = newGroupName.value.trim();
  if (!name || groupBusy.value) return;
  groupBusy.value = true;
  try {
    await store.createGroup(name);
    newGroupName.value = "";
    creatingGroup.value = false;
  } catch {
    // the store keeps `error`
  } finally {
    groupBusy.value = false;
  }
}

function startRename(group: PaperGroup) {
  renamingId.value = group.id;
  renameName.value = group.name;
}

async function submitRename(group: PaperGroup) {
  const name = renameName.value.trim();
  if (!name || groupBusy.value) return;
  groupBusy.value = true;
  try {
    await store.renameGroup(group.id, name);
    renamingId.value = "";
    renameName.value = "";
  } catch {
    // keep the input open so the user can fix the name
  } finally {
    groupBusy.value = false;
  }
}

async function removeGroup(group: PaperGroup) {
  const ask = (globalThis as { confirm?: (message: string) => boolean }).confirm;
  if (ask && !ask(`删除分组《${group.name}》？\n组内的论文不会被删除，只会变为未分组。`)) return;
  groupBusy.value = true;
  try {
    await store.deleteGroup(group.id);
    if (renamingId.value === group.id) renamingId.value = "";
  } catch {
    // the store keeps `error`
  } finally {
    groupBusy.value = false;
  }
}

async function assignGroup(course: Course, event: Event) {
  const target = event.target as HTMLSelectElement;
  const groupId = target.value || null;
  try {
    await store.setPaperGroup(course.id, groupId);
  } catch {
    target.value = groupOf(course.id);
  }
}

function analyzeGroup(group: PaperGroup) {
  const ids = groupMembers(group).map((paper) => paper.id);
  if (ids.length < 2) return;
  emit("analyze-group", ids, group.name, group.id);
}

function isCollapsed(id: string): boolean {
  return !searchActive.value && !!collapsedSections.value[id];
}

function toggleSection(id: string) {
  collapsedSections.value = { ...collapsedSections.value, [id]: !collapsedSections.value[id] };
}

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

defineExpose({
  courses,
  papers,
  specs,
  statuses,
  query,
  pick,
  remove,
  focus,
  paperSections,
  createGroup,
  submitRename,
  removeGroup,
  assignGroup,
  analyzeGroup,
  groupOf,
  collapsedSections,
  papersCollapsed,
  papersHidden,
  isCollapsed,
  toggleSection,
  courseBuckets,
  collapsedGroups,
  allGroupNames,
  toggleCourseGroup,
  isCourseGroupCollapsed,
  assignCourseGroup,
  onCourseGroupChange,
  confirmCourseNewGroup,
  cancelCourseNewGroup,
  courseGroupEditId,
  courseGroupEditName,
});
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
        📑 添加协议
      </button>
      <button v-if="focus === 'course'" type="button" class="ghost" data-action="library-discover" @click="emit('discover-bili')">
        ⌕ 探索课程
      </button>
      <button v-else-if="focus === 'paper'" type="button" class="ghost" data-action="library-discover" @click="emit('discover')">
        ⌕ 探索 arXiv
      </button>
      <button v-if="focus === 'paper'" type="button" class="ghost" data-action="library-new-group" @click="creatingGroup = !creatingGroup">
        ＋ 新建分组
      </button>
    </div>

    <form v-if="isPaperFocus && creatingGroup" class="group-form" data-role="new-group-form" @submit.prevent="createGroup">
      <input
        v-model="newGroupName"
        type="text"
        maxlength="40"
        placeholder="分组名称"
        aria-label="新分组名称"
        data-role="new-group-name"
        class="group-input"
      />
      <button type="submit" class="group-btn" data-action="new-group-confirm" :disabled="groupBusy || !newGroupName.trim()">创建</button>
      <button type="button" class="group-btn" data-action="new-group-cancel" @click="creatingGroup = false; newGroupName = ''">取消</button>
    </form>

    <p v-if="store.error" class="error" data-role="library-error">{{ store.error }}</p>

    <nav class="list" data-role="library-list">
      <template v-if="focus === 'course'">
      <p class="group">课程</p>
      <template v-for="bucket in courseBuckets.buckets" :key="bucket.name ?? '__ungrouped__'">
      <button
        v-if="courseBuckets.hasGroups"
        type="button"
        class="item course-group-head"
        :data-course-group-head="bucket.name ?? '未分组'"
        :aria-expanded="!isCourseGroupCollapsed(bucket.name ?? '未分组')"
        @click="toggleCourseGroup(bucket.name ?? '未分组')"
      >
        <span class="glyph caret">{{ isCourseGroupCollapsed(bucket.name ?? '未分组') ? "▸" : "▾" }}</span>
        <span class="text"><span class="title">{{ bucket.name ?? "未分组" }}</span></span>
        <span class="now">{{ bucket.courses.length }}</span>
      </button>
      <template v-if="!courseBuckets.hasGroups || !isCourseGroupCollapsed(bucket.name ?? '未分组')">
      <div
        v-for="course in bucket.courses"
        :key="course.id"
        role="button"
        tabindex="0"
        class="item"
        :class="{ active: course.id === store.activeCourseId, busy: busyId === course.id }"
        :data-course-id="course.id"
        data-kind="course"
        :aria-current="course.id === store.activeCourseId ? 'page' : undefined"
        @click="pick(course)"
        @keydown.enter.prevent="pick(course)"
      >
        <span class="glyph">🎬</span>
        <span class="text">
          <span class="title">{{ course.title }}</span>
          <span v-if="course.instructor" class="sub">{{ course.instructor }}</span>
          <span v-if="statusLine(course.id)" class="sub status">{{ statusLine(course.id) }}</span>
        </span>
        <select
          class="course-group-select"
          :data-course-group-select="course.id"
          :aria-label="`移动 ${course.title} 到分组`"
          :value="course.group ?? ''"
          title="移动到分组"
          @click.stop
          @change.stop="onCourseGroupChange(course.id, $event)"
        >
          <option value="">未分组</option>
          <option v-for="g in allGroupNames" :key="g" :value="g">{{ g }}</option>
          <option value="__new__">＋ 新建分组…</option>
        </select>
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
        <div
          v-if="courseGroupEditId === course.id"
          class="course-group-edit"
          @click.stop
        >
          <input
            v-model="courseGroupEditName"
            type="text"
            maxlength="30"
            class="group-input"
            placeholder="分组名称"
            :data-course-group-new-input="course.id"
            @keydown.enter.prevent="confirmCourseNewGroup"
          />
          <button type="button" class="group-btn" data-action="course-group-confirm" :disabled="!courseGroupEditName.trim()" @click="confirmCourseNewGroup">确定</button>
          <button type="button" class="group-btn" data-action="course-group-cancel" @click="cancelCourseNewGroup">取消</button>
        </div>
      </div>
      </template>
      </template>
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
      <div class="group-row">
        <button
          type="button"
          class="tree-caret root-caret"
          data-role="papers-root-toggle"
          :aria-expanded="!papersHidden"
          :aria-label="papersHidden ? '展开论文列表' : '收起论文列表'"
          :title="papersHidden ? '展开论文列表' : '收起论文列表'"
          @click="papersCollapsed = !papersCollapsed"
        >{{ papersHidden ? "▸" : "▾" }}</button>
        <p class="group">论文</p>
      </div>
      <template v-if="!papersHidden">
      <template v-for="section in paperSections" :key="section.id || '__all__'">
        <div class="paper-group" :data-group-id="section.group ? section.group.id : undefined">
        <div v-if="section.group" class="paper-group-head">
          <template v-if="renamingId === section.group.id">
            <input
              v-model="renameName"
              type="text"
              maxlength="40"
              class="group-input"
              aria-label="分组名称"
              data-role="rename-group-input"
              :data-group-rename-input="section.group.id"
              @keydown.enter.prevent="submitRename(section.group)"
            />
            <button type="button" class="group-btn" data-action="save-group-name" :data-group-save="section.group.id" :disabled="groupBusy || !renameName.trim()" @click="submitRename(section.group)">保存</button>
            <button type="button" class="group-btn" data-action="cancel-group-rename" @click="renamingId = ''; renameName = ''">取消</button>
          </template>
          <template v-else>
            <button
              type="button"
              class="group-toggle"
              data-action="toggle-group"
              :data-group-toggle="section.group.id"
              :aria-expanded="!isCollapsed(section.group.id)"
              :title="isCollapsed(section.group.id) ? '展开分组' : '收起分组'"
              @click="toggleSection(section.group.id)"
            >
              <span class="caret">{{ isCollapsed(section.group.id) ? "▸" : "▾" }}</span>
              <span class="paper-group-title">{{ section.group?.emoji }}{{ section.group?.emoji ? " " : "" }}{{ section.name }}</span>
              <span class="paper-group-count">{{ paperCount(section.group) }} 篇</span>
            </button>
            <button
              type="button"
              class="group-btn"
              data-action="group-analyze"
              :data-group-analyze="section.group.id"
              :disabled="paperCount(section.group) < 2"
              :title="paperCount(section.group) < 2 ? '至少 2 篇论文才能关联分析' : '用这一组论文做关联分析'"
              @click="analyzeGroup(section.group)"
            >关联分析</button>
            <button type="button" class="group-btn" data-action="rename-group" :data-group-rename="section.group.id" @click="startRename(section.group)">改名</button>
            <button type="button" class="group-btn danger" data-action="delete-group" :data-group-delete="section.group.id" @click="removeGroup(section.group)">删除</button>
          </template>
        </div>
        <button
          v-else-if="hasGroups && section.id === '__ungrouped__'"
          type="button"
          class="group-toggle ungrouped-toggle"
          data-action="toggle-group"
          :data-group-toggle="section.id"
          :aria-expanded="!isCollapsed(section.id)"
          :title="isCollapsed(section.id) ? '展开未分组论文' : '收起未分组论文'"
          @click="toggleSection(section.id)"
        >
          <span class="caret">{{ isCollapsed(section.id) ? "▸" : "▾" }}</span>
          <span class="paper-group-title ungrouped">{{ section.name }}</span>
          <span class="paper-group-count">{{ section.papers.length }} 篇</span>
        </button>
        <div v-if="!isCollapsed(section.id)" class="paper-children">
        <div v-for="course in section.papers" :key="course.id" class="paper-entry">
          <button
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
          <label v-if="hasGroups" class="paper-assign">
            <span>分组</span>
            <select
              data-role="paper-group-select"
              :data-paper-group="course.id"
              :value="groupOf(course.id)"
              :aria-label="`论文《${course.title}》的分组`"
              @change="assignGroup(course, $event)"
            >
              <option value="">未分组</option>
              <option v-for="group in store.paperGroups" :key="group.id" :value="group.id">{{ group.name }}</option>
            </select>
          </label>
        </div>
        </div>
        </div>
      </template>
      </template>
      </template>
      <p v-if="empty" class="empty" data-role="library-empty">
        <template v-if="query.trim()">{{ isPaperFocus ? "没有匹配的论文。" : isSpecFocus ? "没有匹配的协议。" : "没有匹配的课程。" }}</template>
        <template v-else>{{ isPaperFocus ? "还没有论文。点「📄 添加论文」或「⌕ 探索 arXiv」。" : isSpecFocus ? "还没有协议。点「📑 添加协议」从 3GPP 下载（默认 5G）。" : "还没有课程。点「＋ 添加课程」开始。" }}</template>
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
.group-row {
  display: flex;
  align-items: center;
  gap: 2px;
  margin: 12px 8px 4px;
}
.group-row .group {
  margin: 0;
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
.item.course-group-head {
  padding-top: 6px;
  padding-bottom: 6px;
  opacity: 0.85;
}
.item.course-group-head .caret {
  font-size: 10px;
  color: var(--fg-dim);
}
.course-group-select {
  margin-left: auto;
  max-width: 96px;
  font-size: 11px;
  padding: 1px 2px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--fg-dim);
  opacity: 0;
  transition: opacity 0.12s;
}
.item:hover .course-group-select,
.course-group-select:focus {
  opacity: 1;
}
.course-group-edit {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-basis: 100%;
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
.group-form {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  padding: 8px 10px;
  border-bottom: 1px solid var(--line);
}
.group-input {
  flex: 1 1 120px;
  min-width: 0;
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 13px;
  outline: none;
}
.group-input:focus {
  border-color: var(--accent);
}
.group-btn {
  height: 26px;
  padding: 0 8px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: transparent;
  color: var(--fg-dim);
  font-size: 12px;
  cursor: pointer;
}
.group-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--fg);
}
.group-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
.group-btn.danger:hover:not(:disabled) {
  border-color: var(--danger);
  color: var(--danger);
}
.paper-group-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  margin: 10px 4px 2px;
  padding: 4px 4px 4px 8px;
  border-radius: 6px;
  background: var(--bg-elev);
}
.tree-caret {
  flex: 0 0 auto;
  width: 18px;
  height: 18px;
  padding: 0;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--fg-dim);
  font-size: 11px;
  line-height: 1;
  cursor: pointer;
}
.tree-caret:hover {
  background: var(--bg-hover);
  color: var(--fg);
}
.group-toggle {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 2px 0;
  border: 0;
  background: transparent;
  color: var(--fg);
  text-align: left;
  cursor: pointer;
}
.group-toggle:hover .paper-group-title {
  color: var(--accent);
}
.caret {
  flex: 0 0 auto;
  width: 12px;
  font-size: 11px;
  line-height: 1;
  color: var(--fg-dim);
}
.ungrouped-toggle {
  width: 100%;
  margin: 10px 0 2px;
  padding: 4px 8px;
  border-radius: 6px;
}
.ungrouped-toggle:hover {
  background: var(--bg-hover);
}
.paper-children {
  margin-left: 10px;
  padding-left: 6px;
  border-left: 1px solid var(--line);
}
.paper-group-title {
  flex: 1 1 auto;
  min-width: 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--fg);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.paper-group-title.ungrouped {
  margin: 0;
  color: var(--fg-dim);
  font-weight: 500;
}
.paper-group-count {
  font-size: 11px;
  color: var(--fg-dim);
  font-variant-numeric: tabular-nums;
}
.paper-entry {
  margin-bottom: 2px;
}
.paper-assign {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 10px 6px 32px;
  font-size: 11px;
  color: var(--fg-dim);
}
.paper-assign select {
  flex: 1;
  min-width: 0;
  height: 24px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-elev);
  color: var(--fg);
  font-size: 12px;
}
.empty {
  margin: 24px 10px;
  color: var(--fg-dim);
  font-size: 13px;
}
</style>
