<script setup lang="ts">
// 「精读」页签：把论文里划选的一个难句拆开讲 — 语法结构 / 术语与难词 / 译文 /
// 写法学习。它是学习面，不是页边批注：页边卡只留译文与批注，精读在这里整页展开。
import { computed } from "vue";
import type { CloseReading } from "../api";
import { markTerms } from "../lib/sentence";
import { renderMathText } from "../lib/renderMarkdown";
import SpeakButton from "./SpeakButton.vue";

/** 精读 of the passage the reader picked, owned by the parent. */
export interface ReadingState {
  status: "idle" | "loading" | "ready" | "error";
  reading: CloseReading | null;
  error: string;
}

const props = withDefaults(
  defineProps<{
    /** The sentence being studied; empty until the reader picks one. */
    sentence: string;
    /** The sentences right before and after it, for context. */
    context?: string;
    page?: number;
    state: ReadingState;
    /** Panel label; the knowledge base says 知识库 instead of 精读. */
    tag?: string;
    /** Where the sentence comes from, shown instead of the bare page number. */
    source?: string;
    backLabel?: string;
    /** The card is in the knowledge base: say so, with a way to get there. */
    filed?: boolean;
    /** The card can be taken out of the knowledge base. */
    removable?: boolean;
  }>(),
  { context: "", page: 0, tag: "精读", source: "", backLabel: "回到论文", filed: false, removable: false },
);

const emit = defineEmits<{
  (e: "retry"): void;
  (e: "back"): void;
  (e: "open-library"): void;
  (e: "remove"): void;
  (e: "cancel"): void;
}>();

const reading = computed(() => props.state.reading);
/** The sentence with every explained term marked where it occurs. */
const segments = computed(() =>
  markTerms(props.sentence, (reading.value?.words ?? []).map((w) => w.w)),
);
/** `pos` is "term" for domain terminology, a part of speech for a hard word. */
const isTerm = (pos: string) => pos.trim().toLowerCase() === "term";
</script>

<template>
  <section class="reading-panel" data-reading-panel>
    <header class="head">
      <span class="tag">{{ tag }}</span>
      <span v-if="source" class="where" data-role="reading-source">{{ source }}</span>
      <span v-else-if="page" class="where">第 {{ page }} 页</span>
      <button v-if="filed" type="button" class="back" data-action="open-library" @click="emit('open-library')">已存入知识库 →</button>
      <button v-if="removable" type="button" class="back" data-action="remove-reading" @click="emit('remove')">移出知识库</button>
      <button type="button" class="back" data-action="back-to-paper" @click="emit('back')">{{ backLabel }}</button>
    </header>

    <p v-if="!sentence" class="state empty" data-role="reading-empty">
      回到「论文」划选一个句子，点浮条上的「精读」。这里会把这个句子的语法结构、术语和写法拆开讲，专门用来啃难句。
    </p>

    <template v-else>
      <p class="sentence" data-role="reading-sentence"><template v-for="(seg, i) in segments" :key="i"><mark v-if="seg.term" :title="seg.term">{{ seg.text }}</mark><template v-else>{{ seg.text }}</template></template></p>

      <details v-if="context" class="context" data-role="reading-context">
        <summary>上下文</summary>
        <p>{{ context }}</p>
      </details>

      <p v-if="state.status === 'loading'" class="state" data-role="reading-loading">
        正在拆解句子结构、查术语…
        <button type="button" data-action="cancel-reading" @click="emit('cancel')">取消</button>
      </p>
      <p v-else-if="state.status === 'error'" class="state error" data-role="reading-error">
        {{ state.error || "精读失败" }}
        <button type="button" data-action="retry-reading" @click="emit('retry')">重试</button>
      </p>
      <p v-else-if="state.status === 'idle'" class="state" data-role="reading-idle">
        还没有精读这句。
        <button type="button" data-action="retry-reading" @click="emit('retry')">开始精读</button>
      </p>

      <template v-else-if="reading">
        <section class="block" data-role="reading-structure">
          <h3>语法结构<span class="hint">从主干往外，一层一行</span></h3>
          <ol v-if="reading.structure.length" class="steps">
            <li
              v-for="(step, i) in reading.structure"
              :key="i"
              class="step"
              :style="{ paddingLeft: `${i * 14 + 30}px` }"
              data-role="reading-step"
            ><span class="n">{{ i + 1 }}</span><span v-html="renderMathText(step)" /></li>
          </ol>
          <p v-else class="state">模型没有给出结构拆解。</p>
        </section>

        <section class="block" data-role="reading-words">
          <h3>术语与难词<span class="hint">按这篇论文的语境解释</span></h3>
          <ul v-if="reading.words.length" class="words">
            <li v-for="word in reading.words" :key="word.w" class="word" data-role="reading-word">
              <strong>{{ word.w }}</strong>
              <SpeakButton :text="word.w" />
              <span v-if="word.phonetic" class="phonetic" data-role="reading-phonetic">{{ word.phonetic }}</span>
              <span v-if="word.pos" class="pos" :class="{ term: isTerm(word.pos) }">{{ isTerm(word.pos) ? "术语" : word.pos }}</span>
              <span class="meaning" v-html="renderMathText(word.meaning)" />
            </li>
          </ul>
          <p v-else class="state">这句话没有需要单独解释的术语或难词。</p>
        </section>

        <section class="block" data-role="reading-translation">
          <h3>译文</h3>
          <p class="translation" v-html="renderMathText(reading.translation)" />
        </section>

        <section class="block" data-role="reading-writing">
          <h3>写法学习<span class="hint">学会这样写</span></h3>
          <dl class="writing">
            <template v-if="reading.writing.technique"><dt>手法</dt><dd v-html="renderMathText(reading.writing.technique)" /></template>
            <template v-if="reading.writing.pattern"><dt>句型</dt><dd><code>{{ reading.writing.pattern }}</code></dd></template>
            <template v-if="reading.writing.rewrite"><dt>仿写</dt><dd v-html="renderMathText(reading.writing.rewrite)" /></template>
            <template v-if="reading.writing.tip"><dt>何时用</dt><dd v-html="renderMathText(reading.writing.tip)" /></template>
          </dl>
        </section>
      </template>
    </template>
  </section>
