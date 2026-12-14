<script setup lang="ts">
// Manual-override settings. The 401 incident came from a saved override with an
// empty token, so this form refuses to save one and can probe the endpoint
// before saving.
import { computed, ref } from "vue";
import {
  saveManualOverride,
  testLlmConnection,
  type LlmConfig,
  type ManualOverride,
} from "../api";
import { colorThemes, type ColorTheme } from "../lib/colorTheme";
import { useLlmConfig } from "../composables/useLlmConfig";

defineProps<{ current: LlmConfig | null; visible: boolean }>();
const theme = defineModel<ColorTheme>("theme", { default: "light" });
const emit = defineEmits<{ (e: "close"): void }>();
const llm = useLlmConfig();

const enabled = ref(false);
const baseUrl = ref("");
const model = ref("");
const token = ref("");
const vision = ref(false);
const providerName = ref("");

const saving = ref(false);
const testing = ref(false);
const message = ref("");
const error = ref("");

const form = computed<ManualOverride>(() => ({
  enabled: enabled.value,
  baseUrl: baseUrl.value.trim(),
  model: model.value.trim(),
  token: token.value,
  vision: vision.value,
  providerName: providerName.value.trim(),
}));

/** Mirrors the backend rule: an enabled override needs url + model + token. */
function validate(): string {
  if (!enabled.value) return "";
  if (!form.value.baseUrl) return "启用覆盖时必须填写 baseUrl";
  if (!/^https?:\/\//.test(form.value.baseUrl)) return "baseUrl 必须以 http:// 或 https:// 开头";
  if (!form.value.model) return "启用覆盖时必须填写 model";
  if (!form.value.token) return "启用覆盖时必须填写 token（空 token 会直接返回 401）";
  return "";
}

async function save() {
  error.value = "";
  message.value = "";
  const problem = validate();
  if (problem) {
    error.value = problem;
    return;
  }
  saving.value = true;
  try {
    await saveManualOverride(form.value);
    await llm.load();
    await llm.loadModels();
    message.value = enabled.value ? "已保存覆盖配置" : "已关闭覆盖，回到 ccSwitch 模型";
    if (!enabled.value) emit("close");
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    saving.value = false;
  }
}

async function test() {
  error.value = "";
  message.value = "";
  testing.value = true;
  try {
    const result = await testLlmConnection(enabled.value ? form.value : null);
    message.value = `✅ ${result}`;
  } catch (e) {
    error.value = `❌ ${e instanceof Error ? e.message : String(e)}`;
  } finally {
    testing.value = false;
  }
}
</script>

<template>
  <div v-if="visible" class="overlay" data-role="settings-overlay">
    <div class="panel" role="dialog" aria-labelledby="settings-title">
      <header class="head">
        <h2 id="settings-title">设置</h2>
        <button type="button" aria-label="关闭设置" class="close" data-action="close-settings" @click="emit('close')">✕</button>
      </header>

      <fieldset class="appearance">
        <legend>应用配色</legend>
        <div class="theme-options">
          <label v-for="option in colorThemes" :key="option.id" class="theme-option">
            <input v-model="theme" type="radio" name="color-theme" :value="option.id" />
            <span class="theme-swatch" :data-theme="option.id" aria-hidden="true"></span>
            <span>{{ option.label }}</span>
          </label>
        </div>
      </fieldset>

      <h3 class="section-title">模型设置</h3>
      <p class="current" data-role="current-model">
        当前使用：<b>{{ current?.providerName || "未知" }}</b>
        <span v-if="current"> · {{ current.model }} · {{ current.baseUrl }}</span>
      </p>

      <label class="toggle">
        <input v-model="enabled" type="checkbox" data-role="override-enabled" />
        手动覆盖（不跟随 ccSwitch）
      </label>

      <div class="grid">
        <label>provider 名称<input v-model="providerName" data-role="override-provider" placeholder="可选，显示用" /></label>
        <label>baseUrl<input v-model="baseUrl" data-role="override-baseurl" placeholder="https://ark.cn-beijing.volces.com/api/coding" /></label>
        <label>model<input v-model="model" data-role="override-model" placeholder="ark-code-latest" /></label>
        <label>token<input v-model="token" data-role="override-token" type="password" placeholder="只写不读，留空视为无效" /></label>
        <label class="inline"><input v-model="vision" type="checkbox" data-role="override-vision" /> 支持视觉（可发送图片）</label>
      </div>

      <p v-if="error" class="error" data-role="settings-error">{{ error }}</p>
      <p v-if="message" class="ok" data-role="settings-message">{{ message }}</p>

      <footer class="actions">
        <button data-action="test-connection" :disabled="testing" @click="test">
          {{ testing ? "测试中…" : "测试连接" }}
        </button>
        <button class="primary" data-action="save-override" :disabled="saving" @click="save">
          {{ saving ? "保存中…" : "保存" }}
        </button>
      </footer>
    </div>
  </div>
</template>

<style scoped>
.overlay {
  position: fixed;
  inset: 0;
  z-index: 100;
  display: grid;
  place-items: center;
  background: rgba(0, 0, 0, 0.45);
}
.panel {
  width: min(560px, 92vw);
  padding: 16px 18px;
  max-height: 92vh;
  overflow-y: auto;
  border: 1px solid var(--border, #3a3f4b);
  border-radius: 10px;
  background: var(--panel, #23262e);
  color: inherit;
}
.head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}
.head h2 {
  margin: 0;
  font-size: 15px;
}
.close {
  background: transparent;
  border: 0;
  color: inherit;
  cursor: pointer;
  font-size: 14px;
}
.appearance { border: 1px solid var(--line); border-radius: 8px; margin: 14px 0; padding: 8px 10px 10px; }
.appearance legend, .section-title { font-size: 13px; font-weight: 600; }
.section-title { margin: 12px 0 8px; }
.theme-options { display: flex; flex-wrap: wrap; gap: 6px 14px; }
.theme-option { display: inline-flex; align-items: center; gap: 5px; cursor: pointer; font-size: 13px; }
.theme-swatch {
  width: 22px;
  height: 18px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: linear-gradient(90deg, var(--bg) 68%, var(--accent) 68%);
}
.theme-swatch[data-theme="light"] { --bg: #fff; --accent: #245a90; --border: #d5dce4; }
.current {
  margin: 4px 0 12px;
  font-size: 12px;
  opacity: 0.85;
  word-break: break-all;
}
.toggle {
  display: flex;
  gap: 6px;
  align-items: center;
  font-size: 13px;
  margin-bottom: 10px;
}
.grid {
  display: grid;
  gap: 8px;
}
.grid label {
  display: grid;
  gap: 3px;
  font-size: 12px;
  opacity: 0.9;
}
.grid input[type="text"],
.grid input[type="password"],
.grid input:not([type]) {
  padding: 6px 8px;
  border: 1px solid var(--border, #3a3f4b);
  border-radius: 6px;
  background: var(--bg-elev);
  color: inherit;
  font: inherit;
}
.inline {
  display: flex !important;
  align-items: center;
  gap: 6px;
}
.error {
  color: var(--danger);
  font-size: 12px;
}
.ok {
  color: var(--success);
  font-size: 12px;
}
.actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 12px;
}
.actions button {
  padding: 6px 12px;
  border: 1px solid var(--border, #3a3f4b);
  border-radius: 6px;
  background: transparent;
  color: inherit;
  cursor: pointer;
}
.actions .primary {
  background: var(--accent);
  border-color: var(--accent);
  color: var(--on-accent);
}
</style>
