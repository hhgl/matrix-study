import { describe, it, expect, beforeEach, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import SkillPicker from "./SkillPicker.vue";
import { useSkillsStore, type SkillsBackend } from "../stores/skills";
import type { SkillCatalog } from "../api";

const CATALOG: SkillCatalog = {
  skills: [
    {
      id: "nature-paper-xray",
      name: "Nature Paper X-Ray",
      description: "把论文读穿：研究路径、承重设计、证据边界",
      root: "nature-paper-xray",
      path: "skills/nature-paper-xray/SKILL.md",
      hasManifest: true,
      requiresScripts: false,
      loadable: true,
      disabled: false,
      warnings: [],
    },
    {
      id: "nature-statistics",
      name: "Nature Statistics",
      description: "统计审稿",
      root: "nature-statistics",
      path: "skills/nature-statistics/SKILL.md",
      hasManifest: true,
      requiresScripts: false,
      loadable: true,
      disabled: false,
      warnings: [],
    },
    {
      id: "nature-paper-card",
      name: "Nature Paper Card",
      description: "需要脚本",
      root: "nature-paper-card",
      path: "skills/nature-paper-card/SKILL.md",
      hasManifest: true,
      requiresScripts: true,
      loadable: false,
      disabled: false,
      warnings: ["需要脚本"],
    },
    {
      id: "off-skill",
      name: "Off Skill",
      description: "已禁用",
      root: "off-skill",
      path: "skills/off-skill/SKILL.md",
      hasManifest: false,
      requiresScripts: false,
      loadable: true,
      disabled: true,
      warnings: [],
    },
  ],
  issues: [],
  root: "/app/skills",
  source: "/home/.claude/skills",
};

function backend(): SkillsBackend {
  return {
    list: vi.fn().mockResolvedValue(CATALOG),
    preview: vi.fn(),
    setEnabled: vi.fn().mockResolvedValue(CATALOG),
    setSource: vi.fn().mockResolvedValue(CATALOG),
    sync: vi.fn(),
  };
}

describe("SkillPicker", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("lists only loadable enabled skills after loading", async () => {
    const b = backend();
    useSkillsStore().bindBackend(b);
    const w = mount(SkillPicker, { props: { modelValue: null } });
    await vi.waitFor(() => expect(b.list).toHaveBeenCalled());
    await flushPromises();
    const options = w.get('[data-role="skill-select"]').findAll("option");
    expect(options.map((o) => o.text())).toEqual(["自动技能", "Nature Paper X-Ray", "Nature Statistics"]);
  });

  it("emits the picked skill id and null for auto", async () => {
    useSkillsStore().bindBackend(backend());
    const w = mount(SkillPicker, { props: { modelValue: null } });
    await flushPromises();
    const select = w.get('[data-role="skill-select"]');
    await select.setValue("nature-paper-xray");
    expect(w.emitted("update:modelValue")).toEqual([["nature-paper-xray"]]);
    await w.setProps({ modelValue: "nature-paper-xray" });
    expect(w.text()).toContain("把论文读穿");
    await select.setValue("");
    expect(w.emitted("update:modelValue")).toEqual([["nature-paper-xray"], [null]]);
  });
});
