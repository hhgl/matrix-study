import { describe, it, expect, vi, afterEach } from "vitest";
import { canSpeak, speak, speakingText, stopSpeaking } from "./speech";

class FakeUtterance {
  text: string;
  lang = "";
  rate = 0;
  onend: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(text: string) {
    this.text = text;
  }
}

function fakeSynth() {
  const synth = { speak: vi.fn(), cancel: vi.fn(), speaking: false };
  vi.stubGlobal("SpeechSynthesisUtterance", FakeUtterance);
  vi.stubGlobal("speechSynthesis", synth);
  return synth;
}

afterEach(() => {
  stopSpeaking();
  vi.unstubAllGlobals();
});

describe("speech", () => {
  it("is unavailable when the webview has no speech engine", () => {
    vi.stubGlobal("SpeechSynthesisUtterance", undefined);
    vi.stubGlobal("speechSynthesis", undefined);
    expect(canSpeak()).toBe(false);
    expect(() => speak("hedge")).not.toThrow();
    expect(speakingText.value).toBeNull();
  });

  it("speaks a word in English at a calm rate and remembers which word is playing", () => {
    const synth = fakeSynth();
    expect(canSpeak()).toBe(true);
    speak(" hedge ");
    expect(synth.cancel).toHaveBeenCalled();
    const utterance = synth.speak.mock.calls[0][0] as FakeUtterance;
    expect(utterance.text).toBe("hedge");
    expect(utterance.lang).toBe("en-US");
    expect(utterance.rate).toBe(0.9);
    expect(speakingText.value).toBe("hedge");
    utterance.onend?.();
    expect(speakingText.value).toBeNull();
  });

  it("a click on the word still playing stops it; another word replaces it", () => {
    const synth = fakeSynth();
    speak("hedge");
    speak("hedge");
    expect(synth.speak).toHaveBeenCalledTimes(1);
    expect(speakingText.value).toBeNull();
    synth.cancel.mockClear();
    speak("coup");
    expect(synth.cancel).toHaveBeenCalledTimes(1);
    expect(speakingText.value).toBe("coup");
  });

  it("a blank word says nothing", () => {
    const synth = fakeSynth();
    speak("   ");
    expect(synth.speak).not.toHaveBeenCalled();
    expect(speakingText.value).toBeNull();
  });
});
