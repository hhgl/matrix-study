<script setup lang="ts">
// Titlebar model picker. Mirrors DSH's model control in miniature: the catalog
// is grouped by provider, the current model is checked, and a selection applies
// from the next request (the backend resolves the endpoint per turn).
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useLlmConfig } from "../composables/useLlmConfig";
import type { ModelOption } from "../api";

const llm = useLlmConfig();
const open = ref(false);
const root = ref<HTMLElement | null>(null);

const groups = computed(() => {
  const byProvider = new Map<string, ModelOption[]>();
  for (const m of llm.models.value) {
    const list = byProvider.get(m.providerName) ?? [];
    list.push(m);
    byProvider.set(m.providerName, list);
  }
  return [...byProvider.entries()].map(([providerName, items]) => ({ providerName, items }));
});

const current = computed(() => llm.config.value);
function label(): string {
  if (llm.selecting.value) return "切换中…";
  if (!current.value) return "选择模型";
  return current.value.model;
}

async function toggle() {
  if (open.value) {
    open.value = false;
    return;
  }
  open.value = true;
  if (llm.models.value.length === 0) await llm.loadModels();
}

async function pick(option: ModelOption) {
  await llm.select({ providerId: option.providerId, model: option.model });
  open.value = false;
}

async function followCcSwitch() {
  await llm.select(null);
  open.value = false;
}

function onDocPointer(event: PointerEvent) {
  if (!open.value || !root.value) return;
  if (!root.value.contains(event.target as Node)) open.value = false;
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape" && open.value) {
    open.value = false;
  }
}

onMounted(() => {
  document.addEventListener("pointerdown", onDocPointer);
  document.addEventListener("keydown", onKeydown);
  void llm.loadModels();
});
onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onDocPointer);
  document.removeEventListener("keydown", onKeydown);
});
</script>

<template>
  <div ref="root" class="model-picker" data-model-picker>
    <button
      type="button"
      class="trigger"
      :class="{
        'vision-on': current?.vision,
        'vision-off': current && !current.vision,
        busy: llm.selecting.value,
      }"
      :title="current
        ? `provider: ${current.providerName} | base: ${current.baseUrl} | vision: ${current.vision}`
        : '选择模型'"
      data-action="open-model-picker"
      @click="toggle"
    >
      <span class="model-name">{{ label() }}</span>
      <span v-if="current" class="vision-pill">{{ current.vision ? "视觉" : "纯文本" }}</span>
      <span class="caret" aria-hidden="true">▾</span>
    </button>

    <div v-if="open" class="menu" role="menu" data-model-menu>
      <p v-if="llm.models.value.length === 0" class="empty">暂无可用模型</p>
      <template v-for="group in groups" :key="group.providerName">
        <div class="group-title">{{ group.providerName }}</div>
        <button
          v-for="option in group.items"
          :key="option.id"
          type="button"
          role="menuitemradio"
          class="option"
          :class="{ selected: current?.model === option.model && current?.providerName === option.providerName }"
          :aria-checked="current?.model === option.model"
          :data-model-id="option.id"
          @click="pick(option)"
        >
          <span class="check">{{ current?.model === option.model && current?.providerName === option.providerName ? "✓" : "" }}</span>
          <span class="option-name">{{ option.model }}</span>
          <span v-if="option.protocol === 'openai'" class="option-proto" title="该端点使用 OpenAI chat-completions 协议">OA</span>
          <span class="option-vision">{{ option.vision ? "视觉" : "文本" }}</span>
        </button>
      </template>
      <button
        type="button"
        class="option revert"
        data-action="follow-ccswitch"
        @click="followCcSwitch"
      >
        <span class="check"></span>
        <span class="option-name">跟随 ccSwitch 当前模型</span>
      </button>
    </div>
  </div>
</template>

<style scoped>
.model-picker {
  position: relative;
  display: inline-flex;
}
.trigger {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  max-width: 320px;
  padding: 2px 8px;
  border: 1px solid var(--border, #3a3f4b);
  border-radius: 6px;
  background: var(--panel, #23262e);
  color: inherit;
  font: inherit;
  cursor: pointer;
}
.trigger.busy {
  opacity: 0.7;
}
.model-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.vision-pill {
  font-size: 11px;
  padding: 0 4px;
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.08);
}
.caret {
  font-size: 10px;
  opacity: 0.7;
}
.menu {
  position: absolute;
  top: calc(100% + 4px);
  right: 0;
  z-index: 50;
  min-width: 280px;
  max-height: 60vh;
  overflow-y: auto;
  padding: 4px;
  border: 1px solid var(--border, #3a3f4b);
  border-radius: 8px;
  background: var(--panel, #23262e);
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
}
.empty {
  margin: 8px;
  opacity: 0.7;
  font-size: 12px;
}
.group-title {
  padding: 6px 8px 2px;
  font-size: 11px;
  opacity: 0.6;
}
.option {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 5px 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.option:hover,
.option.selected {
  background: rgba(255, 255, 255, 0.08);
}
.check {
  width: 12px;
  color: var(--accent);
}
.option-name {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.option-vision {
  font-size: 11px;
  opacity: 0.6;
}
.option-proto {
  font-size: 10px;
  font-weight: 600;
  padding: 0 4px;
  border-radius: 4px;
  background: rgba(64, 158, 255, 0.18);
  color: var(--accent, #409eff);
}
.revert {
  border-top: 1px solid var(--border, #3a3f4b);
  margin-top: 4px;
  border-radius: 0 0 6px 6px;
  opacity: 0.85;
}
</style>
