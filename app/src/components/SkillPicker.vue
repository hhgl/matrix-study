<script setup lang="ts">
// Which reading skill the research agent should load. Empty means "auto":
// literature close-reading loads the xray protocol when it is installed.
import { computed, onMounted } from "vue";
import { useSkillsStore } from "../stores/skills";

const model = defineModel<string | null>({ default: null });
const skills = useSkillsStore();

onMounted(() => {
  if (!skills.catalog && !skills.loading) void skills.load();
});

const options = computed(() => skills.loadableSkills);
const selected = computed(
  () => options.value.find((skill) => skill.id === (model.value ?? "")) ?? null,
);

function pick(event: Event) {
  const value = (event.target as HTMLSelectElement).value;
  model.value = value || null;
}
</script>

<template>
  <label class="skill-picker" data-role="skill-picker">
    <span class="skill-label">技能</span>
    <select
      :value="model ?? ''"
      aria-label="阅读技能"
      data-role="skill-select"
      :disabled="skills.loading && !skills.catalog"
      @change="pick"
    >
      <option value="">自动技能</option>
      <option v-for="skill in options" :key="skill.id" :value="skill.id">
        {{ skill.name }}
      </option>
    </select>
    <span v-if="selected" class="skill-desc" :title="selected.description">
      {{ selected.description }}
    </span>
    <span v-else-if="skills.error" class="skill-error">{{ skills.error }}</span>
  </label>
</template>

<style scoped>
.skill-picker {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  color: var(--muted);
  font-size: 12px;
}
.skill-label {
  white-space: nowrap;
}
.skill-picker select {
  max-width: 180px;
  padding: 3px 6px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--panel);
  color: inherit;
  font-size: 12px;
}
.skill-desc {
  max-width: 220px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.skill-error {
  color: var(--danger);
}
</style>
