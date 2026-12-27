<script setup lang="ts">
// Manual-override settings. The 401 incident came from a saved override with an
// empty token, so this form refuses to save one and can probe the endpoint
// before saving.
import { computed, ref, watch } from "vue";
import {
  getImageGenConfig,
  listPrompts,
  mcpListServers,
  mcpListTools,
  mcpRemoveServer,
  mcpUpsertServer,
  saveImageGenConfig,
  saveManualOverride,
  savePrompt,
  testLlmConnection,
  type ImageGenConfig,
  type LlmConfig,
  type ManualOverride,
  type McpServerConfig,
  type McpTool,
  type PromptView,
} from "../api";
import { colorThemes, type ColorTheme } from "../lib/colorTheme";
import { useLlmConfig } from "../composables/useLlmConfig";
import { useSkillsStore } from "../stores/skills";

const props = defineProps<{ current: LlmConfig | null; visible: boolean }>();
const theme = defineModel<ColorTheme>("theme", { default: "light" });
const emit = defineEmits<{ (e: "close"): void }>();

// 设置按类别分页，避免单页滚动过长。
const tabs = [
  { id: "appearance", label: "外观" },
  { id: "skills", label: "技能" },
  { id: "model", label: "模型" },
  { id: "imagegen", label: "生图" },
  { id: "mcp", label: "MCP" },
  { id: "prompts", label: "提示词" },
] as const;
type TabId = (typeof tabs)[number]["id"];
const activeTab = ref<TabId>("appearance");

function onTabKeydown(event: KeyboardEvent, index: number) {
  if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
  event.preventDefault();
  const step = event.key === "ArrowRight" ? 1 : -1;
  const next = (index + step + tabs.length) % tabs.length;
  activeTab.value = tabs[next].id;
  const el = document.getElementById(`settings-tab-${activeTab.value}`);
  (el as HTMLElement | null)?.focus();
}
const llm = useLlmConfig();
const skills = useSkillsStore();
const skillSource = ref("");
const syncing = ref(false);
const skillMessage = ref("");
// Image-generation API (MaiziAI-compatible). Separate from the chat LLM:
// a missing/empty key just disables generation in paper chat.
const imageGen = ref<ImageGenConfig>({
  baseUrl: "https://www.maizitech.ai",
  apiKey: "",
  model: "gpt-image-2.6-sunburst-t",
  resolution: "2K",
  size: "16:9",
  quality: "high",
});
const imageSaving = ref(false);
const imageMessage = ref("");
const imageError = ref("");

async function loadImageGen() {
  try {
    imageGen.value = await getImageGenConfig();
  } catch {
    // keep defaults; the panel still allows entering a key
  }
}

async function saveImageGen() {
  imageError.value = "";
  imageMessage.value = "";
  imageSaving.value = true;
  try {
    await saveImageGenConfig({ ...imageGen.value });
    imageMessage.value = "已保存生图配置";
  } catch (e) {
    imageError.value = e instanceof Error ? e.message : String(e);
  } finally {
    imageSaving.value = false;
  }
}

// MCP servers: each entry is a stdio subprocess (mcp.json in the app data
// dir). The agent gets `mcp_discover` / `mcp_call` tools when the list is
// non-empty, so removing every server disables the surface entirely.
const mcpServers = ref<McpServerConfig[]>([]);
const mcpName = ref("");
const mcpCommand = ref("");
const mcpArgs = ref("");
const mcpSaving = ref(false);
const mcpMessage = ref("");
const mcpError = ref("");
const mcpTools = ref<McpTool[]>([]);
const mcpToolsLoading = ref(false);

const NOTEBOOKLM_PRESET: McpServerConfig = {
  name: "notebooklm",
  command: "npx",
  args: ["notebooklm-mcp@latest"],
  // macOS 26+ 系统 Chrome 在持久化 profile 启动时崩溃（troubleshooting: exit 21），
  // 官方修复是强制使用自带的 Patchright Chromium。
  env: { BROWSER_CHANNEL: "chromium" },
  cwd: null,
};

async function loadMcp() {
  mcpError.value = "";
  try {
    mcpServers.value = (await mcpListServers()).servers;
  } catch (e) {
    mcpError.value = e instanceof Error ? e.message : String(e);
  }
}

function mcpCommandLine(server: McpServerConfig): string {
  return [server.command, ...server.args].join(" ");
}

function mcpPresetNotebooklm() {
  mcpName.value = NOTEBOOKLM_PRESET.name;
  mcpCommand.value = NOTEBOOKLM_PRESET.command;
  mcpArgs.value = NOTEBOOKLM_PRESET.args.join(" ");
  mcpMessage.value = "";
  mcpError.value = "";
}

