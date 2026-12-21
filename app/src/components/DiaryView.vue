<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from "vue";
import {
  listDiaryMonth,
  readDiary,
  saveDiary,
  saveDiaryImage,
  diaryAssetsDir,
  toAssetUrl,
  todayDiaryDraft,
  type DiaryDaySummary,
} from "../api";
import {
  blobToBase64,
  computeStreak,
  daysInMonth,
  extractImageRefs,
  imageExtForMime,
  localMidnightMs,
  monthOf,
  shiftDay,
  todayIso,
} from "../lib/diary";

const emit = defineEmits<{ (event: "close"): void }>();

const MOODS = ["", "好", "平静", "累", "糟"] as const;

const today = todayIso();
const month = ref(monthOf(today));
const selected = ref(today);
const entries = ref<DiaryDaySummary[]>([]);
const streakDates = ref<string[]>([]);

const body = ref("");
const mood = ref<string>("");
const tagsText = ref("");
const baseMtimeNs = ref<number | null>(null);
const loaded = ref(false);
const dirty = ref(false);
const saving = ref(false);
const conflict = ref(false);
const status = ref("");
const draft = ref("");
const editorEl = ref<HTMLTextAreaElement | null>(null);
const pasting = ref(false);
const assetsDir = ref("");

/// Images referenced by the current body, for the preview strip.
const imageRefs = computed(() => extractImageRefs(body.value));

function assetSrc(relativePath: string): string {
  return assetsDir.value
    ? toAssetUrl(`${assetsDir.value}/${relativePath}`)
    : "";
}

const entryByDate = computed(() => {
  const map = new Map<string, DiaryDaySummary>();
  for (const e of entries.value) map.set(e.date, e);
  return map;
});

const streak = computed(() => computeStreak(streakDates.value, today));

const monthLabel = computed(() => {
  const [y, m] = month.value.split("-").map(Number);
  return `${y} 年 ${m} 月`;
});

interface CalendarCell {
  date: string | null;
  day: number;
}

const calendar = computed<CalendarCell[]>(() => {
  const [y, m] = month.value.split("-").map(Number);
  const first = new Date(y, m - 1, 1);
  const lead = first.getDay(); // 0 = Sunday
  const cells: CalendarCell[] = [];
  for (let i = 0; i < lead; i += 1) cells.push({ date: null, day: 0 });
  const total = daysInMonth(y, m);
  for (let d = 1; d <= total; d += 1) {
    cells.push({ date: `${month.value}-${String(d).padStart(2, "0")}`, day: d });
  }
  return cells;
});

async function loadMonth(which: string): Promise<void> {
  const [current, previous] = await Promise.all([
    listDiaryMonth(which),
    listDiaryMonth(shiftDay(`${which}-01`, -1).slice(0, 7)),
  ]);
  month.value = which;
  entries.value = current;
  streakDates.value = [...current, ...previous].map((e) => e.date);
}

async function loadEntry(date: string): Promise<void> {
  const doc = await readDiary(date);
  loaded.value = true;
  if (doc) {
    body.value = doc.body;
    mood.value = doc.mood ?? "";
    tagsText.value = doc.tags.join(", ");
    baseMtimeNs.value = doc.mtimeNs;
  } else {
    body.value = "";
    mood.value = "";
    tagsText.value = "";
    baseMtimeNs.value = null;
  }
  dirty.value = false;
  conflict.value = false;
  status.value = "";
}

async function save(force = false): Promise<boolean> {
  if (saving.value) return false;
  saving.value = true;
  try {
    const tags = tagsText.value
      .split(/[,，]/)
      .map((t) => t.trim())
      .filter(Boolean);
    const doc = await saveDiary({
      date: selected.value,
      mood: mood.value || null,
      tags,
      body: body.value,
      baseMtimeNs: baseMtimeNs.value,
      force,
    });
    baseMtimeNs.value = doc.mtimeNs;
    dirty.value = false;
    conflict.value = false;
    status.value = `已保存 ${new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" })}`;
    if (monthOf(selected.value) === month.value) {
      await loadMonth(month.value);
    }
    return true;
  } catch (err) {
    if (String(err).includes("外部修改")) {
      conflict.value = true;
      status.value = "";
    } else {
      status.value = `保存失败：${String(err)}`;
    }
    return false;
  } finally {
    saving.value = false;
  }
}

async function selectDay(date: string): Promise<void> {
  if (date === selected.value) return;
  if (dirty.value) {
    const ok = await save();
    if (!ok && conflict.value) return; // stay until resolved
  }
  selected.value = date;
  loaded.value = false;
  await loadEntry(date);
}

async function shiftMonth(delta: number): Promise<void> {
  if (dirty.value) {
    const ok = await save();
    if (!ok && conflict.value) return;
  }
  const [y, m] = month.value.split("-").map(Number);
  const target = new Date(y, m - 1 + delta, 1);
  await loadMonth(`${target.getFullYear()}-${String(target.getMonth() + 1).padStart(2, "0")}`);
}