</template>

<style scoped>
.reading-panel {
  display: flex;
  flex-direction: column;
  gap: 14px;
  max-width: 760px;
  margin: 0 auto;
  padding: 14px 18px 32px;
  overflow-y: auto;
  color: var(--fg);
  font-size: 14px;
  line-height: 1.7;
}
.head {
  display: flex;
  align-items: center;
  gap: 10px;
  padding-bottom: 8px;
  border-bottom: 1px solid var(--line);
}
.tag {
  font-size: 12px;
  letter-spacing: 0.08em;
  color: var(--accent);
}
.where {
  font-size: 12px;
  color: var(--fg-dim);
}
.back {
  margin-left: auto;
  font-size: 12px;
  padding: 2px 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
}
.back:hover {
  color: var(--fg);
  background: var(--bg-hover);
}
.sentence {
  margin: 0;
  font-size: 18px;
  line-height: 1.75;
  font-weight: 500;
}
.sentence mark {
  background: var(--accent-soft);
  color: var(--accent);
  border-bottom: 2px solid var(--accent);
  padding: 0 1px;
}
.context {
  font-size: 13px;
  color: var(--fg-dim);
}
.context summary {
  cursor: pointer;
  user-select: none;
}
.context p {
  margin: 6px 0 0;
  padding-left: 10px;
  border-left: 2px solid var(--line);
}
.state {
  margin: 0;
  color: var(--fg-dim);
}
.state.empty {
  padding: 28px 20px;
  border: 1px dashed var(--line);
  border-radius: 8px;
  text-align: center;
}
.state.error {
  color: var(--danger);
}
.state button {
  margin-left: 8px;
  font-size: 12px;
  padding: 1px 10px;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: transparent;
  color: inherit;
  cursor: pointer;
}
.block {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.block h3 {
  display: flex;
  align-items: baseline;
  gap: 10px;
  margin: 4px 0 0;
  font-size: 13px;
  letter-spacing: 0.06em;
  color: var(--accent);
}
.hint {
  font-size: 12px;
  font-weight: 400;
  letter-spacing: 0;
  color: var(--fg-dim);
}
.steps {
  margin: 0;
  padding: 0;
  list-style: none;
}
.step {
  position: relative;
  padding: 6px 10px;
  border-left: 2px solid var(--line);
  border-radius: 0 6px 6px 0;
  background: var(--bg-elev);
  transition: padding-left 0.2s;
}
.step + .step {
  margin-top: 4px;
}
.step .n {
  position: absolute;
  left: 9px;
  top: 7px;
  font-size: 11px;
  color: var(--fg-dim);
}
.words {
  margin: 0;
  padding: 0;
  list-style: none;
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
  gap: 6px 14px;
}
.word {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 6px;
  padding: 6px 10px;
  border: 1px solid var(--line);
  border-radius: 6px;
  background: var(--bg-elev);
}
.phonetic {
  color: var(--fg-dim);
  font-size: 12px;
  white-space: nowrap;
}
.word strong {
  font-size: 14px;
}
.pos {
  font-size: 11px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--bg-hover);
  color: var(--fg-dim);
}
.pos.term {
  background: var(--accent-soft);
  color: var(--accent);
}
.meaning {
  flex-basis: 100%;
  color: var(--fg);
  font-size: 13px;
}
.translation {
  margin: 0;
  padding: 8px 12px;
  border-left: 3px solid var(--accent);
  background: var(--bg-elev);
  border-radius: 0 6px 6px 0;
  font-size: 15px;
}
.writing {
  display: grid;
  grid-template-columns: max-content 1fr;
  gap: 6px 14px;
  margin: 0;
}
.writing dt {
  font-size: 12px;
  color: var(--fg-dim);
  padding-top: 2px;
}
.writing dd {
  margin: 0;
}
.writing code {
  font-size: 13px;
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--bg-elev);
}
</style>
