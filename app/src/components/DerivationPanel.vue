<script setup lang="ts">
// Middle-pane tab: every captured frame of the active course, newest first.
// Analysis itself is driven by App.vue (capture button); this panel renders the
// list, the in-flight placeholder and the error banner.
import { computed } from "vue";
import { storeToRefs } from "pinia";
import DerivationCard from "./DerivationCard.vue";
import { useDerivationsStore } from "../stores/derivations";
import type { Derivation } from "../api";
import { formatClock } from "../lib/formatClock";

const emit = defineEmits<{
  (e: "jump", videoTime: number, pdfPage: number | null): void;
  (e: "ask", derivation: Derivation): void;
  (e: "retry"): void;
  (e: "cancel"): void;
}>();

const store = useDerivationsStore();
const { items, pending, error, loading } = storeToRefs(store);

const pendingLabel = computed(() =>
  pending.value
    ? `正在识别 ${formatClock(pending.value.videoTime)} 这一帧…`
    : "",
);

async function remove(id: string) {
  await store.remove(id);
}
</script>

<template>
  <section class="derivation-panel" data-derivation-panel>
    <div v-if="error" class="banner" data-role="derivation-error">
      <span>{{ error }}</span>
      <button type="button" data-action="retry-derivation" @click="emit('retry')">
        重试
      </button>
    </div>

    <div v-if="pending" class="pending" data-role="derivation-pending">
      <span class="pulse" />
      {{ pendingLabel }}
      <button type="button" data-action="cancel-derivation" @click="emit('cancel')">取消</button>
    </div>

    <div v-if="loading && items.length === 0" class="hint">载入识别记录…</div>

    <div v-else-if="items.length === 0 && !pending" class="hint" data-role="derivation-empty">
      <p>还没有识别记录。</p>
      <p>播放到有公式推导的地方，点视频工具栏的「📷 截取当前帧」，这里会自动出现一张推导卡片。</p>
    </div>

    <div class="list">
      <DerivationCard
        v-for="item in items"
        :key="item.id"
        :derivation="item"
        @jump="(t, page) => emit('jump', t, page)"
        @ask="(d) => emit('ask', d)"
        @delete="remove"
      />
    </div>
  </section>
</template>

<style scoped>
.derivation-panel {
  height: 100%;
  overflow-y: auto;
  padding: 10px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  background: var(--panel);
}

.banner {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--danger);
  border: 1px solid var(--danger);
  border-radius: 6px;
  padding: 6px 8px;
}

.banner button {
  margin-left: auto;
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 4px;
  border: 1px solid var(--danger);
  background: transparent;
  color: var(--danger);
  cursor: pointer;
}

.pending {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--fg-dim);
  border: 1px dashed var(--line);
  border-radius: 8px;
  padding: 10px;
}

.pulse {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--accent);
  animation: pulse 1.2s ease-in-out infinite;
}

@keyframes pulse {
  0%,
  100% {
    opacity: 0.35;
    transform: scale(0.8);
  }
  50% {
    opacity: 1;
    transform: scale(1.1);
  }
}

.hint {
  font-size: 12px;
  color: var(--fg-dim);
  line-height: 1.7;
  padding: 16px 8px;
}

.hint p {
  margin: 0 0 6px;
}

.list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
</style>
