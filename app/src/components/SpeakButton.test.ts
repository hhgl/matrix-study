import { describe, it, expect, vi, afterEach } from "vitest";
import { mount } from "@vue/test-utils";
import SpeakButton from "./SpeakButton.vue";
import { stopSpeaking } from "../lib/speech";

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

describe("SpeakButton", () => {
  it("reads the word aloud and shows that it is playing", async () => {
    const synth = fakeSynth();
    const w = mount(SpeakButton, { props: { text: "hedge" } });
    const button = () => w.find('[data-role="speak-button"]');
    expect(button().attributes("aria-label")).toBe("朗读");
    await button().trigger("click");
    expect(synth.speak).toHaveBeenCalledTimes(1);
    expect(button().attributes("aria-pressed")).toBe("true");
    expect(button().classes()).toContain("on");
    // Clicking the word still playing stops it.
    await button().trigger("click");
    expect(button().attributes("aria-pressed")).toBe("false");
  });

  it("is not there at all when the webview cannot speak", () => {
    vi.stubGlobal("SpeechSynthesisUtterance", undefined);
    vi.stubGlobal("speechSynthesis", undefined);
    const w = mount(SpeakButton, { props: { text: "hedge" } });
    expect(w.find('[data-role="speak-button"]').exists()).toBe(false);
  });
});
