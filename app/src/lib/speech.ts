// 朗读：把英文词/术语读出声（读音）。用 WebView 自带的语音合成（macOS 上是系统
// 语音），没有引擎时调用方隐藏按钮并留一行 trace。一次只读一个词：再点同一个词
// 停止，点别的词打断旧的。speakingText 是响应式状态，按钮据此显示「正在读」。
import { ref } from "vue";
import { trace } from "./frontendLog";

/** 正在朗读的词（已 trim）；null 表示没有在读。 */
export const speakingText = ref<string | null>(null);

function synth(): SpeechSynthesis | null {
  if (typeof window === "undefined") return null;
  const engine = window.speechSynthesis;
  if (!engine || typeof window.SpeechSynthesisUtterance !== "function") return null;
  return engine;
}

export function canSpeak(): boolean {
  return synth() !== null;
}

/** 读一个词；空串什么都不做。再调一次同一个词 = 停止。 */
export function speak(text: string): void {
  const word = text.trim();
  const engine = synth();
  if (!engine || !word) return;
  if (speakingText.value === word) {
    stopSpeaking();
    return;
  }
  try {
    engine.cancel();
    const utterance = new window.SpeechSynthesisUtterance(word);
    utterance.lang = "en-US";
    utterance.rate = 0.9;
    speakingText.value = word;
    utterance.onend = () => {
      if (speakingText.value === word) speakingText.value = null;
    };
    utterance.onerror = () => {
      if (speakingText.value === word) speakingText.value = null;
    };
    engine.speak(utterance);
  } catch (err) {
    speakingText.value = null;
    trace(`speech: 朗读失败 ${err instanceof Error ? err.message : String(err)}`);
  }
}

export function stopSpeaking(): void {
  const engine = synth();
  speakingText.value = null;
  try {
    engine?.cancel();
  } catch {
    /* some webviews throw without a user gesture */
  }
}

/** 启动时打一行，终端里就知道这台机器的 WebView 能不能朗读。 */
export function traceSpeechSupport(): void {
  if (!canSpeak()) trace("speech: 当前 WebView 不支持朗读，已隐藏朗读按钮");
}
