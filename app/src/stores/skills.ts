// Skills catalogue for the in-app copy under the app data directory. The
// backend owns the files; this store only keeps the latest catalogue, the
// enabled/sync status and previews so components can share them.

import { defineStore } from "pinia";
import {
  listSkills as apiListSkills,
  previewSkill as apiPreviewSkill,
  setSkillEnabled as apiSetSkillEnabled,
  setSkillSource as apiSetSkillSource,
  syncSkills as apiSyncSkills,
  type SkillCatalog,
  type SkillDigest,
  type SkillSyncReport,
} from "../api";

export interface SkillsBackend {
  list: () => Promise<SkillCatalog>;
  preview: (
    id: string,
    axes?: Record<string, string[]> | null,
    onDemand?: string[] | null,
  ) => Promise<SkillDigest>;
  setEnabled: (id: string, enabled: boolean) => Promise<SkillCatalog>;
  setSource: (source: string) => Promise<SkillCatalog>;
  sync: (source?: string | null) => Promise<SkillSyncReport>;
}

function defaultBackend(): SkillsBackend {
  return {
    list: () => apiListSkills(),
    preview: (id, axes, onDemand) => apiPreviewSkill(id, axes, onDemand),
    setEnabled: (id, enabled) => apiSetSkillEnabled(id, enabled),
    setSource: (source) => apiSetSkillSource(source),
    sync: (source) => apiSyncSkills(source),
  };
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export const useSkillsStore = defineStore("skills", {
  state: () => ({
    backend: defaultBackend(),
    catalog: null as SkillCatalog | null,
    loading: false,
    syncing: false,
    error: "",
    synced: null as SkillSyncReport | null,
    previews: {} as Record<string, SkillDigest>,
  }),
  getters: {
    skills: (state) => state.catalog?.skills ?? [],
    loadableSkills: (state) =>
      (state.catalog?.skills ?? []).filter((skill) => skill.loadable && !skill.disabled),
    issues: (state) => state.catalog?.issues ?? [],
    root: (state) => state.catalog?.root ?? "",
    source: (state) => state.catalog?.source ?? "",
  },
  actions: {
    bindBackend(backend: SkillsBackend) {
      this.backend = backend;
    },
    async load() {
      this.loading = true;
      this.error = "";
      try {
        this.catalog = await this.backend.list();
      } catch (error) {
        this.error = `读取技能库失败：${message(error)}`;
      } finally {
        this.loading = false;
      }
    },
    async setEnabled(id: string, enabled: boolean) {
      this.error = "";
      try {
        this.catalog = await this.backend.setEnabled(id, enabled);
      } catch (error) {
        this.error = `技能开关没有保存：${message(error)}`;
      }
    },
    async setSource(source: string) {
      this.error = "";
      try {
        this.catalog = await this.backend.setSource(source);
      } catch (error) {
        this.error = `技能源目录没有保存：${message(error)}`;
      }
    },
    async sync(source?: string | null) {
      if (this.syncing) return null;
      this.syncing = true;
      this.error = "";
      try {
        const report = await this.backend.sync(source);
        this.synced = report;
        this.catalog = await this.backend.list();
        return report;
      } catch (error) {
        this.error = `同步技能失败：${message(error)}`;
        return null;
      } finally {
        this.syncing = false;
      }
    },
    async preview(
      id: string,
      axes?: Record<string, string[]> | null,
      onDemand?: string[] | null,
    ) {
      this.error = "";
      try {
        const digest = await this.backend.preview(id, axes, onDemand);
        this.previews = { ...this.previews, [id]: digest };
        return digest;
      } catch (error) {
        this.error = `预览技能失败：${message(error)}`;
        return null;
      }
    },
  },
});