async function saveMcp() {
  const name = mcpName.value.trim();
  const command = mcpCommand.value.trim();
  if (!name || !command) {
    mcpError.value = "服务名和启动命令不能为空。";
    return;
  }
  mcpError.value = "";
  mcpMessage.value = "";
  mcpSaving.value = true;
  try {
    const args = mcpArgs.value.trim() ? mcpArgs.value.trim().split(/\s+/) : [];
    // Upsert: 保留同名服务已有的 env（UI 不编辑 env，直接覆盖会清掉 BROWSER_CHANNEL 等配置）。
    const existing = mcpServers.value.find((s) => s.name === name);
    const result = await mcpUpsertServer({
      name,
      command,
      args,
      env: existing?.env ?? {},
      cwd: existing?.cwd ?? null,
    });
    mcpServers.value = result.servers;
    mcpMessage.value = "已保存 MCP 服务";
    // A changed config invalidates the cached tool listing.
    mcpTools.value = [];
  } catch (e) {
    mcpError.value = e instanceof Error ? e.message : String(e);
  } finally {
    mcpSaving.value = false;
  }
}

async function removeMcp(name: string) {
  mcpError.value = "";
  mcpMessage.value = "";
  try {
    const result = await mcpRemoveServer(name);
    mcpServers.value = result.servers;
    mcpMessage.value = `已移除 ${name}`;
    mcpTools.value = [];
  } catch (e) {
    mcpError.value = e instanceof Error ? e.message : String(e);
  }
}

async function listMcpTools(name: string) {
  mcpError.value = "";
  mcpToolsLoading.value = true;
  mcpTools.value = [];
  try {
    mcpTools.value = await mcpListTools(name);
    if (mcpTools.value.length === 0) mcpMessage.value = `${name} 未注册任何工具`;
  } catch (e) {
    mcpError.value = e instanceof Error ? e.message : String(e);
  } finally {
    mcpToolsLoading.value = false;
  }
}


// LLM prompt overrides: one registry row per behaviour; editing writes to
// prompts.json in the app data dir, blank reverts to the built-in default.
const prompts = ref<PromptView[]>([]);
const promptKey = ref("");
const promptDraft = ref("");
const promptSaving = ref(false);
const promptMessage = ref("");
const promptError = ref("");

const activePrompt = computed(
  () => prompts.value.find((row) => row.key === promptKey.value) ?? null,
);

function selectPrompt(key: string) {
  promptKey.value = key;
  promptDraft.value = prompts.value.find((row) => row.key === key)?.value ?? "";
  promptMessage.value = "";
  promptError.value = "";
}

function onPromptSelect(event: Event) {
  selectPrompt((event.target as HTMLSelectElement).value);
}

async function loadPrompts() {
  promptError.value = "";
  try {
    prompts.value = await listPrompts();
    if (!prompts.value.some((row) => row.key === promptKey.value)) {
      promptKey.value = prompts.value[0]?.key ?? "";
    }
    selectPrompt(promptKey.value);
  } catch (e) {
    promptError.value = e instanceof Error ? e.message : String(e);
  }
}

async function saveCurrentPrompt(revert: boolean) {
  const key = promptKey.value;
  if (!key || promptSaving.value) return;
  promptSaving.value = true;
  promptError.value = "";
  promptMessage.value = "";
  try {
    await savePrompt(key, revert ? null : promptDraft.value.trim() || null);
    await loadPrompts();
    selectPrompt(key);
    promptMessage.value = revert ? "已恢复默认提示词" : "已保存提示词";
  } catch (e) {
    promptError.value = e instanceof Error ? e.message : String(e);
  } finally {
    promptSaving.value = false;
  }
}

watch(
  () => props.visible,
  (visible) => {
    if (!visible) return;
    void skills.load().then(() => {
      if (!skillSource.value) skillSource.value = skills.source;
    });
    void loadPrompts();
    void loadImageGen();
    void loadMcp();
  },
  { immediate: true },
);

