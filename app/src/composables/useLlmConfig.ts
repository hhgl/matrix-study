// Shared LLM config store. Surfaces the active provider info (without
// leaking the auth token) and lets the UI trigger a reload after the user
// switches providers in ccSwitch.
//
// We do NOT auto-fetch on first call: callers decide when to load (App.vue
// mounts once at startup, the reload button calls reload()). Skipping the
// auto-fetch keeps the composable deterministic in tests.
//
// State is module-shared so any component that calls useLlmConfig() reads
// the same config ref. To reset state (in tests), call reset().

import { ref, type Ref } from "vue";
import {
  getLlmConfig,
  listModels,
  reloadLlmConfig,
  selectModel,
  type LlmConfig,
  type ModelOption,
  type ModelSelection,
} from "../api";

const config: Ref<LlmConfig | null> = ref(null);
const loading: Ref<boolean> = ref(false);
const error: Ref<string> = ref("");
const models: Ref<ModelOption[]> = ref([]);
const selecting: Ref<boolean> = ref(false);

export interface LlmConfigController {
  config: Ref<LlmConfig | null>;
  models: Ref<ModelOption[]>;
  loading: Ref<boolean>;
  selecting: Ref<boolean>;
  error: Ref<string>;
  load(): Promise<void>;
  reload(): Promise<void>;
  loadModels(): Promise<void>;
  select(selection: ModelSelection | null): Promise<void>;
}

export function useLlmConfig(): LlmConfigController {
  async function load() {
    loading.value = true;
    error.value = "";
    try {
      config.value = await getLlmConfig();
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e);
    } finally {
      loading.value = false;
    }
  }

  async function reload() {
    loading.value = true;
    error.value = "";
    try {
      config.value = await reloadLlmConfig();
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e);
    } finally {
      loading.value = false;
    }
  }

  async function loadModels() {
    try {
      models.value = await listModels();
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e);
    }
  }

  async function select(selection: ModelSelection | null) {
    selecting.value = true;
    error.value = "";
    try {
      config.value = await selectModel(selection);
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e);
    } finally {
      selecting.value = false;
    }
  }

  return { config, models, loading, selecting, error, load, reload, loadModels, select };
}

/** Reset module state (for tests). */
export function resetLlmConfigState(): void {
  config.value = null;
  models.value = [];
  loading.value = false;
  selecting.value = false;
  error.value = "";
}