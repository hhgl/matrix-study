<script setup lang="ts">
import { computed, ref } from "vue";
import { parseQuiz, type QuizQuestion } from "../lib/studio";
import { renderMarkdown, renderMathText } from "../lib/renderMarkdown";

const props = defineProps<{ markdown: string }>();

const questions = computed(() => parseQuiz(props.markdown));
const fallback = computed(() => renderMarkdown(props.markdown));
const chosen = ref<Record<number, string[]>>({});
const submitted = ref<Record<number, boolean>>({});
const revealed = ref<Record<number, boolean>>({});

function isMultiple(question: QuizQuestion): boolean {
  return question.kind === "multiple" || question.answerLabels.length > 1;
}

function choose(question: QuizQuestion, index: number, label: string): void {
  if (submitted.value[index]) return;
  if (isMultiple(question)) {
    const current = chosen.value[index] ?? [];
    const next = current.includes(label)
      ? current.filter((item) => item !== label)
      : [...current, label];
    chosen.value = { ...chosen.value, [index]: next };
    return;
  }
  chosen.value = { ...chosen.value, [index]: [label] };
  submitted.value = { ...submitted.value, [index]: true };
}

function submit(index: number): void {
  const picked = chosen.value[index] ?? [];
  if (!picked.length || submitted.value[index]) return;
  submitted.value = { ...submitted.value, [index]: true };
}

function revealSimple(index: number): void {
  revealed.value = { ...revealed.value, [index]: true };
}

function reset(index: number): void {
  const nextChosen = { ...chosen.value };
  delete nextChosen[index];
  chosen.value = nextChosen;
  const nextSubmitted = { ...submitted.value };
  delete nextSubmitted[index];
  submitted.value = nextSubmitted;
  const nextRevealed = { ...revealed.value };
  delete nextRevealed[index];
  revealed.value = nextRevealed;
}

function answered(index: number): boolean {
  return Boolean(submitted.value[index]) || Boolean(revealed.value[index]);
}

function optionClass(question: QuizQuestion, index: number, label: string): string {
  if (!submitted.value[index]) return "";
  const picked = chosen.value[index] ?? [];
  if (question.answerLabels.includes(label)) return "correct";
  if (picked.includes(label)) return "wrong";
  return "";
}

function isCorrect(question: QuizQuestion, index: number): boolean {
  if (!submitted.value[index]) return false;
  const picked = [...(chosen.value[index] ?? [])].sort();
  const expected = [...question.answerLabels].sort();
  return picked.length === expected.length && picked.every((item, at) => item === expected[at]);
}

const answeredCount = computed(() => questions.value.filter((_q, i) => answered(i)).length);
const correctCount = computed(() => questions.value.filter((q, i) => isCorrect(q, i)).length);
</script>

<template>
  <div class="quiz" data-role="quiz">
    <div v-if="!questions.length" class="quiz-fallback" v-html="fallback" />
    <template v-else>
      <p class="quiz-progress">
        共 {{ questions.length }} 题 · 已作答 {{ answeredCount }} / {{ questions.length }}
        <template v-if="questions.some((q) => q.options.length)"> · 答对 {{ correctCount }}</template>
      </p>
      <section
        v-for="(question, index) in questions"
        :key="index"
        class="quiz-question"
        data-role="quiz-question"
      >
        <p class="quiz-stem">
          <span class="quiz-num">{{ index + 1 }}</span><span v-html="renderMathText(question.stem)" />
          <span v-if="question.options.length" class="quiz-type" data-role="quiz-type">
            {{ isMultiple(question) ? "多选题" : "单选题" }}
          </span>
        </p>
        <div v-if="question.options.length" class="quiz-options">
          <button
            v-for="option in question.options"
            :key="option.label"
            type="button"
            class="quiz-option"
            :class="[optionClass(question, index, option.label), { selected: (chosen[index] ?? []).includes(option.label) }]"
            data-role="quiz-option"
            :disabled="Boolean(submitted[index])"
            @click="choose(question, index, option.label)"
          >
            <span class="quiz-letter">{{ option.label }}</span><span v-html="renderMathText(option.text)" />
          </button>
        </div>
        <button
          v-if="question.options.length && isMultiple(question) && !submitted[index]"
          type="button"
          class="quiz-reveal quiz-submit"
          data-action="submit-answer"
          :disabled="!(chosen[index]?.length)"
          @click="submit(index)"
        >
          提交答案
        </button>
        <button
          v-if="!question.options.length && !revealed[index]"
          type="button"
          class="quiz-reveal"
          data-action="reveal-answer"
          @click="revealSimple(index)"
        >
          查看参考答案
        </button>
        <div v-if="answered(index)" class="quiz-answer" data-role="quiz-answer">
          <p v-if="question.answer || question.answerLabel" class="quiz-answer-line">
            答案：<span v-html="renderMathText(question.answer || question.answerLabel)" />
          </p>
          <p v-if="question.explanation" class="quiz-explanation" v-html="renderMathText(question.explanation)" />
          <button type="button" class="quiz-reset" data-action="reset-question" @click="reset(index)">
            重做这题
          </button>
        </div>
      </section>
    </template>
  </div>
</template>

<style scoped>
.quiz { display: grid; gap: 16px; }
.quiz-progress { margin: 0; font-size: 12px; color: var(--fg-dim, var(--muted)); }
.quiz-question {
  padding: 14px 16px;
  border: 1px solid var(--line, #d8dee9);
  border-radius: 12px;
  background: var(--panel, #fff);
}
.quiz-stem { margin: 0 0 10px; font-size: 14px; line-height: 1.6; white-space: pre-wrap; }
.quiz-num {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  margin-right: 8px;
  border-radius: 50%;
  background: #1f6feb;
  color: #fff;
  font-size: 12px;
  font-weight: 600;
}
.quiz-options { display: grid; gap: 6px; }
.quiz-option {
  display: grid;
  grid-template-columns: 22px 1fr;
  gap: 8px;
  align-items: start;
  padding: 8px 10px;
  border: 1px solid var(--line, #d8dee9);
  border-radius: 8px;
  text-align: left;
  font-size: 13px;
  line-height: 1.55;
  cursor: pointer;
  background: transparent;
}
.quiz-type {
  margin-left: 8px;
  padding: 1px 6px;
  border-radius: 999px;
  background: #eef4ff;
  color: #1f6feb;
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}
.quiz-option:disabled { cursor: default; }
.quiz-option.selected { border-color: #1f6feb; background: #eef4ff; }
.quiz-option.correct { border-color: #2da44e; background: #eaf7ee; }
.quiz-option.wrong { border-color: #d1242f; background: #fdecee; }
.quiz-letter { font-weight: 600; color: #1f6feb; }
.quiz-answer {
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px dashed var(--line, #d8dee9);
  font-size: 13px;
  line-height: 1.6;
}
.quiz-answer p { margin: 0 0 6px; }
.quiz-answer-line { font-weight: 600; }
.quiz-explanation { white-space: pre-wrap; }
.quiz-reveal, .quiz-reset {
  padding: 5px 10px;
  border-radius: 8px;
  font-size: 12px;
}
</style>
