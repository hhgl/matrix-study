import { describe, it, expect, beforeEach, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { useSkillsStore, type SkillsBackend } from "./skills";
import type { SkillCatalog, SkillDigest, SkillSyncReport } from "../api";

function entry(id: string, overrides: Partial<SkillCatalog["skills"][number]> = {}) {
  return {
    id,
    name: id,
    description: `${id} 描述`,
    root: "nature-reader",
    path: `skills/${id}/SKILL.md`,
    hasManifest: false,
    requiresScripts: false,
    loadable: true,
    disabled: false,
    warnings: [],
    ...overrides,
  };
}

const CATALOG: SkillCatalog = {
  skills: [
    entry("nature-paper-xray"),
    entry("nature-paper-card", { requiresScripts: true, loadable: false }),
    entry("disabled-skill", { disabled: true }),
  ],
  issues: [],
  root: "/app/skills",
  source: "/home/.claude/skills",
};

function fakeBackend(overrides: Partial<SkillsBackend> = {}): SkillsBackend {
  return {
    list: vi.fn().mockResolvedValue(CATALOG),
    preview: vi.fn().mockResolvedValue({
      entry: CATALOG.skills[0],
      body: "正文",
      files: [],
      onDemand: [],
      text: "正文",
      warnings: [],
      budget: 32000,
    } satisfies SkillDigest),
    setEnabled: vi.fn().mockResolvedValue({
      ...CATALOG,
      skills: [...CATALOG.skills],
    }),
    setSource: vi.fn().mockResolvedValue(CATALOG),
    sync: vi.fn().mockResolvedValue({
      source: "/home/.claude/skills",
      dest: "/app/skills",
      skills: 23,
      files: 180,
      bytes: 1024,
      issues: [],
    } satisfies SkillSyncReport),
    ...overrides,
  };
}

describe("skills store", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("loads the catalogue and exposes only loadable enabled skills", async () => {
    const store = useSkillsStore();
    store.bindBackend(fakeBackend());
    await store.load();
    expect(store.loading).toBe(false);
    expect(store.skills).toHaveLength(3);
    expect(store.loadableSkills.map((s) => s.id)).toEqual(["nature-paper-xray"]);
    expect(store.root).toBe("/app/skills");
    expect(store.source).toBe("/home/.claude/skills");
  });

  it("reports a catalogue failure instead of throwing", async () => {
    const store = useSkillsStore();
    store.bindBackend(fakeBackend({ list: vi.fn().mockRejectedValue(new Error("目录缺失")) }));
    await store.load();
    expect(store.error).toContain("读取技能库失败：目录缺失");
    expect(store.skills).toEqual([]);
  });

  it("toggles a skill and keeps the new catalogue", async () => {
    const backend = fakeBackend({
      setEnabled: vi.fn().mockResolvedValue({
        ...CATALOG,
        skills: [entry("nature-paper-xray", { disabled: true }), ...CATALOG.skills.slice(1)],
      }),
    });
    const store = useSkillsStore();
    store.bindBackend(backend);
    await store.load();
    await store.setEnabled("nature-paper-xray", false);
    expect(backend.setEnabled).toHaveBeenCalledWith("nature-paper-xray", false);
    expect(store.loadableSkills).toEqual([]);
  });

  it("syncs from a source directory, stores the report and reloads the catalogue", async () => {
    const backend = fakeBackend();
    const store = useSkillsStore();
    store.bindBackend(backend);
    const report = await store.sync("/home/.claude/skills");
    expect(backend.sync).toHaveBeenCalledWith("/home/.claude/skills");
    expect(report?.skills).toBe(23);
    expect(store.synced?.files).toBe(180);
    expect(backend.list).toHaveBeenCalledTimes(1);
    expect(store.syncing).toBe(false);
  });

  it("previews a skill and caches the digest", async () => {
    const backend = fakeBackend();
    const store = useSkillsStore();
    store.bindBackend(backend);
    const digest = await store.preview("nature-paper-xray", { source_format: ["pdf-text"] }, ["a.md"]);
    expect(backend.preview).toHaveBeenCalledWith("nature-paper-xray", { source_format: ["pdf-text"] }, ["a.md"]);
    expect(digest?.body).toBe("正文");
    expect(store.previews["nature-paper-xray"]?.text).toBe("正文");
  });
});