async function syncSkillSource() {
  if (syncing.value) return;
  syncing.value = true;
  skillMessage.value = "";
  const report = await skills.sync(skillSource.value.trim() || null);
  if (report) {
    skillSource.value = report.source;
    skillMessage.value = `已复制 ${report.skills} 个技能（${report.files} 个文件）到应用内副本`;
  }
  syncing.value = false;
}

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

      <div class="tabs" role="tablist" aria-label="设置分类">
        <button
          v-for="(tab, index) in tabs"
          :id="`settings-tab-${tab.id}`"
          :key="tab.id"
          type="button"
          role="tab"
          class="tab"
          :class="{ active: activeTab === tab.id }"
          :aria-selected="activeTab === tab.id"
          :aria-controls="`settings-pane-${tab.id}`"
          :tabindex="activeTab === tab.id ? 0 : -1"
          :data-role="'settings-tab'"
          :data-tab="tab.id"
          @click="activeTab = tab.id"
          @keydown="onTabKeydown($event, index)"
        >{{ tab.label }}</button>
      </div>

      <div class="tab-body">
      <div
        v-show="activeTab === 'appearance'"
        id="settings-pane-appearance"
        role="tabpanel"
        aria-labelledby="settings-tab-appearance"
        data-role="settings-pane"
        data-pane="appearance"
      >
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
      </div>

      <div
        v-show="activeTab === 'skills'"
        id="settings-pane-skills"
        role="tabpanel"
        aria-labelledby="settings-tab-skills"
        data-role="settings-pane"
        data-pane="skills"
      >
      <section class="skills" data-role="skills-section">
        <p class="current" data-role="skills-root">
          应用内副本：<b>{{ skills.root || "—" }}</b>
        </p>
        <p class="current" data-role="skills-source">技能源：{{ skills.source || "—" }}</p>
        <div class="grid">
          <label class="wide">技能源目录<input v-model="skillSource" data-role="skill-source" placeholder="/Users/you/.claude/skills" /></label>
        </div>
        <footer class="actions">
          <button data-action="sync-skills" :disabled="syncing" @click="syncSkillSource">
            {{ syncing ? "同步中…" : "同步到应用内副本" }}
          </button>
        </footer>
        <p v-if="skillMessage" class="ok" data-role="skills-message">{{ skillMessage }}</p>
        <p v-if="skills.error" class="error" data-role="skills-error">{{ skills.error }}</p>
        <ul class="skill-list" data-role="skill-list">
          <li v-for="skill in skills.skills" :key="skill.id" class="skill-item" :data-skill-id="skill.id">
            <label class="skill-check">
              <input
                type="checkbox"
                :checked="!skill.disabled"
                :disabled="!skill.loadable"
                data-role="skill-toggle"
                @change="skills.setEnabled(skill.id, ($event.target as HTMLInputElement).checked)"
              />
              <b>{{ skill.name }}</b>
              <span v-if="skill.version" class="skill-version">v{{ skill.version }}</span>
              <span v-if="skill.requiresScripts" class="skill-flag">需要脚本（不可加载）</span>
              <span v-else-if="!skill.loadable" class="skill-flag">不可加载</span>
            </label>
            <p class="skill-desc">{{ skill.description }}</p>
            <p v-for="(warning, i) in skill.warnings" :key="i" class="skill-warning">{{ warning }}</p>
          </li>
        </ul>
        <ul v-if="skills.issues.length" class="issue-list" data-role="skill-issues">
          <li v-for="(issue, i) in skills.issues" :key="i">{{ issue.id }}：{{ issue.message }}</li>
        </ul>
      </section>
      </div>

      <div
        v-show="activeTab === 'model'"
        id="settings-pane-model"
        role="tabpanel"
        aria-labelledby="settings-tab-model"
        data-role="settings-pane"
        data-pane="model"
      >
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

      <div
        v-show="activeTab === 'imagegen'"
        id="settings-pane-imagegen"
        role="tabpanel"
        aria-labelledby="settings-tab-imagegen"
        data-role="settings-pane"
        data-pane="imagegen"
      >
      <section class="imagegen" data-role="imagegen-section">
        <p class="current">论文对话中模型要求画图时调用（MaiziAI 兼容接口）。留空 API Key 时生图请求会提示先配置。</p>
        <div class="grid">
          <label>baseUrl<input v-model="imageGen.baseUrl" data-role="imagegen-baseurl" placeholder="https://www.maizitech.ai" /></label>
          <label>model<input v-model="imageGen.model" data-role="imagegen-model" placeholder="gpt-image-2.6-sunburst-t" /></label>
          <label>API Key<input v-model="imageGen.apiKey" data-role="imagegen-key" type="password" placeholder="sk-..." /></label>
          <label>分辨率<input v-model="imageGen.resolution" data-role="imagegen-resolution" placeholder="1K / 2K / 4K" /></label>
          <label>比例<input v-model="imageGen.size" data-role="imagegen-size" placeholder="auto / 16:9 / 4:3 …" /></label>
          <label>质量<input v-model="imageGen.quality" data-role="imagegen-quality" placeholder="low / medium / high / auto" /></label>
        </div>
        <p v-if="imageError" class="error" data-role="imagegen-error">{{ imageError }}</p>
        <p v-if="imageMessage" class="ok" data-role="imagegen-message">{{ imageMessage }}</p>
        <footer class="actions">
          <button class="primary" data-action="save-imagegen" :disabled="imageSaving" @click="saveImageGen">
            {{ imageSaving ? "保存中…" : "保存生图配置" }}
          </button>
        </footer>
      </section>
      </div>

      <div
        v-show="activeTab === 'mcp'"
        id="settings-pane-mcp"
        role="tabpanel"
        aria-labelledby="settings-tab-mcp"
        data-role="settings-pane"
        data-pane="mcp"
      >
      <section class="mcp" data-role="mcp-section">
        <p class="current">已配置的 MCP 服务（stdio 子进程）。配置后研究助手的工具循环会自动获得 mcp_discover / mcp_call 两个工具，可发现并调用这些服务。</p>
        <ul class="mcp-servers" v-if="mcpServers.length">
          <li v-for="server in mcpServers" :key="server.name" data-role="mcp-server-row">
            <span class="mcp-server-name">{{ server.name }}</span>
            <code class="mcp-server-cmd">{{ mcpCommandLine(server) }}</code>
            <code v-if="Object.keys(server.env ?? {}).length" class="mcp-server-env">env: {{ Object.entries(server.env ?? {}).map(([k, v]) => `${k}=${v}`).join(" ") }}</code>
            <span class="mcp-server-actions">
              <button data-action="mcp-list-tools" :disabled="mcpToolsLoading" @click="listMcpTools(server.name)">
                {{ mcpToolsLoading ? "查询中…" : "查看工具" }}
              </button>
              <button data-action="mcp-remove" @click="removeMcp(server.name)">移除</button>
            </span>
          </li>
        </ul>
        <p v-else class="current" data-role="mcp-empty">尚未配置任何 MCP 服务。</p>
        <ul v-if="mcpTools.length" class="mcp-tools" data-role="mcp-tools">
          <li v-for="tool in mcpTools" :key="tool.name">
            <b>{{ tool.name }}</b>
            <span v-if="tool.description">：{{ tool.description.slice(0, 160) }}</span>
          </li>
        </ul>
        <div class="grid">
          <label>服务名<input v-model="mcpName" data-role="mcp-name" placeholder="notebooklm" /></label>
          <label>启动命令<input v-model="mcpCommand" data-role="mcp-command" placeholder="npx" /></label>
          <label>参数（空格分隔）<input v-model="mcpArgs" data-role="mcp-args" placeholder="notebooklm-mcp@latest" /></label>
        </div>
        <p v-if="mcpError" class="error" data-role="mcp-error">{{ mcpError }}</p>
        <p v-if="mcpMessage" class="ok" data-role="mcp-message">{{ mcpMessage }}</p>
        <footer class="actions">
          <button data-action="mcp-preset-notebooklm" @click="mcpPresetNotebooklm">预置 NotebookLM</button>
          <button class="primary" data-action="mcp-save" :disabled="mcpSaving" @click="saveMcp">
            {{ mcpSaving ? "保存中…" : "保存 MCP 服务" }}
          </button>
        </footer>
      </section>
      </div>

      <div
        v-show="activeTab === 'prompts'"
        id="settings-pane-prompts"
        role="tabpanel"
        aria-labelledby="settings-tab-prompts"
        data-role="settings-pane"
        data-pane="prompts"
      >
      <section class="prompts" data-role="prompts-section">
        <p class="current">每类回答的行为提示词。留空即用内置默认；改动保存到应用数据目录的 prompts.json，下次请求生效。</p>
        <label class="prompt-picker">选择提示词
          <select data-role="prompt-select" @change="onPromptSelect">
            <option v-for="row in prompts" :key="row.key" :value="row.key">
              {{ row.label }}{{ row.custom ? "（自定义）" : "" }}
            </option>
          </select>
        </label>
        <textarea
          v-model="promptDraft"
          rows="9"
          data-role="prompt-editor"
          spellcheck="false"
        ></textarea>
        <details v-if="activePrompt?.custom" class="prompt-default" data-role="prompt-default">
          <summary>查看内置默认</summary>
          <pre>{{ activePrompt.default }}</pre>
        </details>
        <p v-if="promptError" class="error" data-role="prompt-error">{{ promptError }}</p>
        <p v-if="promptMessage" class="ok" data-role="prompt-message">{{ promptMessage }}</p>
        <footer class="actions">
          <button
            data-action="revert-prompt"
            :disabled="promptSaving || !activePrompt?.custom"
            @click="saveCurrentPrompt(true)"
          >
            恢复默认
          </button>
          <button
            class="primary"
            data-action="save-prompt"
            :disabled="promptSaving || !promptKey"
            @click="saveCurrentPrompt(false)"
          >
            {{ promptSaving ? "保存中…" : "保存提示词" }}
          </button>
        </footer>
      </section>
      </div>
      </div>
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
  width: min(620px, 94vw);
  padding: 16px 18px;
  max-height: 88vh;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border: 1px solid var(--border, #3a3f4b);
  border-radius: 10px;
  background: var(--panel, #23262e);
  color: inherit;
}
.head {
  flex: none;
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
.tabs {
  flex: none;
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  padding-bottom: 8px;
  margin-bottom: 12px;
  border-bottom: 1px solid var(--line);
}
.tab {
  padding: 5px 12px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  font-size: 13px;
  cursor: pointer;
  opacity: 0.72;
}
.tab:hover { opacity: 1; background: var(--bg-elev); }
.tab.active {
  opacity: 1;
  font-weight: 600;
  background: var(--bg-elev);
  border-color: var(--border, #3a3f4b);
  color: var(--accent);
}
.tab:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
.tab-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding-right: 4px;
}
.tab-body > [role="tabpanel"] > :first-child { margin-top: 0; }
.appearance { border: 1px solid var(--line); border-radius: 8px; margin: 0; padding: 8px 10px 10px; }
.appearance legend { font-size: 13px; font-weight: 600; }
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
.mcp {
  display: grid;
  gap: 8px;
}
.mcp-servers {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}
.mcp-servers li {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
}
.mcp-server-name {
  font-weight: 600;
}
.mcp-server-cmd {
  flex: 1;
  font-size: 11px;
  opacity: 0.75;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mcp-server-env {
  font-size: 10px;
  opacity: 0.6;
  white-space: nowrap;
}
.mcp-server-actions {
  display: flex;
  gap: 6px;
}
.mcp-tools {
  list-style: none;
  margin: 0;
  padding: 8px 10px;
  border: 1px solid var(--border, #3a3f4b);
  border-radius: 8px;
  font-size: 12px;
  display: grid;
  gap: 4px;
  max-height: 160px;
  overflow-y: auto;
}
.prompts {
  display: grid;
  gap: 8px;
}
.prompt-picker {
  display: grid;
  gap: 3px;
  font-size: 12px;
  opacity: 0.9;
}
.prompt-picker select,
.prompts textarea {
  padding: 6px 8px;
  border: 1px solid var(--border, #3a3f4b);
  border-radius: 6px;
  background: var(--bg-elev);
  color: inherit;
  font: inherit;
}
.prompts textarea {
  font: 12px/1.5 ui-monospace, "SF Mono", Menlo, monospace;
  resize: vertical;
}
.prompt-default summary {
  cursor: pointer;
  font-size: 12px;
  opacity: 0.75;
}
.prompt-default pre {
  margin: 6px 0 0;
  padding: 6px 8px;
  border: 1px dashed var(--border, #3a3f4b);
  border-radius: 6px;
  max-height: 140px;
  overflow-y: auto;
  white-space: pre-wrap;
  word-break: break-all;
  font-size: 11px;
  opacity: 0.8;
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
.skills {
  margin: 8px 0 14px;
}
.skills .current {
  margin: 4px 0;
  word-break: break-all;
}
.skill-list {
  margin: 8px 0 0;
  padding: 0;
  list-style: none;
  max-height: 220px;
  overflow-y: auto;
}
.skill-item {
  padding: 6px 0;
  border-bottom: 1px solid var(--border, #3a3f4b);
}
.skill-check {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
}
.skill-version {
  color: var(--muted);
  font-size: 11px;
}
.skill-flag {
  padding: 1px 6px;
  border-radius: 999px;
  background: rgba(247, 178, 103, 0.18);
  color: #c98a3f;
  font-size: 11px;
}
.skill-desc {
  margin: 3px 0 0;
  color: var(--muted);
  font-size: 12px;
  line-height: 1.45;
}
.skill-warning {
  margin: 2px 0 0;
  color: #c98a3f;
  font-size: 11px;
}
.issue-list {
  margin: 6px 0 0;
  padding-left: 16px;
  color: #c98a3f;
  font-size: 12px;
}
</style>