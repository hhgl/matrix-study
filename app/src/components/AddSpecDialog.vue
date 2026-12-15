<script setup lang="ts">
// "Add spec" dialog: pick a 3GPP spec (common list or by number), choose a
// release and version, then download and convert it. Courses and papers have
// their own dialogs.
import { computed, ref, watch } from "vue";
import {
  probeSpec,
  importSpec,
  onSpecProgress,
  COMMON_SPECS,
  DEFAULT_SPEC_RELEASE,
  SPEC_RELEASES,
  type Course,
  type SpecPreview,
  type SpecVersion,
} from "../api";

const props = defineProps<{ visible: boolean }>();
const emit = defineEmits<{ close: []; imported: [course: Course] }>();

const specInput = ref("");
const specRelease = ref(DEFAULT_SPEC_RELEASE);
const specPreview = ref<SpecPreview | null>(null);
const specProbing = ref(false);
const specError = ref("");
const specImporting = ref(false);
const specStage = ref("");
/** The version the user picked explicitly; null = the release's recommended one. */
const specChosen = ref<SpecVersion | null>(null);

watch(
  () => props.visible,
  (visible) => {
    if (!visible) return;
    specInput.value = "";
    specRelease.value = DEFAULT_SPEC_RELEASE;
    specPreview.value = null;
    specProbing.value = false;
    specError.value = "";
    specImporting.value = false;
    specStage.value = "";
    specChosen.value = null;
  },
);

/** The archive lists 100+ versions oldest first: recommended on top, rest newest first. */
const specVersions = computed(() => {
  const all = [...(specPreview.value?.versions ?? [])];
  const rec = specPreview.value?.recommended;
  all.sort((a, b) => (a.code === rec?.code ? -1 : b.code === rec?.code ? 1 : 0));
  const rest = all.filter((v) => v.code !== rec?.code).sort((a, b) => b.code.localeCompare(a.code));
  return rec ? [rec, ...rest] : rest;
});
const specActive = computed(() => specChosen.value ?? specPreview.value?.recommended ?? null);

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

async function probeSpecNumber(input: string) {
  const text = input.trim();
  if (!text || specProbing.value) return;
  specProbing.value = true;
  specError.value = "";
  specPreview.value = null;
  specChosen.value = null;
  try {
    specPreview.value = await probeSpec(text, specRelease.value);
    specInput.value = text;
    specPreview.value = { ...specPreview.value, meta: { ...specPreview.value.meta, number: text } };
  } catch (e) {
    specError.value = message(e);
  } finally {
    specProbing.value = false;
  }
}

async function probeCommonSpec(number: string) {
  specInput.value = number;
  await probeSpecNumber(number);
}

async function changeSpecRelease() {
  // Re-probe so `recommended` follows the release; keep an explicit choice
  // only when it belongs to the new release.
  if (!specPreview.value) return;
  const chosen = specChosen.value;
  const number = specInput.value.trim() || specPreview.value.meta.number;
  await probeSpecNumber(number);
  if (chosen && chosen.release === specRelease.value) specChosen.value = chosen;
}

async function importSpecSelected() {
  const preview = specPreview.value;
  if (!preview || specImporting.value) return;
  specImporting.value = true;
  specStage.value = "读取 3GPP 版本列表…";
  specError.value = "";
  let stop: (() => void) | undefined;
  try {
    stop = await onSpecProgress((event) => {
      specStage.value = event.detail || event.stage;
    });
  } catch {
    stop = undefined;
  }
  try {
    const course = await importSpec(preview.meta.number, specRelease.value, specChosen.value?.code);
    emit("imported", course);
  } catch (e) {
    specError.value = message(e);
  } finally {
    stop?.();
    specImporting.value = false;
    specStage.value = "";
  }
}
</script>