async function insertDraft(): Promise<void> {
  const text = draft.value;
  if (!text) return;
  body.value = body.value ? `${text}\n\n${body.value}` : `${text}\n\n`;
  dirty.value = true;
}

/// Inserts `text` at the editor caret and puts the caret after it.
function insertAtCursor(text: string): void {
  const el = editorEl.value;
  const start = el?.selectionStart ?? body.value.length;
  const end = el?.selectionEnd ?? start;
  body.value = body.value.slice(0, start) + text + body.value.slice(end);
  dirty.value = true;
  void nextTick(() => {
    if (el) {
      const caret = start + text.length;
      el.selectionStart = caret;
      el.selectionEnd = caret;
      el.focus();
    }
  });
}

/// Pastes an image from the clipboard: uploads it into the diary `assets/`
/// folder and inserts a relative markdown reference at the caret. Plain
/// text pastes fall through to the textarea's default behaviour.
async function onEditorPaste(event: ClipboardEvent): Promise<void> {
  const items = event.clipboardData?.items;
  if (!items || pasting.value) return;
  let file: File | null = null;
  let ext = "png";
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    if (item.kind === "file" && item.type.startsWith("image/")) {
      const found = item.getAsFile();
      if (found) {
        file = found;
        ext = imageExtForMime(item.type);
        break;
      }
    }
  }
  if (!file) return;
  event.preventDefault();
  pasting.value = true;
  status.value = "正在保存图片…";
  try {
    const imageBase64 = await blobToBase64(file);
    const saved = await saveDiaryImage({
      date: selected.value,
      imageBase64,
      ext,
    });
    insertAtCursor(`![](${saved.relativePath})\n`);
    status.value = `已插入图片 ${saved.relativePath}`;
  } catch (err) {
    status.value = `图片保存失败：${String(err)}`;
  } finally {
    pasting.value = false;
  }
}

async function reloadFromDisk(): Promise<void> {
  await loadEntry(selected.value);
  status.value = "已重新加载磁盘版本";
}

function onEditorKeydown(event: KeyboardEvent): void {
  if ((event.metaKey || event.ctrlKey) && event.key === "s") {
    event.preventDefault();
    if (dirty.value) void save();
  }
}

onMounted(async () => {
  void diaryAssetsDir()
    .then((dir) => {
      assetsDir.value = dir;
    })
    .catch(() => {
      assetsDir.value = "";
    });
  await loadMonth(month.value);
  await loadEntry(selected.value);
  try {
    const text = await todayDiaryDraft(today, localMidnightMs(today));
    draft.value = text;
  } catch {
    draft.value = "";
  }
});
</script>