<template>
  <div v-if="visible" class="backdrop" data-add-spec-dialog @click.self="emit('close')">
    <div class="dialog" role="dialog" aria-label="添加协议">
      <header class="head">
        <h2>添加协议</h2>
        <p class="head-sub">一份 3GPP 规范 · 选规范号、Release 和版本</p>
        <button type="button" class="close" data-action="close-add-spec" @click="emit('close')">
          ✕
        </button>
      </header>

      <form class="search" data-role="spec-search" @submit.prevent="probeSpecNumber(specInput)">
        <input
          v-model="specInput"
          type="search"
          spellcheck="false"
          placeholder="规范号，例如 38.331（NR RRC）"
          aria-label="3GPP 规范号"
          data-role="spec-number"
          :disabled="specImporting"
        />
        <select
          v-model="specRelease"
          class="release"
          aria-label="Release"
          data-role="spec-release"
          :disabled="specImporting"
          @change="changeSpecRelease"
        >
          <option v-for="r in SPEC_RELEASES" :key="r.release" :value="r.release">
            Rel-{{ r.release }}{{ r.note ? ` · ${r.note}` : "" }}
          </option>
        </select>
        <button
          type="button"
          class="secondary"
          :disabled="specProbing || specImporting"
          data-action="spec-probe"
          @click="probeSpecNumber(specInput)"
        >
          {{ specProbing ? "查询…" : "查版本" }}
        </button>
      </form>
      <p class="hint">5G（38 系列）常用规范 · 默认 <b>Rel-16</b> 的最新冻结版；也可输入其它规范号。</p>
      <p v-if="specError" class="error" data-role="spec-error">{{ specError }}</p>

      <div class="body">
        <ul class="cards" data-role="spec-list">
          <li
            v-for="[number, title] in COMMON_SPECS"
            :key="number"
            class="card"
            :class="{ selected: (specPreview?.meta.number ?? specInput.trim()) === number }"
            :data-spec="number"
          >
            <button type="button" class="card-main" data-action="pick-spec" @click="probeCommonSpec(number)">
              <span class="card-title"><span class="tag">TS {{ number }}</span> {{ title }}</span>
              <span class="card-tags"><span>5G · 38 系列</span></span>
            </button>
          </li>
        </ul>

        <aside class="preview" data-role="spec-preview-pane">
          <template v-if="specPreview">
            <h3>TS {{ specPreview.meta.number }}</h3>
            <p class="preview-title">{{ specPreview.meta.title }}</p>
            <p class="preview-tags">
              <span class="tag">3GPP</span>
              <span>Rel-{{ specPreview.meta.release }}</span>
              <a class="link" :href="specPreview.meta.url" target="_blank" rel="noreferrer" data-action="open-3gpp">3GPP ↗</a>
            </p>
            <p class="preview-status" data-role="spec-status">
              共 {{ specVersions.length }} 个版本 · 推荐
              <b>{{ specActive?.version }}</b>
              <span v-if="specActive" class="dim">{{ specActive.frozen ? "冻结版" : "草案" }} · {{ specActive.date }}</span>
            </p>
            <div v-if="specProbing" class="dim" data-role="spec-loading">读取版本列表…</div>
            <ul v-else class="versions" data-role="spec-versions">
              <li v-for="v in specVersions.slice(0, 12)" :key="v.code">
                <button
                  type="button"
                  class="version"
                  :class="{ active: specActive?.code === v.code }"
                  :data-version="v.code"
                  data-action="choose-version"
                  @click="specChosen = v"
                >
                  <span class="v-num">V{{ v.version }}</span>
                  <span class="v-flag" :class="{ draft: !v.frozen }">{{ v.frozen ? "冻结" : "草案" }}</span>
                  <span class="v-date">{{ v.date }}</span>
                  <span class="v-size dim">{{ v.size }}</span>
                </button>
              </li>
            </ul>
            <button
              type="button"
              class="primary import"
              :disabled="specImporting"
              data-action="import-spec"
              @click="importSpecSelected"
            >{{ specImporting ? specStage || "导入中…" : "导入并阅读" }}</button>
            <p class="dim small">下载 docx 并用 pandoc 转成可检索的章节，约 15–30 秒。</p>
          </template>
          <div v-else class="empty" data-role="preview-empty">
            <p class="empty-title">选一个规范，这里列出它的可用版本</p>
            <ol class="empty-steps">
              <li>点左侧的常用规范，或在上方输入规范号</li>
              <li>按 Release 筛选，默认推荐最新冻结版</li>
              <li>「导入并阅读」后转成可检索的章节</li>
            </ol>
          </div>
        </aside>
      </div>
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
  display: flex;
  flex-direction: column;
  width: min(860px, calc(100vw - 48px));
  max-height: calc(100vh - 48px);
  padding: 16px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--bg-elev);
  color: var(--fg);
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.45);
}
.head {
  display: grid;
  grid-template-columns: 1fr auto;
  align-items: start;
  margin-bottom: 12px;
}
.head h2 {
  margin: 0;
  font-size: 17px;
}
.head-sub {
  grid-column: 1;
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--fg-dim);
}
.close {
  grid-column: 2;
  grid-row: 1 / span 2;
  border: 0;
  background: transparent;
  color: var(--fg-dim);
  font-size: 16px;
  cursor: pointer;
}
.search {
  display: flex;
  gap: 8px;
}
.search input {
  flex: 1;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg);
  color: var(--fg);
  font: inherit;
}
.search .release {
  padding: 8px 6px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg);
  color: var(--fg);
  font: inherit;
}
button {
  padding: 8px 14px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-elev);
  color: var(--fg);
  font: inherit;
  cursor: pointer;
}
button.primary {
  border-color: var(--accent);
  background: var(--accent);
  color: #fff;
}
button.secondary {
  background: var(--bg);
}
button:disabled {
  opacity: 0.55;
  cursor: default;
}
.hint {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--fg-dim);
}
.error {
  margin: 8px 0 0;
  color: var(--danger);
  font-size: 13px;
}
.body {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px;
  min-height: 0;
  margin-top: 12px;
  overflow: hidden;
}
.cards {
  margin: 0;
  padding: 0 2px 0 0;
  list-style: none;
  overflow-y: auto;
  /* keep the dialog a comfortable height; the list scrolls inside it */
  max-height: min(430px, calc(100vh - 230px));
}
.card + .card {
  margin-top: 6px;
}
.card-main {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  width: 100%;
  height: auto;
  padding: 8px 10px;
  text-align: left;
  line-height: 1.35;
  white-space: normal;
  background: var(--bg);
}
.card.selected .card-main {
  border-color: var(--accent);
}
.card-title {
  font-size: 12px;
  line-height: 1.35;
}
.tag {
  display: inline-block;
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--accent-soft);
  color: var(--fg);
  font-size: 11px;
}
.card-tags {
  margin-top: 4px;
  font-size: 11px;
  color: var(--fg-dim);
}
.preview {
  display: flex;
  flex-direction: column;
  min-height: 0;
  overflow-y: auto;
  font-size: 12px;
}
.empty {
  padding: 18px 14px;
  border: 1px dashed var(--line);
  border-radius: 8px;
  background: var(--bg);
}
.empty-title {
  margin: 0 0 10px;
  color: var(--fg);
  font-size: 13px;
}
.empty-steps {
  margin: 0;
  padding-left: 18px;
  color: var(--fg-dim);
  font-size: 12px;
  line-height: 1.7;
}
.preview h3 {
  margin: 0;
  font-size: 15px;
}
.preview-title {
  margin: 4px 0;
  color: var(--fg);
}
.preview-tags {
  display: flex;
  gap: 6px;
  margin: 0 0 8px;
}
.preview-status {
  margin: 0 0 8px;
  color: var(--fg-dim);
}
.versions {
  margin: 0 0 10px;
  padding: 0;
  list-style: none;
}
.version {
  display: grid;
  grid-template-columns: auto auto 1fr auto;
  gap: 8px;
  width: 100%;
  margin-bottom: 4px;
  padding: 6px 8px;
  text-align: left;
  background: var(--bg);
  font-size: 12px;
}
.version.active {
  border-color: var(--accent);
}
.v-flag.draft {
  color: var(--fg-dim);
}
.import {
  align-self: flex-start;
}
.dim {
  color: var(--fg-dim);
}
.small {
  font-size: 11px;
}
.link {
  color: var(--accent);
}
</style>