<template>
  <aside class="diary" data-diary-view>
    <header class="diary-head">
      <div class="diary-title">
        <span class="diary-name">日记</span>
        <span class="diary-streak" data-diary-streak
          >本月 {{ entries.length }} 篇 · 连续 {{ streak }} 天</span
        >
      </div>
      <button type="button" class="diary-close" title="返回阅读" @click="emit('close')">
        ← 阅读
      </button>
    </header>

    <div class="diary-cols">
      <section class="diary-cal">
        <div class="cal-nav">
          <button type="button" data-diary-prev title="上个月" @click="shiftMonth(-1)">‹</button>
          <span class="cal-month" data-diary-month-label>{{ monthLabel }}</span>
          <button type="button" data-diary-next title="下个月" @click="shiftMonth(1)">›</button>
        </div>
        <div class="cal-grid">
          <span v-for="w in ['日', '一', '二', '三', '四', '五', '六']" :key="w" class="cal-wd">{{
            w
          }}</span>
          <button
            v-for="(cell, i) in calendar"
            :key="i"
            type="button"
            class="cal-day"
            :class="{
              off: !cell.date,
              filled: cell.date && entryByDate.has(cell.date),
              today: cell.date === today,
              selected: cell.date === selected,
            }"
            :data-diary-day="cell.date ?? undefined"
            :title="cell.date ? entryByDate.get(cell.date)?.title || '' : ''"
            @click="cell.date && selectDay(cell.date)"
          >
            <span v-if="cell.date">{{ cell.day }}</span>
          </button>
        </div>
        <button
          v-if="draft"
          type="button"
          class="diary-draft"
          data-diary-draft
          @click="insertDraft"
        >
          ✨ 插入今日学习回顾
        </button>
      </section>

      <section class="diary-editor">
        <div v-if="conflict" class="diary-conflict" data-diary-conflict>
          <span>文件已被外部修改（可能是在 Quiet/Obsidian 里改的）。</span>
          <button type="button" @click="reloadFromDisk">读磁盘版本</button>
          <button type="button" data-diary-force @click="save(true)">强制覆盖</button>
        </div>
        <div class="editor-bar">
          <select v-model="mood" class="editor-mood" data-diary-mood aria-label="心情">
            <option v-for="m in MOODS" :key="m" :value="m">{{ m || "心情" }}</option>
          </select>
          <input
            v-model="tagsText"
            class="editor-tags"
            data-diary-tags
            placeholder="标签，逗号分隔"
          />
          <button
            type="button"
            class="editor-save"
            data-diary-save
            :disabled="saving || (!dirty && loaded)"
            @click="save()"
          >
            {{ saving ? "保存中…" : "保存" }}
          </button>
        </div>
        <textarea
          v-model="body"
          ref="editorEl"
          class="editor-body"
          data-diary-editor
          :placeholder="selected === today ? '今天还没写。从一句话开始……' : `${selected} 还没写。`"
          spellcheck="false"
          @input="dirty = true"
          @keydown="onEditorKeydown"
          @paste="onEditorPaste"
        ></textarea>
        <div v-if="imageRefs.length" class="image-strip" data-diary-images>
          <figure
            v-for="ref in imageRefs"
            :key="ref"
            class="image-thumb"
            :title="ref"
          >
            <img
              :src="assetSrc(ref)"
              :alt="ref"
              loading="lazy"
              data-diary-image
            />
            <figcaption>{{ ref.replace(/^assets\//, "") }}</figcaption>
          </figure>
        </div>
        <footer class="editor-foot">
          <span data-diary-words>{{ body.length }} 字</span>
          <span v-if="pasting" data-diary-pasting>正在保存图片…</span>
          <span v-if="status" data-diary-status>{{ status }}</span>
        </footer>
      </section>
    </div>
  </aside>
</template>

<style scoped>
.diary {
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 100vh;
  background: var(--bg);
  color: var(--text);
}
.diary-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 16px;
  border-bottom: 1px solid var(--line);
}
.diary-title {
  display: flex;
  align-items: baseline;
  gap: 12px;
}
.diary-name {
  font-size: 15px;
  font-weight: 600;
}
.diary-streak {
  font-size: 12px;
  color: var(--muted);
}
.diary-close {
  border: none;
  background: var(--bg-elev);
  color: var(--text);
  border-radius: 6px;
  padding: 4px 10px;
  cursor: pointer;
}
.diary-cols {
  display: flex;
  flex: 1;
  min-height: 0;
}
.diary-cal {
  width: 300px;
  border-right: 1px solid var(--line);
  padding: 14px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.cal-nav {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.cal-nav button {
  border: none;
  background: var(--bg-elev);
  color: var(--text);
  border-radius: 6px;
  width: 26px;
  height: 24px;
  cursor: pointer;
  font-size: 14px;
}
.cal-month {
  font-size: 13px;
  font-weight: 600;
}
.cal-grid {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  gap: 4px;
}
.cal-wd {
  font-size: 11px;
  color: var(--muted);
  text-align: center;
}
.cal-day {
  aspect-ratio: 1;
  border: 1px solid transparent;
  background: transparent;
  color: var(--text);
  border-radius: 8px;
  cursor: pointer;
  font-size: 12px;
  position: relative;
}
.cal-day.off {
  pointer-events: none;
}
.cal-day.filled {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}
.cal-day.today {
  border-color: var(--accent);
}
.cal-day.selected {
  background: var(--accent);
  color: var(--on-accent);
}
.diary-draft {
  margin-top: auto;
  border: 1px dashed var(--accent);
  background: transparent;
  color: var(--accent);
  border-radius: 8px;
  padding: 8px;
  cursor: pointer;
  font-size: 12px;
}
.diary-editor {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-width: 0;
  padding: 14px 18px;
  gap: 10px;
}
.diary-conflict {
  display: flex;
  align-items: center;
  gap: 10px;
  background: var(--danger-soft);
  color: var(--danger);
  border: 1px solid var(--danger);
  border-radius: 8px;
  padding: 8px 12px;
  font-size: 12px;
}
.diary-conflict button {
  border: 1px solid var(--danger);
  background: transparent;
  color: var(--danger);
  border-radius: 6px;
  padding: 2px 8px;
  cursor: pointer;
}
.editor-bar {
  display: flex;
  gap: 8px;
  align-items: center;
}
.editor-mood,
.editor-tags {
  background: var(--bg-elev);
  color: var(--text);
  border: 1px solid var(--line);
  border-radius: 6px;
  padding: 4px 8px;
  font-size: 12px;
}
.editor-tags {
  flex: 1;
}
.editor-save {
  border: none;
  background: var(--accent);
  color: var(--on-accent);
  border-radius: 6px;
  padding: 5px 14px;
  cursor: pointer;
  font-size: 12px;
}
.editor-save:disabled {
  opacity: 0.5;
  cursor: default;
}
.editor-body {
  flex: 1;
  resize: none;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--panel);
  color: var(--text);
  padding: 14px;
  font-size: 14px;
  line-height: 1.7;
  font-family: inherit;
  outline: none;
}

.image-strip {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  max-height: 180px;
  overflow-y: auto;
}

.image-thumb {
  margin: 0;
  max-width: 220px;
}

.image-thumb img {
  display: block;
  max-width: 220px;
  max-height: 140px;
  object-fit: contain;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--panel);
}

.image-thumb figcaption {
  margin-top: 2px;
  font-size: 11px;
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.editor-body:focus {
  border-color: var(--accent);
}
.editor-foot {
  display: flex;
  justify-content: space-between;
  font-size: 11px;
  color: var(--muted);
}
</style>
